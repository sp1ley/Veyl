use crate::Result;
use base64::{Engine, engine::general_purpose::*};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::collections::HashMap;
use url::{Host, Url};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
pub struct Profile {
    pub id: String,
    pub group: String,
    pub name: String,
    pub kind: String,
    pub source: Option<String>,
    pub config: V,
    #[serde(default)]
    pub route_only: Option<bool>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub edited: Option<V>,
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().to_string()
}

fn link(line: &str) -> Result<(String, V)> {
    let url = Url::parse(line).map_err(|_| "Некорректная ссылка VLESS")?;
    let address = match url.host().ok_or("Укажите адрес сервера")? {
        Host::Domain(d) => d.to_owned(),
        h => h.to_string().trim_matches(['[', ']']).to_owned(),
    };
    let port = url.port().filter(|p| *p > 0).ok_or("Укажите порт VLESS")?;
    let id = decode(url.username());
    if id.is_empty() || url.password().is_some() {
        return Err("Проверьте ID VLESS".into());
    }
    let q: HashMap<_, _> = url.query_pairs().collect();
    let get = |k: &str, d: &str| q.get(k).map(|x| x.as_ref()).unwrap_or(d).to_string();
    let network = get("type", "tcp");
    let security = get("security", "none");
    let mut stream = json!({"network":network,"security":security});
    let host = get("host", "");
    let path = get("path", "/");
    match network.as_str() {
        "tcp" | "raw" if get("headerType", "none") == "none" => (),
        "ws" => stream["wsSettings"] = json!({"host":host,"path":path}),
        "grpc" => {
            stream["grpcSettings"] = json!({"serviceName":get("serviceName",""),"authority":get("authority",""),"multiMode":get("mode","")=="multi"})
        }
        "httpupgrade" => stream["httpupgradeSettings"] = json!({"host":host,"path":path}),
        "xhttp" | "splithttp" => {
            let mut x = json!({"host":host,"path":path,"mode":get("mode","auto")});
            if let Some(extra) = q.get("extra") {
                x["extra"] =
                    serde_json::from_str(extra).map_err(|_| "Некорректный extra в XHTTP")?;
            }
            stream["xhttpSettings"] = x;
        }
        _ => {
            return Err(
                "Этот транспорт VLESS пока не поддерживается. Импортируйте JSON Xray.".into(),
            );
        }
    }
    let sni = get("sni", if host.is_empty() { &address } else { &host });
    match security.as_str() {
        "none" => (),
        "tls" => {
            let mut tls = json!({"serverName":sni,"fingerprint":get("fp","chrome")});
            if let Some(a) = q.get("alpn") {
                tls["alpn"] = json!(a.split(',').collect::<Vec<_>>())
            }
            stream["tlsSettings"] = tls;
        }
        "reality" => {
            if get("pbk", "").is_empty() {
                return Err("В ссылке REALITY нет pbk".into());
            }
            stream["realitySettings"] = json!({"serverName":sni,"fingerprint":get("fp","chrome"),"publicKey":get("pbk",""),"shortId":get("sid",""),"spiderX":get("spx",""),"mldsa65Verify":get("pqv","")});
        }
        _ => return Err("Неизвестный тип защиты VLESS".into()),
    }
    let settings = json!({"address":address,"port":port,"id":id,"encryption":get("encryption","none"),"flow":get("flow","")});
    let config = json!({"outbounds":[{"protocol":"vless","tag":"proxy","settings":settings,"streamSettings":stream}]});
    Ok((
        url.fragment()
            .filter(|s| !s.is_empty())
            .map(decode)
            .unwrap_or(address),
        config,
    ))
}

pub(crate) fn unpack(input: &str) -> Result<String> {
    let s = input.trim_start_matches('\u{feff}').trim();
    if s.starts_with(['[', '{']) || s.contains("://") {
        return Ok(s.into());
    }
    let plain: String = s.split_whitespace().collect();
    for codec in [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD] {
        if let Ok(bytes) = codec.decode(&plain)
            && let Ok(text) = String::from_utf8(bytes)
        {
            return Ok(text);
        }
    }
    Err("Нужна ссылка VLESS, подписка или JSON Xray".into())
}

// Configurations are client profiles. Do not import listeners, file paths or services.
fn validate(v: &V) -> Result<()> {
    match v {
        V::Object(m) => {
            for (k, value) in m {
                let lower = k.to_ascii_lowercase();
                if lower.ends_with("file")
                    || matches!(
                        lower.as_str(),
                        "masterkeylog"
                            | "browserforwarding"
                            | "dialerproxyfile"
                            | "sslkeylogfile"
                            | "acceptproxyprotocol"
                            | "proxyprotocol"
                            | "sockoptfile"
                            | "unix"
                            | "lua"
                    ) && !value.is_null()
                        && value != false
                {
                    return Err(
                        "Профиль содержит неподдерживаемые параметры файлов или расширений".into(),
                    );
                }
                if lower == "finalmask"
                    && let Some(obj) = value.as_object()
                    && obj
                        .keys()
                        .any(|key| !matches!(key.as_str(), "tcp" | "udp" | "quicParams"))
                {
                    return Err("Неизвестный параметр finalmask".into());
                }
                validate(value)?
            }
        }
        V::Array(a) => {
            for item in a {
                validate(item)?
            }
        }
        V::String(s)
            if s.starts_with("ext:")
                || s.starts_with("ext-ip:")
                || s.starts_with("ext-domain:") =>
        {
            return Err("Внешние базы в профилях не поддерживаются".into());
        }
        _ => (),
    }
    Ok(())
}

pub fn parse(input: &str, source: Option<String>, group: String) -> Result<(Vec<Profile>, usize)> {
    let decoded = unpack(input)?;
    let raw = decoded.trim().trim_start_matches('\u{feff}');
    let mut profiles = vec![];
    let mut skipped = 0;
    let mut add = |name: String, kind: &str, config: V, route_only: Option<bool>| -> Result<()> {
        if profiles.len() >= 1000 {
            return Err("Слишком много профилей. Максимум 1000 за импорт.".into());
        }
        validate(&config)?;
        profiles.push(Profile {
            id: Uuid::new_v4().to_string(),
            group: group.clone(),
            name: name.chars().filter(|c| !c.is_control()).take(120).collect(),
            kind: kind.into(),
            source: source.clone(),
            config,
            route_only,
            alias: None,
            favorite: false,
            edited: None,
        });
        Ok(())
    };
    if raw.starts_with(['{', '[']) {
        let data: V =
            serde_json::from_str(raw).map_err(|e| format!("Ошибка JSON в строке {}", e.line()))?;
        let entries = match data {
            V::Array(a) => a,
            v => vec![v],
        };
        let mut last_error = None;
        for (i, v) in entries.into_iter().enumerate() {
            let item = (|| -> Result<()> {
                let out = v
                    .get("outbounds")
                    .and_then(V::as_array)
                    .filter(|a| !a.is_empty())
                    .ok_or("JSON должен содержать непустой массив outbounds")?;
                if !out.iter().all(|o| o["protocol"].is_string()) {
                    return Err("Проверьте protocol в outbounds".into());
                }
                let name = v["remarks"]
                    .as_str()
                    .or(v["name"].as_str())
                    .or(out[0]["tag"].as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| format!("Xray {}", i + 1));
                let mut config = json!({});
                for key in [
                    "outbounds",
                    "routing",
                    "dns",
                    "policy",
                    "observatory",
                    "burstObservatory",
                    "fakedns",
                ] {
                    if let Some(x) = v.get(key) {
                        config[key] = x.clone()
                    }
                }
                for o in config["outbounds"].as_array_mut().unwrap() {
                    if o["protocol"] == "shadowsocks"
                        && let Some(servers) = o["settings"]["servers"].as_array()
                    {
                        let [server] = servers.as_slice() else {
                            return Err("Укажите один сервер Shadowsocks".into());
                        };
                        o["settings"] = server.clone();
                    }
                    if o["protocol"] == "vless"
                        && let Some(nodes) = o["settings"]["vnext"].as_array()
                    {
                        let [node] = nodes.as_slice() else {
                            return Err("Разделите несколько vnext на отдельные профили".into());
                        };
                        let [user] = node["users"]
                            .as_array()
                            .ok_or("Нет users в VLESS")?
                            .as_slice()
                        else {
                            return Err("Ожидается один пользователь VLESS".into());
                        };
                        let mut flat = user.as_object().ok_or("Ошибка users в VLESS")?.clone();
                        flat.insert("address".into(), node["address"].clone());
                        flat.insert("port".into(), node["port"].clone());
                        o["settings"] = V::Object(flat);
                    }
                }
                if let Some(rules) = config
                    .pointer_mut("/routing/rules")
                    .and_then(V::as_array_mut)
                {
                    for rule in rules {
                        if let Some(tags) = rule.get_mut("inboundTag").and_then(V::as_array_mut) {
                            for tag in tags {
                                if v["inbounds"].as_array().is_some_and(|ins| {
                                    ins.iter().any(|i| {
                                        i["tag"] == *tag
                                            && matches!(
                                                i["protocol"].as_str(),
                                                Some("socks" | "http" | "mixed" | "tun")
                                            )
                                    })
                                }) {
                                    *tag = json!("veyl-in");
                                }
                            }
                        }
                    }
                }
                // Retain the sniffing policy, never the provider's listeners.
                let route_only = v["inbounds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|i| {
                        matches!(
                            i["protocol"].as_str(),
                            Some("socks" | "http" | "mixed" | "tun")
                        ) && i["sniffing"]["enabled"] == true
                    })
                    .find_map(|i| i["sniffing"]["routeOnly"].as_bool());
                add(name, "JSON", config, route_only)
            })();
            if let Err(e) = item {
                skipped += 1;
                last_error = Some(e);
            }
        }
        if profiles.is_empty()
            && let Some(error) = last_error
        {
            return Err(error);
        }
    } else {
        for line in raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            if !line.starts_with("vless://") {
                skipped += 1;
                continue;
            }
            match link(line) {
                Ok((name, config)) => add(name, "VLESS", config, None)?,
                Err(_) if source.is_some() || raw.lines().count() > 1 => skipped += 1,
                Err(e) => return Err(e),
            }
        }
    }
    if profiles.is_empty() {
        return Err("Не найдено совместимых профилей VLESS или JSON".into());
    }
    Ok((profiles, skipped))
}

// The addresses belong to the TUN subnets. Only DNS packets addressed to
// these peers are handled by Xray's DNS client. The profile's DoH connections
// and all other packets still traverse its original routing rules.
pub const DNS_PEER: &str = "10.75.0.2";
const DNS_PEER6: &str = "fd75::2";
fn profile_dns(config: &mut V, tag: &str) -> bool {
    let Some(servers) = config.pointer("/dns/servers").and_then(V::as_array) else {
        return false;
    };
    // Avoid feeding DNS resolution back into a local/hostname resolver.
    // Retain custom DNS policy instead of hijacking existing DNS outbounds.
    if servers.is_empty()
        || !servers.iter().all(|server| {
            let Some(address) = server.as_str().or_else(|| server["address"].as_str()) else {
                return false;
            };
            Url::parse(address).is_ok_and(|url| {
                url.scheme() == "https" && matches!(url.host(), Some(Host::Ipv4(_) | Host::Ipv6(_)))
            })
        })
    {
        return false;
    }
    let Some(out) = config["outbounds"].as_array() else {
        return false;
    };
    if out.iter().any(|o| o["protocol"] == "dns") {
        return false;
    }
    if !config["routing"].is_null() && !config["routing"].is_object() {
        return false;
    }
    if !config["routing"]["rules"].is_null() && !config["routing"]["rules"].is_array() {
        return false;
    }
    let mut name = "veyl-dns".to_string();
    while out.iter().any(|o| o["tag"] == name) {
        name.push('_')
    }
    // Appending is essential. The first outbound is the default proxy.
    config["outbounds"].as_array_mut().unwrap().push(json!({
        "protocol":"dns","tag": name, "settings":{}
    }));
    if config["routing"]["rules"].is_null() {
        config["routing"]["rules"] = json!([])
    }
    config["routing"]["rules"].as_array_mut().unwrap().insert(
        0,
        json!({
            "type":"field","inboundTag":[tag],"ip":[DNS_PEER,DNS_PEER6],
            "network":"tcp,udp","port":"53","outboundTag":name
        }),
    );
    true
}

// The Windows DNS client cannot use a physical interface under the guard.
// Keep provider DNS and routing. For simple profiles use IP-based DoH for
// Xray's own dials (including domain-based freedom exceptions).
pub fn protected_dns(config: &mut V) -> Result<()> {
    let builtin = config["dns"].is_null();
    if builtin {
        config["dns"] = json!({"servers":["https+local://1.1.1.1/dns-query"]});
    }
    let invalid = "Проверьте правила маршрутизации в профиле";
    for out in config["outbounds"].as_array_mut().ok_or(invalid)? {
        // A provider resolver routed through the proxy must not be used
        // recursively to resolve the proxy itself.
        if !builtin && out["protocol"] != "freedom" {
            continue;
        }
        if !out.is_object()
            || (!out["streamSettings"].is_null() && !out["streamSettings"].is_object())
        {
            return Err(invalid.into());
        }
        let socket = &mut out["streamSettings"]["sockopt"];
        if !socket.is_null() && !socket.is_object() {
            return Err(invalid.into());
        }
        if socket["domainStrategy"].is_null() {
            socket["domainStrategy"] = json!("ForceIP");
        }
    }
    Ok(())
}

pub fn runtime(profile: &Profile, tun: bool, port: u16, tag: &str) -> V {
    let mut config = profile.edited.as_ref().unwrap_or(&profile.config).clone();
    config["log"] = json!({"loglevel":"warning"});
    let dns_from_profile = tun && profile_dns(&mut config, tag);
    // Older saved JSON profiles lack the original inbound. For DoH profiles
    // use the sniffed domain so a tunnel behaves like a hostname-based proxy.
    let route_only = !tun || profile.route_only.unwrap_or(!dns_from_profile);
    let sniff = json!({"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":route_only});
    let mut inbound = if tun {
        json!({"protocol":"tun","settings":{"name":"Veyl","mtu":1500,"gateway":["10.75.0.1/30","fd75::1/126"],"dns":["1.1.1.1","2606:4700:4700::1111"],"autoSystemRoutingTable":["0.0.0.0/0","::/0"],"autoOutboundsInterface":"auto","autoSystemWfpBlockLeak":["dns"]}})
    } else {
        json!({"listen":"127.0.0.1","port":port,"protocol":"mixed","settings":{"udp":true}})
    };
    if dns_from_profile {
        inbound["settings"]["dns"] = json!([DNS_PEER, DNS_PEER6]);
    }
    inbound["tag"] = json!(tag);
    inbound["sniffing"] = sniff;
    config["inbounds"] = json!([inbound]);
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const SAMPLE: &str = "vless://9a2c5334-420d-4413-bf69-21b07f611f48@example.org:443?security=tls&type=ws&path=%2Fa#Test%20One";
    #[test]
    fn protected_dns_preserves_direct_rules_and_provider_settings() {
        for tun in [true, false] {
            let profile = parse(SAMPLE, None, "test".into()).unwrap().0.remove(0);
            let mut cfg = runtime(&profile, tun, 1080, "veyl-in");
            crate::bypass::apply(
                &mut cfg,
                &crate::bypass::Rules {
                    sites: vec!["example.org".into()],
                    ..Default::default()
                },
            )
            .unwrap();
            let before = cfg.clone();
            protected_dns(&mut cfg).unwrap();
            assert_eq!(cfg["routing"], before["routing"]);
            assert_eq!(cfg["outbounds"][1]["protocol"], "freedom");
            assert_eq!(
                cfg["outbounds"][1]["streamSettings"]["sockopt"]["domainStrategy"],
                "ForceIP"
            );
            assert_eq!(cfg["dns"]["servers"][0], "https+local://1.1.1.1/dns-query");
            let mut custom = before.clone();
            let dns = json!({"servers":["https://9.9.9.9/dns-query"]});
            custom["dns"] = dns.clone();
            protected_dns(&mut custom).unwrap();
            assert_eq!(custom["dns"], dns);
            assert_eq!(custom["outbounds"][0], before["outbounds"][0]);
        }
    }

    #[test]
    fn tun_dns_is_scoped_to_the_adapter() {
        let (p,_)=parse(r#"{"dns":{"servers":["https://8.8.8.8/dns-query","https://8.8.4.4/dns-query"],"queryStrategy":"UseIP"},"routing":{"domainStrategy":"IPIfNonMatch","rules":[{"network":"tcp,udp","balancerTag":"auto"}],"balancers":[{"tag":"auto","selector":["node"]}]},"outbounds":[{"tag":"node1","protocol":"vless"},{"tag":"veyl-dns","protocol":"blackhole"}]}"#,None,"a".into()).unwrap();
        let original = &p[0].config;
        let tun = runtime(&p[0], true, 0, "adapter");
        let mixed = runtime(&p[0], false, 8765, "mixed");
        assert_eq!(mixed["routing"], original["routing"]);
        assert_eq!(mixed["outbounds"], original["outbounds"]);
        assert_eq!(tun["dns"], original["dns"]);
        assert_eq!(tun["outbounds"][0], original["outbounds"][0]);
        assert_eq!(tun["routing"]["rules"][1], original["routing"]["rules"][0]);
        assert_eq!(
            tun["routing"]["balancers"],
            original["routing"]["balancers"]
        );
        let first = &tun["routing"]["rules"][0];
        assert_eq!(first["port"], "53");
        assert_eq!(first["ip"], tun["inbounds"][0]["settings"]["dns"]);
        assert_eq!(first["inboundTag"], json!(["adapter"]));
        assert_eq!(first["outboundTag"], "veyl-dns_");
        assert_eq!(first["outboundTag"], tun["outbounds"][2]["tag"]);
        for server in ["localhost", "https://resolver.example/dns-query"] {
            let mut custom = p[0].clone();
            custom.config["dns"]["servers"] = json!([server]);
            assert_eq!(
                runtime(&custom, true, 0, "adapter")["routing"],
                original["routing"]
            );
        }
    }

    #[test]
    fn subscription() {
        let (p, n) = parse(
            &STANDARD.encode(format!("{SAMPLE}\nss://ignored\n{SAMPLE}")),
            Some("https://example.org".into()),
            "a".into(),
        )
        .unwrap();
        assert_eq!((p.len(), n), (2, 1));
        assert_eq!(p[0].name, "Test One");
        assert_eq!(
            p[0].config["outbounds"][0]["streamSettings"]["wsSettings"]["path"],
            "/a"
        );
    }
    #[test]
    fn custom() {
        let (p,_)=parse(r#"[{"inbounds":[{"listen":"0.0.0.0"}],"api":{},"log":{"access":"bad"},"outbounds":[{"protocol":"freedom"}],"routing":{"rules":[]}}]"#,None,"a".into()).unwrap();
        for tun in [true, false] {
            let v = runtime(&p[0], tun, 12345, "proxy-in");
            assert!(v["api"].is_null() && v["log"]["access"].is_null());
            assert_eq!(v["routing"]["rules"], json!([]));
            assert_eq!(
                v["inbounds"][0]["protocol"],
                if tun { "tun" } else { "mixed" }
            );
        }
    }
    #[test]
    fn mixed_subscription() {
        let input = r#"[{"remarks":"A","outbounds":[{"protocol":"hysteria","streamSettings":{"finalmask":{"quicParams":{"debug":false}}}}]},
        {"remarks":"B","outbounds":[{"protocol":"shadowsocks","settings":{"servers":[{"address":"example.org","port":443}]}}]},
        {"remarks":"C","outbounds":[{"protocol":"vless","streamSettings":{"finalmask":{"tcp":[{"type":"fragment","settings":{}}]}}}]},
        {"outbounds":[{"protocol":"vless","keyFile":"bad"}]}]"#;
        let (p, n) = parse(input, None, "sample".into()).unwrap();
        assert_eq!((p.len(), n), (3, 1));
        assert_eq!(p[1].config["outbounds"][0]["settings"]["port"], 443);
    }

    #[test]
    #[ignore = "Local validation only, requires VEYL_SAMPLE and VEYL_XRAY_DIR"]
    fn local_json_compatibility() {
        let json = std::fs::read_to_string(std::env::var("VEYL_SAMPLE").unwrap()).unwrap();
        let dir = std::path::PathBuf::from(std::env::var("VEYL_XRAY_DIR").unwrap());
        let expected = serde_json::from_str::<V>(&json)
            .unwrap()
            .as_array()
            .unwrap()
            .len();
        let (rows, skipped) = parse(&json, None, "sample".into()).unwrap();
        assert_eq!((rows.len(), skipped), (expected, 0));
        let mut pinned = 0;
        let mut dns = 0;
        let mut names = 0;
        for (i, p) in rows.iter().enumerate() {
            if p.config.pointer("/routing/balancers/0").is_some() {
                for (n, item) in p.config["outbounds"].as_array().unwrap().iter().enumerate() {
                    if item["protocol"] != "vless" {
                        continue;
                    }
                    let single = crate::library::pin(p, n).unwrap();
                    assert!(single.config.pointer("/routing/balancers").is_none());
                    crate::engine::test(&dir, &runtime(&single, false, 12121, "veyl-in")).unwrap();
                    pinned += 1;
                }
            }
            for tun in [true, false] {
                let config = runtime(p, tun, 12121, "veyl-in");
                if tun && config["inbounds"][0]["settings"]["dns"][0] == DNS_PEER {
                    dns += 1
                }
                if tun && config["inbounds"][0]["sniffing"]["routeOnly"] == false {
                    names += 1
                }
                crate::engine::test(&dir, &config)
                    .unwrap_or_else(|_| panic!("profile {} tun={tun}", i + 1));
            }
        }
        println!(
            "{} profiles passed both modes, {pinned} individual nodes verified, {dns} TUN DNS routes, {names} hostname overrides",
            rows.len()
        );
    }

    #[test]
    fn invalid() {
        for raw in [
            "",
            "vless://bad",
            "[]",
            "{}",
            r#"{"outbounds":[{"protocol":"vless","keyFile":"bad"}]}"#,
        ] {
            assert!(parse(raw, None, "a".into()).is_err())
        }
    }
}
