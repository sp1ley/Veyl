use crate::{Client, Result, platform, updates};
use prost::Message;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io, path::Path};
use tauri::State;
use url::{Host, Url};

const LIMIT: &str = "В списке может быть до 256 записей";

fn normalize(input: &str) -> Result<Vec<String>> {
    let mut sites = vec![];
    for raw in input
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
    {
        let invalid = "Укажите домен или группу GeoSite";
        let site = if !raw.contains('.') {
            let lower = raw.to_ascii_lowercase();
            let group = lower.strip_prefix("geosite:").unwrap_or(&lower);
            if group.len() > 253
                || !group.split('@').all(|part| {
                    part.bytes().any(|b| b.is_ascii_alphanumeric())
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'!'))
                })
            {
                return Err(invalid.into());
            }
            group.to_owned()
        } else {
            let raw = raw.strip_prefix("*.").unwrap_or(raw);
            let host = if raw.contains("://") {
                let url = Url::parse(raw).map_err(|_| invalid)?;
                if !matches!(url.scheme(), "http" | "https")
                    || !url.username().is_empty()
                    || url.password().is_some()
                {
                    return Err(invalid.into());
                }
                url.host_str().ok_or(invalid)?.to_owned()
            } else {
                raw.to_owned()
            };
            let Host::Domain(domain) =
                Host::parse(host.trim_end_matches('.')).map_err(|_| invalid)?
            else {
                return Err(invalid.into());
            };
            if domain.len() > 253
                || !domain.contains('.')
                || domain.split('.').any(|label| {
                    label.is_empty()
                        || label.len() > 63
                        || label.starts_with('-')
                        || label.ends_with('-')
                        || !label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return Err(invalid.into());
            }
            domain
        };
        if !sites.contains(&site) {
            sites.push(site);
            if sites.len() > 256 {
                return Err(LIMIT.into());
            }
        }
    }
    Ok(sites)
}

// Decode only the GeoSiteList and GeoSite names. Xray expands the domain
// records (including attribute filters) from this same database at startup.
#[derive(Message)]
struct GeoSiteList {
    #[prost(message, repeated, tag = "1")]
    entries: Vec<GeoSite>,
}

#[derive(Message)]
struct GeoSite {
    #[prost(string, tag = "1")]
    name: String,
}

fn check_groups(base: &Path, sites: &[String]) -> Result<()> {
    let mut groups = sites.iter().filter(|s| !s.contains('.')).peekable();
    if groups.peek().is_none() {
        return Ok(());
    }
    let error = "Не удалось прочитать базу GeoSite. Обновите базы Geo.";
    let bytes = fs::read(base.join("geosite.dat")).map_err(|_| error)?;
    let list = GeoSiteList::decode(bytes.as_slice()).map_err(|_| error)?;
    for group in groups {
        let name = group.split('@').next().unwrap();
        if !list
            .entries
            .iter()
            .any(|g| g.name.eq_ignore_ascii_case(name))
        {
            return Err(format!("Группа GeoSite не найдена · {name}"));
        }
    }
    Ok(())
}

fn normalize_apps(input: &str) -> Result<Vec<String>> {
    let mut apps = vec![];
    for name in input.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if !name.to_ascii_lowercase().ends_with(".exe")
            || name.len() == 4
            || name.encode_utf16().count() > 255
            || name
                .chars()
                .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        {
            return Err("Укажите имя файла с расширением .exe без пути".into());
        }
        // Xray matches the name case-sensitively and strips a lowercase .exe.
        let app = format!("{}.exe", &name[..name.len() - 4]);
        if !apps.contains(&app) {
            apps.push(app);
            if apps.len() > 256 {
                return Err(LIMIT.into());
            }
        }
    }
    Ok(apps)
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum List {
    Sites,
    Apps,
}

impl List {
    fn file(self) -> &'static str {
        match self {
            Self::Sites => "bypass.txt",
            Self::Apps => "bypass-apps.txt",
        }
    }
    fn parse(self, input: &str) -> Result<Vec<String>> {
        match self {
            Self::Sites => normalize(input),
            Self::Apps => normalize_apps(input),
        }
    }
    pub fn load(self, dir: &Path) -> Result<Vec<String>> {
        match fs::read_to_string(dir.join(self.file())) {
            Ok(input) => self.parse(&input),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(_) => Err(format!(
                "Не удалось прочитать список исключений · {}",
                self.file()
            )),
        }
    }
}

#[tauri::command]
pub fn bypass_list(state: State<Client>, kind: List) -> Result<Vec<String>> {
    kind.load(&state.dir)
}

#[tauri::command]
pub async fn save_bypass(
    state: State<'_, Client>,
    kind: List,
    input: String,
) -> Result<Vec<String>> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| "Подождите завершения текущей операции")?;
    let entries = kind.parse(&input)?;
    if matches!(kind, List::Sites) && entries.iter().any(|s| !s.contains('.')) {
        let dir = state.dir.join("xray");
        let base = updates::current(&dir)?
            .ok_or("Сначала установите Xray-core")?
            .path(&dir);
        check_groups(&base, &entries)?;
    }
    platform::save(&state.dir.join(kind.file()), entries.join("\n").as_bytes())?;
    Ok(entries)
}

#[derive(Default)]
pub struct Rules {
    pub sites: Vec<String>,
    pub apps: Vec<String>,
}

pub fn load(dir: &Path, base: &Path) -> Result<Rules> {
    let sites = List::Sites.load(dir)?;
    // A Geo update may have removed a previously saved group. Check before
    // replacing a live session, but let the settings UI edit the old list.
    check_groups(base, &sites)?;
    Ok(Rules {
        sites,
        apps: List::Apps.load(dir)?,
    })
}

// Work on the runtime copy only. Do not replace the subscription's default outbound
// or let a provider-defined "direct" tag choose how local exclusions are handled.
pub fn apply(config: &mut Value, bypass: &Rules) -> Result<()> {
    if bypass.sites.is_empty() && bypass.apps.is_empty() {
        return Ok(());
    }
    let domains: Vec<_> = bypass
        .sites
        .iter()
        .map(|site| {
            if site.contains('.') {
                format!("domain:{site}")
            } else {
                format!("geosite:{site}")
            }
        })
        .collect();
    let invalid = "Проверьте правила маршрутизации в профиле";
    // Balancers select outbounds by prefix. A new match would also send
    // unrelated traffic directly, even when it did not match a local rule.
    let selectors: Vec<_> = config
        .pointer("/routing/balancers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|b| b["selector"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let out = config["outbounds"].as_array().ok_or(invalid)?;
    let tag = ["veyl-direct", "_veyl-direct", "local-direct"]
        .into_iter()
        .map(|name| {
            let mut tag = name.to_owned();
            while out.iter().any(|o| o["tag"] == tag) {
                tag.push('_');
            }
            tag
        })
        .find(|name| !selectors.iter().any(|prefix| name.starts_with(prefix)))
        .ok_or("Список исключений конфликтует с балансировщиком подписки")?;
    let out = config["outbounds"].as_array_mut().ok_or(invalid)?;
    out.push(json!({"tag":tag, "protocol":"freedom", "settings":{}}));
    let inbound = &config["inbounds"][0];
    let inbound_tag = inbound["tag"].clone();
    // The internal DNS peer rule, when present, stays first.
    let index = usize::from(inbound["settings"]["dns"][0] == crate::profiles::DNS_PEER);
    if config["routing"].is_null() {
        config["routing"] = json!({});
    }
    let routing = config["routing"].as_object_mut().ok_or(invalid)?;
    let rules = routing.entry("rules").or_insert_with(|| json!([]));
    let rules = rules.as_array_mut().ok_or(invalid)?;
    // Xray ANDs different fields of a rule. Each list must work independently.
    for (key, values) in [("process", &bypass.apps), ("domain", &domains)] {
        if !values.is_empty() {
            let rule =
                json!({"type":"field","inboundTag":[inbound_tag],(key):values,"outboundTag":tag});
            rules.insert(index.min(rules.len()), rule);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_and_domains() {
        assert_eq!(
            normalize("TikTok, *.Example.org.\nhttps://EXAMPLE.org/path?a=1;пример.рф").unwrap(),
            ["tiktok", "example.org", "xn--e1afmkfd.xn--p1ai"]
        );
        for input in [
            "*",
            "geosite:",
            "google@@cn",
            "geosite:google.com",
            "ext:other:google",
            "example..org",
            "domain:example.org",
            "1.1.1.1",
            "https://a@b.org",
            "a.*.com",
        ] {
            assert!(normalize(input).is_err(), "{input}");
        }
        assert!(normalize(" ").unwrap().is_empty());
        assert_eq!(
            normalize("Google geosite:GOOGLE google.com youtube CATEGORY-AI-!CN geosite:google@cn")
                .unwrap(),
            [
                "google",
                "google.com",
                "youtube",
                "category-ai-!cn",
                "google@cn"
            ]
        );
    }

    #[test]
    fn names_only_and_no_catch_all() {
        assert_eq!(
            normalize_apps(" Discord.exe\r\nMy App.EXE\nDiscord.exe ").unwrap(),
            ["Discord.exe", "My App.exe"]
        );
        for bad in [
            "*.exe",
            "Discord",
            ".exe",
            "xray/",
            r"C:\bin\app.exe",
            "foo/bar.exe",
            "a:app.exe",
        ] {
            assert!(normalize_apps(bad).is_err(), "{bad}");
        }
        let mut cfg = json!({"inbounds":[{"tag":"veyl-in"}],"outbounds":[{"tag":"proxy"}]});
        apply(
            &mut cfg,
            &Rules {
                sites: vec![],
                apps: vec!["Discord.exe".into()],
            },
        )
        .unwrap();
        assert_eq!(
            cfg["routing"]["rules"],
            json!([{
                "type":"field","inboundTag":["veyl-in"],"process":["Discord.exe"],"outboundTag":"veyl-direct"
            }])
        );
    }

    #[test]
    fn check_groups_before_replacing_session() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("bypass.txt"), "google.com").unwrap();
        assert!(load(&dir, &dir).unwrap().apps.is_empty());
        fs::write(dir.join("bypass.txt"), "google.com\ngoogle").unwrap();
        fs::write(dir.join("bypass-apps.txt"), "Discord.exe").unwrap();
        assert!(load(&dir, &dir).is_err());
        let db = GeoSiteList {
            entries: vec![GeoSite {
                name: "GOOGLE".into(),
            }],
        };
        fs::write(dir.join("geosite.dat"), db.encode_to_vec()).unwrap();
        let rules = load(&dir, &dir).unwrap();
        assert_eq!(rules.sites, ["google.com", "google"]);
        assert_eq!(rules.apps, ["Discord.exe"]);
        assert!(
            check_groups(&dir, &normalize("google gooogle").unwrap())
                .unwrap_err()
                .contains("gooogle")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires VEYL_XRAY_DIR with official geosite.dat"]
    fn bundled_groups() {
        let path = std::env::var("VEYL_XRAY_DIR").unwrap();
        let dir = Path::new(&path);
        check_groups(
            dir,
            &normalize("google youtube discord tiktok geolocation-!cn google@cn").unwrap(),
        )
        .unwrap();
        assert!(check_groups(dir, &normalize("veyl-unknown-group").unwrap()).is_err());
    }
    #[test]
    fn direct_is_not_part_of_the_proxy_pool() {
        let mut cfg = json!({"routing":{"balancers":[{"selector":["v"]}]},
            "inbounds":[{"tag":"veyl-in"}],"outbounds":[{"tag":"vpn"}]});
        apply(
            &mut cfg,
            &Rules {
                sites: vec!["example.org".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            !cfg["outbounds"][1]["tag"]
                .as_str()
                .unwrap()
                .starts_with('v')
        );
    }
    #[test]
    fn independent_rules_precede_provider_and_follow_dns() {
        let raw = json!({"dns":{"servers":["https://1.1.1.1/dns-query"]},
            "outbounds":[{"protocol":"blackhole","tag":"veyl-direct"}],
            "routing":{"rules":[{"network":"tcp,udp","outboundTag":"veyl-direct"}]}});
        let p = crate::profiles::parse(&raw.to_string(), None, "local".into())
            .unwrap()
            .0
            .remove(0);
        for tun in [true, false] {
            let mut cfg = crate::profiles::runtime(&p, tun, 1080, "veyl-in");
            let before = cfg.clone();
            apply(&mut cfg, &Rules::default()).unwrap();
            assert_eq!(cfg, before);
            apply(
                &mut cfg,
                &Rules {
                    sites: normalize("example.org google geosite:youtube tiktok").unwrap(),
                    apps: normalize_apps("Discord.exe").unwrap(),
                },
            )
            .unwrap();
            let rules = &cfg["routing"]["rules"];
            if tun {
                assert_eq!(rules[0], before["routing"]["rules"][0]);
            }
            let n = usize::from(tun);
            assert_eq!(
                rules[n]["domain"],
                json!([
                    "domain:example.org",
                    "geosite:google",
                    "geosite:youtube",
                    "geosite:tiktok"
                ])
            );
            assert_eq!(rules[n]["outboundTag"], "veyl-direct_");
            assert!(rules[n].get("process").is_none());
            assert!(rules[n + 1].get("domain").is_none());
            assert_eq!(rules[n + 1]["process"], json!(["Discord.exe"]));
            assert_eq!(rules[n + 1]["outboundTag"], "veyl-direct_");
            assert_eq!(rules[n + 2], raw["routing"]["rules"][0]);
            assert_eq!(cfg["outbounds"][0], raw["outbounds"][0]);
            assert_eq!(
                cfg["outbounds"].as_array().unwrap().last().unwrap()["protocol"],
                "freedom"
            );
            assert_eq!(p.config["routing"], raw["routing"]);
        }
    }
}
