use crate::{
    Client, Result,
    journal::record,
    profiles::{self, Profile},
    updates,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::State;
use url::Url;
use uuid::Uuid;

const MISSING: &str = "Сервер или группа больше не существует";
const LOCAL: &str = "local";
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn title(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect()
}
fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_default()
}

#[derive(Default, Serialize, Deserialize)]
pub struct Metadata {
    title: String,
    used: Option<u64>,
    total: Option<u64>,
    expire: Option<u64>,
    suggested: Option<u64>,
}
impl Metadata {
    pub fn parse(text: &str, headers: &reqwest::header::HeaderMap) -> Self {
        let body = profiles::unpack(text).unwrap_or_default();
        let comments = body
            .lines()
            .filter_map(|line| line.trim().strip_prefix('#')?.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim()))
            .collect::<HashMap<_, _>>();
        let get = |key: &str| {
            headers
                .get(key)
                .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
                .or(comments.get(key).copied())
                .unwrap_or("")
                .trim()
        };
        let raw = get("profile-title");
        let decoded = raw
            .strip_prefix("base64:")
            .and_then(|b| {
                STANDARD
                    .decode(b.trim())
                    .or_else(|_| STANDARD_NO_PAD.decode(b.trim()))
                    .ok()
            })
            .and_then(|b| String::from_utf8(b).ok());
        let usage = get("subscription-userinfo")
            .split(';')
            .filter_map(|s| s.split_once('='))
            .filter_map(|(k, n)| Some((k.trim(), n.trim().parse::<u64>().ok()?)))
            .collect::<HashMap<_, _>>();
        Self {
            title: title(decoded.as_deref().unwrap_or(raw)),
            suggested: get("profile-update-interval").parse().ok(),
            used: (usage.contains_key("upload") || usage.contains_key("download")).then(|| {
                usage
                    .get("upload")
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(usage.get("download").copied().unwrap_or(0))
            }),
            total: usage.get("total").copied(),
            expire: usage.get("expire").copied().filter(|n| *n > 0),
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Group {
    id: String,
    name: String,
    url: Option<String>,
    meta: Metadata,
    updated: u64,
    interval: u64,
}
impl Group {
    fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            ..Self::default()
        }
    }
    fn label(&self) -> String {
        if !self.name.is_empty() {
            self.name.clone()
        } else if !self.meta.title.is_empty() {
            self.meta.title.clone()
        } else {
            self.url
                .as_deref()
                .map(host)
                .unwrap_or_else(|| "Мои серверы".into())
        }
    }
    fn summary(&self) -> Value {
        json!({"id":self.id,"name":self.label(),"defaultName":self.name.is_empty() && self.meta.title.is_empty() && self.url.is_none(),"source":self.url.as_deref().map(host),"meta":self.meta,"updated":self.updated,"interval":self.interval})
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    pub profiles: Vec<Profile>,
    groups: Vec<Group>,
}

fn pool(config: &Value) -> Option<(&str, Vec<&str>)> {
    let [balancer] = config.pointer("/routing/balancers")?.as_array()?.as_slice() else {
        return None;
    };
    let tag = balancer["tag"].as_str()?;
    let selectors = balancer["selector"].as_array()?;
    let members = config["outbounds"]
        .as_array()?
        .iter()
        .filter_map(|o| {
            let name = o["tag"].as_str()?;
            selectors
                .iter()
                .filter_map(Value::as_str)
                .any(|s| name.starts_with(s))
                .then_some(name)
        })
        .collect();
    Some((tag, members))
}

pub fn pin(p: &Profile, index: usize) -> Result<Profile> {
    let source = p.edited.as_ref().unwrap_or(&p.config);
    let fail = "Нельзя выделить этот узел из сложной маршрутизации";
    let (balancer, members) = pool(source).ok_or(fail)?;
    let choice = &source["outbounds"][index];
    let tag = choice["tag"]
        .as_str()
        .filter(|t| members.contains(t))
        .ok_or(fail)?;
    let mut config = source.clone();
    let routing = config["routing"].as_object_mut().ok_or(fail)?;
    let mut replaced = false;
    for rule in routing
        .get_mut("rules")
        .and_then(Value::as_array_mut)
        .ok_or(fail)?
    {
        if rule["balancerTag"] == balancer {
            let rule = rule.as_object_mut().ok_or(fail)?;
            rule.remove("balancerTag");
            rule.insert("outboundTag".into(), json!(tag));
            replaced = true;
        } else if rule["outboundTag"]
            .as_str()
            .is_some_and(|t| t != tag && members.contains(&t))
        {
            return Err(fail.into());
        }
    }
    if !replaced {
        return Err(fail.into());
    }
    routing.remove("balancers");
    config.as_object_mut().unwrap().remove("burstObservatory");
    config.as_object_mut().unwrap().remove("observatory");
    let out = config["outbounds"].as_array_mut().ok_or(fail)?;
    out.retain(|o| !o["tag"].as_str().is_some_and(|t| members.contains(&t)));
    out.insert(0, choice.clone());
    Ok(Profile {
        id: Uuid::new_v4().to_string(),
        group: p.group.clone(),
        name: format!("{} · {}", p.alias.as_ref().unwrap_or(&p.name), tag),
        kind: "JSON".into(),
        route_only: p.route_only,
        source: None,
        config,
        favorite: false,
        alias: None,
        edited: None,
    })
}

fn endpoints(config: &Value) -> Vec<Value> {
    let members = pool(config).map(|(_, m)| m).unwrap_or_default();
    config["outbounds"].as_array().into_iter().flatten().enumerate().filter_map(|(index,o)|{
        let protocol=o["protocol"].as_str()?;
        if matches!(protocol,"blackhole"|"freedom"|"dns"|"loopback"|"direct"|"block"){return None}
        let settings=&o["settings"];
        let target=if settings["address"].is_string(){settings}else{&settings["servers"][0]};
        let stream=&o["streamSettings"];
        Some(json!({"index":index,"canPin":o["tag"].as_str().is_some_and(|t|members.contains(&t)),"address":target["address"].as_str().unwrap_or(""),"port":target["port"].as_u64(),
        "protocol":protocol.to_uppercase(),"network":stream["network"].as_str().unwrap_or("tcp").to_uppercase(),
        "security":stream["security"].as_str().filter(|s|*s!="none").unwrap_or("").to_uppercase(),
        "sni":stream.pointer("/realitySettings/serverName").or_else(||stream.pointer("/tlsSettings/serverName")).and_then(Value::as_str),
        "flow":settings["flow"].as_str(),"tag":o["tag"].as_str()}))
    }).collect()
}
fn summary(p: &Profile) -> Value {
    let config = p.edited.as_ref().unwrap_or(&p.config);
    json!({"id":p.id,"name":p.alias.as_ref().unwrap_or(&p.name),"group":p.group,"managed":p.source.is_some(),
    "kind":p.kind,"favorite":p.favorite,"edited":p.edited.is_some(),"endpoints":endpoints(config),
    "balanced":config.pointer("/routing/balancers/0").is_some(),"rules":config.pointer("/routing/rules").and_then(Value::as_array).map_or(0,Vec::len)})
}

impl Library {
    pub fn legacy(mut profiles: Vec<Profile>) -> Self {
        let mut groups = Vec::new();
        let mut seen = HashSet::new();
        for p in &mut profiles {
            if p.source.is_none() {
                p.group = LOCAL.into()
            }
            if seen.insert(p.group.clone()) {
                groups.push(Group {
                    id: p.group.clone(),
                    url: p.source.clone(),
                    ..Group::default()
                });
            }
        }
        Self { profiles, groups }
    }
    pub fn summary(&self) -> Value {
        json!({"profiles":self.profiles.iter().map(summary).collect::<Vec<_>>(),
        "groups":self.groups.iter().map(Group::summary).collect::<Vec<_>>()})
    }
    fn group(&self, id: &str) -> Result<&Group> {
        self.groups
            .iter()
            .find(|g| g.id == id)
            .ok_or(MISSING.into())
    }
    fn find(&self, id: &str) -> Result<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or(MISSING.into())
    }
    fn ensure_group(&mut self, group: Option<String>, name: &str) -> Result<String> {
        if let Some(id) = group.filter(|s| !s.is_empty()) {
            self.group(&id)?;
            return Ok(id);
        }
        let name = title(name);
        let id = if name.is_empty() {
            LOCAL.into()
        } else {
            Uuid::new_v4().to_string()
        };
        if !self.groups.iter().any(|g| g.id == id) {
            self.groups.push(Group::new(id.clone(), name))
        }
        Ok(id)
    }

    fn append(&mut self, input: &str, group: Option<String>, name: &str) -> Result<Value> {
        let id = self.ensure_group(group, name)?;
        let (mut entries, skipped) = profiles::parse(input, None, id.clone())?;
        let report = json!({"id":entries[0].id,"count":entries.len(),"skipped":skipped,"group":id});
        self.profiles.append(&mut entries);
        Ok(report)
    }

    // Only the provider's rows are replaced. Manual additions are independent of its feed.
    fn apply_feed(&mut self, id: &str, url: String, body: &str, meta: Metadata) -> Result<Value> {
        let (mut entries, skipped) = profiles::parse(body, Some(url.clone()), id.to_owned())?;
        let group = self.groups.iter_mut().find(|g| g.id == id).ok_or(MISSING)?;
        group.url = Some(url);
        group.meta = meta;
        group.updated = now();
        let mut by_name: HashMap<String, VecDeque<Profile>> = HashMap::new();
        let mut keep = Vec::new();
        for p in self.profiles.drain(..) {
            if p.group == id && p.source.is_some() {
                by_name.entry(p.name.clone()).or_default().push_back(p)
            } else {
                keep.push(p)
            }
        }
        for p in &mut entries {
            if let Some(old) = by_name.get_mut(&p.name)
                && !old.is_empty()
            {
                let idx = old.iter().position(|v| v.config == p.config).unwrap_or(0);
                let before = old.remove(idx).unwrap();
                p.id = before.id;
                p.alias = before.alias;
                p.favorite = before.favorite;
                p.edited = before.edited;
            }
        }
        // Keep personal overrides as local servers if the provider retired the original.
        for mut p in by_name
            .into_values()
            .flatten()
            .filter(|p| p.edited.is_some() || p.alias.is_some())
        {
            p.source = None;
            if let Some(config) = p.edited.take() {
                p.config = config
            }
            keep.push(p)
        }
        let report = json!({"id":entries[0].id,"count":entries.len(),"skipped":skipped,"group":id});
        keep.extend(entries);
        self.profiles = keep;
        Ok(report)
    }

    async fn refresh(&mut self, http: &reqwest::Client, id: &str, url: String) -> Result<Value> {
        if url.len() > 4096 {
            return Err("Слишком длинная ссылка".into());
        }
        if self
            .groups
            .iter()
            .any(|g| g.id != id && g.url.as_ref() == Some(&url))
        {
            return Err("Такая подписка уже есть".into());
        }
        let (body, meta) = updates::subscription(http, &url).await?;
        self.apply_feed(id, url, &body, meta)
    }

    fn edit(
        &mut self,
        id: &str,
        name: &str,
        input: Option<String>,
        target: Option<String>,
        copy: bool,
    ) -> Result<Value> {
        let mut p = self.find(id)?.clone();
        let name = title(name);
        if name.is_empty() {
            return Err("Укажите название сервера".into());
        }
        if let Some(raw) = input {
            let (mut parsed, skipped) = profiles::parse(&raw, None, p.group.clone())?;
            if parsed.len() != 1 || skipped != 0 {
                return Err("Для редактирования нужен один сервер".into());
            }
            let new = parsed.remove(0);
            if new.config != *p.edited.as_ref().unwrap_or(&p.config) {
                if p.source.is_some() {
                    p.edited = (new.config != p.config).then_some(new.config)
                } else {
                    p.config = new.config
                }
            }
        }
        p.alias = (name != p.name).then_some(name);
        if copy {
            p.id = Uuid::new_v4().to_string();
            p.source = None;
            p.favorite = false;
            if let Some(v) = p.edited.take() {
                p.config = v
            }
        }
        if let Some(group) = target {
            self.group(&group)?;
            if p.source.is_some() && group != p.group {
                return Err("Скопируйте сервер подписки в нужную группу".into());
            }
            p.group = group
        }
        let report = json!({"id":p.id,"group":p.group});
        if copy {
            self.profiles.push(p)
        } else {
            *self
                .profiles
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or(MISSING)? = p;
        }
        Ok(report)
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Action {
    Pin {
        id: String,
        index: usize,
    },
    Import {
        input: String,
        group: Option<String>,
        name: String,
    },
    Refresh {
        id: String,
    },
    Group {
        id: Option<String>,
        name: String,
        url: Option<String>,
        interval: u64,
    },
    Edit {
        id: String,
        name: String,
        input: Option<String>,
        target: Option<String>,
        copy: bool,
    },
    Reset {
        id: String,
    },
    Favorite {
        id: String,
    },
    Remove {
        id: String,
        group: bool,
    },
}
#[tauri::command]
pub async fn manage(state: State<'_, Client>, request: Action) -> Result<Value> {
    let label = match &request {
        Action::Import { .. } => "Импорт",
        Action::Refresh { .. } => "Обновление подписки",
        Action::Edit { .. } => "Изменение сервера",
        Action::Remove { .. } => "Удаление",
        Action::Group { .. } => "Настройки группы",
        Action::Pin { .. } => "Добавление узла",
        Action::Reset { .. } => "Сброс параметров",
        Action::Favorite { .. } => "Избранное",
    };
    let result = apply_request(&state, request).await;
    match &result {
        Ok(report) if report["count"].is_number() => {
            let skipped = report["skipped"].as_u64().unwrap_or_default();
            record(
                if skipped > 0 { "warn" } else { "ok" },
                "Серверы",
                format!(
                    "{label} · загружено {} · пропущено {skipped}",
                    report["count"]
                ),
            );
        }
        Err(e) => record("error", "Серверы", format!("{label} · {e}")),
        _ => {}
    }
    result
}
async fn apply_request(state: &Client, request: Action) -> Result<Value> {
    let _guard = state.operation.lock().await;
    let mut lib = state.library()?;
    let live = state.lock().session.as_ref().map(|s| s.id.clone());
    if let Some(active) = live {
        let group = &lib.find(&active)?.group;
        let affects = match &request {
            Action::Favorite { .. } | Action::Pin { .. } => false,
            Action::Edit { id, copy, .. } => !copy && *id == active,
            Action::Reset { id } => *id == active,
            Action::Remove { id, group: g } => {
                if *g {
                    id == group
                } else {
                    *id == active
                }
            }
            Action::Refresh { id } => id == group,
            Action::Group { id, url, .. } => id.as_ref() == Some(group) && url.is_some(),
            Action::Import { input, .. } => lib.group(group)?.url.as_deref() == Some(input.trim()),
        };
        if affects {
            return Err("Сначала отключите активный сервер".into());
        }
    }
    let report = match request {
        Action::Pin { id, index } => {
            let p = pin(lib.find(&id)?, index)?;
            let report = json!({"id":p.id,"group":p.group});
            lib.profiles.push(p);
            report
        }
        Action::Import { input, group, name } => {
            if input.len() > 4 * 1024 * 1024 {
                return Err("Максимальный размер — 4 МБ".into());
            }
            let raw = input.trim();
            if raw.starts_with("https://") || raw.starts_with("http://") {
                if group.is_some() {
                    return Err("Для добавления в группу используйте VLESS или JSON".into());
                }
                let id = if let Some(g) = lib.groups.iter().find(|g| g.url.as_deref() == Some(raw))
                {
                    g.id.clone()
                } else {
                    let id = Uuid::new_v4().to_string();
                    lib.groups.push(Group::new(id.clone(), title(&name)));
                    id
                };
                lib.refresh(&state.http, &id, raw.into()).await?
            } else {
                lib.append(raw, group, &name)?
            }
        }
        Action::Refresh { id } => {
            let url = lib.group(&id)?.url.clone().ok_or("У группы нет подписки")?;
            lib.refresh(&state.http, &id, url).await?
        }
        Action::Group {
            id,
            name,
            url,
            interval,
        } => {
            if !matches!(interval, 0 | 1 | 3 | 6 | 12 | 24 | 48 | 72 | 168) {
                return Err("Неверный интервал".into());
            }
            let name = title(&name);
            if name.is_empty() {
                return Err("Укажите название группы".into());
            }
            let id = lib.ensure_group(id, &name)?;
            let report = if let Some(url) = url {
                lib.refresh(&state.http, &id, url.trim().to_string())
                    .await?
            } else {
                json!({"group":id})
            };
            let g = lib.groups.iter_mut().find(|g| g.id == id).ok_or(MISSING)?;
            g.name = name;
            g.interval = interval;
            report
        }
        Action::Edit {
            id,
            name,
            input,
            target,
            copy,
        } => lib.edit(&id, &name, input, target, copy)?,
        Action::Favorite { id } => {
            let p = lib
                .profiles
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or(MISSING)?;
            p.favorite = !p.favorite;
            json!({})
        }
        Action::Reset { id } => {
            let p = lib
                .profiles
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or(MISSING)?;
            p.alias = None;
            p.edited = None;
            json!({})
        }
        Action::Remove { id, group } => {
            if group {
                lib.group(&id)?;
                lib.groups.retain(|g| g.id != id);
                lib.profiles.retain(|p| p.group != id)
            } else {
                lib.find(&id)?;
                lib.profiles.retain(|p| p.id != id)
            }
            json!({})
        }
    };
    state.save_library(&lib)?;
    Ok(report)
}

#[tauri::command]
pub fn configuration(state: State<Client>, id: String) -> Result<String> {
    let lib = state.library()?;
    let p = lib.find(&id)?;
    serde_json::to_string_pretty(p.edited.as_ref().unwrap_or(&p.config))
        .map_err(|_| "Не удалось открыть JSON".into())
}

// Only probe public TCP destinations in saved profiles, never arbitrary addresses from IPC.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

fn targets(config: &Value) -> Vec<(String, u16)> {
    let nodes = endpoints(config);
    let multiple = nodes.len() > 1;
    let mut seen = HashSet::new();
    nodes
        .iter()
        .filter_map(|node| {
            if (multiple && node["canPin"] != true)
                || matches!(
                    node["network"].as_str(),
                    Some("QUIC" | "KCP" | "HYSTERIA" | "UDP")
                )
                || matches!(
                    node["protocol"].as_str(),
                    Some("HYSTERIA" | "WIREGUARD" | "HYSTERIA2" | "TUIC")
                )
            {
                return None;
            }
            let addr = node["address"].as_str().filter(|s| !s.is_empty())?;
            let port = u16::try_from(node["port"].as_u64()?)
                .ok()
                .filter(|p| *p > 0)?;
            Some((addr.to_string(), port))
        })
        .filter(|pair| seen.insert(pair.clone()))
        .take(32)
        .collect()
}

fn public_ip(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a != 0
                && a < 224
                && !(a == 100 && (64..=127).contains(&b))
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_private()
                && !ip.is_documentation()
        }
        std::net::IpAddr::V6(ip) => {
            (ip.segments()[0] & 0xe000) == 0x2000
                && !(ip.segments()[0] == 0x2001 && ip.segments()[1] == 0xdb8)
        }
    }
}
async fn probe(addr: String, port: u16) -> std::result::Result<u64, &'static str> {
    let _slot = SLOTS.acquire().await.map_err(|_| "Отменено")?;
    let run = async {
        let ips = tokio::net::lookup_host((addr.as_str(), port))
            .await
            .map_err(|_| "Ошибка DNS")?;
        let list = ips
            .filter(|a| public_ip(a.ip()))
            .take(6)
            .collect::<Vec<_>>();
        if list.is_empty() {
            return Err("Нет публичного адреса");
        }
        for dest in list {
            let start = Instant::now();
            if tokio::net::TcpStream::connect(dest).await.is_ok() {
                return Ok((start.elapsed().as_millis() as u64).max(1));
            }
        }
        Err("TCP-соединение не установлено")
    };
    tokio::time::timeout(Duration::from_secs(4), run)
        .await
        .unwrap_or(Err("Время ожидания истекло"))
}

#[derive(Default, Serialize)]
pub struct Measurement {
    ms: Option<u64>,
    online: usize,
    checked: usize,
    reason: Option<&'static str>,
}

#[tauri::command]
pub async fn latency(
    state: State<'_, Client>,
    ids: Vec<String>,
) -> Result<HashMap<String, Measurement>> {
    if ids.len() > 8 {
        return Err("Не более восьми измерений за раз".into());
    }
    let lib = state.library()?;
    let mut tasks = tokio::task::JoinSet::new();
    let mut result = HashMap::<String, Measurement>::new();
    for id in ids {
        let p = lib.find(&id)?;
        let nodes = targets(p.edited.as_ref().unwrap_or(&p.config));
        let entry = result.entry(id.clone()).or_default();
        entry.checked = nodes.len();
        for (addr, port) in nodes {
            let key = id.clone();
            tasks.spawn(async move { (key, probe(addr, port).await) });
        }
    }
    while let Some(task) = tasks.join_next().await {
        let (key, probe) = task.map_err(|_| "Ошибка проверки задержки")?;
        let entry = result.get_mut(&key).unwrap();
        match probe {
            Ok(ms) => {
                entry.ms = Some(ms.min(entry.ms.unwrap_or(u64::MAX)));
                entry.online += 1;
            }
            Err(reason) => entry.reason = Some(reason),
        }
    }
    for m in result.values_mut() {
        let (level, msg) = if m.checked > 1 {
            (
                if m.online == m.checked { "ok" } else { "warn" },
                format!(
                    "Узлы балансировщика · ответили {} из {}{}",
                    m.online,
                    m.checked,
                    m.ms.map(|n| format!(" · минимум {n} мс"))
                        .unwrap_or_default()
                ),
            )
        } else if let Some(ms) = m.ms {
            ("ok", format!("Сервер ответил за {ms} мс"))
        } else {
            (
                "warn",
                m.reason.unwrap_or("Нет подходящего TCP-узла").to_string(),
            )
        };
        record(level, "TCP", msg);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    const URI: &str = "vless://9a2c5334-420d-4413-bf69-21b07f611f48@example.org:443?security=tls#A";
    #[test]
    fn tcp_checks() {
        for ip in [
            "127.0.0.1",
            "0.1.2.3",
            "100.64.10.1",
            "10.0.0.1",
            "::1",
            "::ffff:192.168.10.1",
            "fe80::1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()));
        }
        let config = json!({"routing":{"balancers":[{"tag":"bal","selector":["node"]}]},"outbounds":[
            {"tag":"node1","protocol":"vless","settings":{"address":"a.example","port":443}},
            {"tag":"node2","protocol":"vless","settings":{"address":"a.example","port":443}},
            {"tag":"node3","protocol":"vless","settings":{"address":"b.example","port":443}},
            {"tag":"node4","protocol":"hysteria","settings":{"address":"c.example","port":443}},
            {"tag":"other","protocol":"vless","settings":{"address":"extra.example","port":443}}
        ]});
        assert_eq!(
            targets(&config),
            vec![("a.example".into(), 443), ("b.example".into(), 443)]
        );
    }
    #[test]
    fn local_changes_survive() {
        let mut lib = Library::default();
        lib.groups.push(Group::new("one".into(), "Example".into()));
        let body = format!("{URI}\n{}", URI.replace("#A", "#B"));
        let url = "https://example.org/token".to_owned();
        lib.apply_feed("one", url.clone(), &body, Metadata::default())
            .unwrap();
        let id = lib.profiles[0].id.clone();
        lib.profiles[0].favorite = true;
        lib.edit(
            &id,
            "Edited",
            Some(URI.replace(":443", ":8443")),
            None,
            false,
        )
        .unwrap();
        lib.append(URI, Some("one".into()), "").unwrap();
        assert_eq!(lib.profiles.len(), 3);
        lib.apply_feed("one", url.clone(), &body, Metadata::default())
            .unwrap();
        let p = lib.find(&id).unwrap();
        assert!(p.favorite);
        assert_eq!(summary(p)["name"], "Edited");
        assert_eq!(summary(p)["endpoints"][0]["port"], 8443);
        assert_eq!(lib.profiles.len(), 3);
        assert!(!lib.summary().to_string().contains("token"));
        assert!(!lib.summary().to_string().contains("9a2c5334"));
        assert!(
            lib.apply_feed("one", url, "[]", Metadata::default())
                .is_err()
        );
        assert_eq!(lib.profiles.len(), 3);
    }
    #[test]
    fn metadata() {
        let m = Metadata::parse(
            &format!(
                "#profile-title: base64:VGVzdA==\n#subscription-userinfo: upload=3; download=4; total=100; expire=4000000000\n{URI}"
            ),
            &Default::default(),
        );
        assert_eq!(m.title, "Test");
        assert_eq!(m.used, Some(7));
        assert_eq!(m.total, Some(100));
        assert_eq!(m.expire, Some(4000000000));
    }
}
