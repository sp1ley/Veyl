use crate::{Client, Result, platform};
use serde_json::{Value, json};
use std::{fs, io, path::Path};
use tauri::State;
use url::{Host, Url};

fn normalize(input: &str) -> Result<Vec<String>> {
    let mut sites = vec![];
    for raw in input
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
    {
        let invalid = "Укажите домен, например example.org, или название TikTok";
        let site = if raw.eq_ignore_ascii_case("tiktok") {
            "tiktok".to_string()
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
                return Err("Можно добавить до 256 сайтов".into());
            }
        }
    }
    Ok(sites)
}

pub fn load(dir: &Path) -> Result<Vec<String>> {
    match fs::read_to_string(dir.join("bypass.txt")) {
        Ok(input) => normalize(&input),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err("Не удалось прочитать data/bypass.txt".into()),
    }
}

#[tauri::command]
pub fn bypass_sites(state: State<Client>) -> Result<Vec<String>> {
    load(&state.dir)
}

#[tauri::command]
pub fn save_bypass(state: State<Client>, input: String) -> Result<Vec<String>> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| "Подождите завершения текущей операции")?;
    let sites = normalize(&input)?;
    platform::save(&state.dir.join("bypass.txt"), sites.join("\n").as_bytes())?;
    Ok(sites)
}

// Work on the runtime copy only. Do not replace the subscription's default outbound
// or let a provider-defined "direct" tag choose how local exclusions are handled.
pub fn apply(config: &mut Value, sites: &[String]) -> Result<()> {
    if sites.is_empty() {
        return Ok(());
    }
    let domains: Vec<_> = sites
        .iter()
        .map(|site| match site.as_str() {
            "tiktok" => "geosite:tiktok".to_string(),
            _ => format!("domain:{site}"),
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
    let rule =
        json!({"type":"field","inboundTag":[inbound["tag"]],"domain":domains,"outboundTag":tag});
    // The internal DNS peer rule, when present, stays first.
    let index = usize::from(inbound["settings"]["dns"][0] == crate::profiles::DNS_PEER);
    if config["routing"].is_null() {
        config["routing"] = json!({});
    }
    let routing = config["routing"].as_object_mut().ok_or(invalid)?;
    let rules = routing.entry("rules").or_insert_with(|| json!([]));
    let rules = rules.as_array_mut().ok_or(invalid)?;
    rules.insert(index.min(rules.len()), rule);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domains_only() {
        assert_eq!(
            normalize("TikTok, *.Example.org.\nhttps://EXAMPLE.org/path?a=1;пример.рф").unwrap(),
            ["tiktok", "example.org", "xn--e1afmkfd.xn--p1ai"]
        );
        for input in [
            "*",
            "com",
            "example..org",
            "domain:example.org",
            "1.1.1.1",
            "https://a@b.org",
            "a.*.com",
        ] {
            assert!(normalize(input).is_err(), "{input}");
        }
        assert!(normalize(" ").unwrap().is_empty());
    }
    #[test]
    fn direct_is_not_part_of_the_proxy_pool() {
        let mut cfg = json!({"routing":{"balancers":[{"selector":["v"]}]},
            "inbounds":[{"tag":"veyl-in"}],"outbounds":[{"tag":"vpn"}]});
        apply(&mut cfg, &["example.org".into()]).unwrap();
        assert!(
            !cfg["outbounds"][1]["tag"]
                .as_str()
                .unwrap()
                .starts_with('v')
        );
    }
    #[test]
    fn overrides_provider_only_for_listed_domains() {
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
            apply(&mut cfg, &[]).unwrap();
            assert_eq!(cfg, before);
            apply(&mut cfg, &normalize("example.org tiktok").unwrap()).unwrap();
            let rules = &cfg["routing"]["rules"];
            if tun {
                assert_eq!(rules[0], before["routing"]["rules"][0]);
            }
            let n = usize::from(tun);
            assert_eq!(
                rules[n]["domain"],
                json!(["domain:example.org", "geosite:tiktok"])
            );
            assert_eq!(rules[n]["outboundTag"], "veyl-direct_");
            assert_eq!(rules[n + 1], raw["routing"]["rules"][0]);
            assert_eq!(cfg["outbounds"][0], raw["outbounds"][0]);
            assert_eq!(
                cfg["outbounds"].as_array().unwrap().last().unwrap()["protocol"],
                "freedom"
            );
            assert_eq!(p.config["routing"], raw["routing"]);
        }
    }
}
