//! Discover stable tags without consuming GitHub's REST API quota. These
//! results are for display only. Installation independently verifies assets.
use super::{BAD, CORE, IP, NET, SITE, Versions, app, check_github_limit, client_builder};
use crate::{Result, journal, platform};
use reqwest::{Client, header::LOCATION, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TTL: u64 = 6 * 60 * 60;
const FILE: &str = "update-check.json";

#[derive(Serialize, Deserialize)]
struct Snapshot {
    checked_at: u64,
    app_tag: String,
    versions: Versions,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub checked_at: u64,
    pub versions: Versions,
    pub app_update: Option<String>,
    pub app_error: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn valid_tag(tag: &str) -> bool {
    (1..=128).contains(&tag.len())
        && tag.bytes().any(|b| b.is_ascii_digit())
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

fn redirect_tag(repo: &str, location: &str) -> Result<String> {
    let path = location
        .strip_prefix("https://github.com")
        .unwrap_or(location);
    path.strip_prefix(&format!("/{repo}/releases/tag/"))
        .filter(|tag| valid_tag(tag))
        .map(str::to_owned)
        .ok_or_else(|| BAD.into())
}

async fn latest_tag(http: &Client, repo: &str) -> Result<String> {
    let response = http
        .head(format!("https://github.com/{repo}/releases/latest"))
        .send()
        .await
        .map_err(|_| NET)?;
    check_github_limit(&response)?;
    if !response.status().is_redirection() {
        return Err(format!("HTTP {}. {BAD}", response.status().as_u16()));
    }
    let location = response
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(BAD)?;
    redirect_tag(repo, location)
}

fn cached(path: &Path, time: u64) -> Option<CheckResult> {
    let data: Snapshot = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let versions = data.versions;
    if time.checked_sub(data.checked_at)? >= TTL
        || ![&data.app_tag, &versions.core, &versions.ip, &versions.site]
            .iter()
            .all(|s| valid_tag(s))
    {
        return None;
    }
    // The executable may have changed since the previous check.
    let version = app::newer_version(&data.app_tag).ok()?;
    Some(CheckResult {
        checked_at: data.checked_at,
        versions,
        app_update: version.map(|v| v.to_string()),
        app_error: None,
    })
}

pub async fn check(dir: &Path, force: bool) -> Result<CheckResult> {
    let path = dir.join(FILE);
    if !force && let Some(result) = cached(&path, now()) {
        return Ok(result);
    }
    // Do not follow Location: we only need the tag, not the release page.
    let http = client_builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| NET)?;
    let (app, core, ip, site) = tokio::join!(
        latest_tag(&http, app::REPO),
        latest_tag(&http, CORE),
        latest_tag(&http, IP),
        latest_tag(&http, SITE),
    );
    for (name, result) in [(CORE, &core), (IP, &ip), (SITE, &site)] {
        if let Err(error) = result {
            journal::record("warn", "Обновления", format!("{name} · {error}"));
        }
    }
    let versions = Versions {
        core: core.unwrap_or_default(),
        ip: ip.unwrap_or_default(),
        site: site.unwrap_or_default(),
    };
    let checked_at = now();
    let (app_tag, app_update, app_error) = match app.and_then(|tag| {
        let version = app::newer_version(&tag)?;
        Ok((tag, version))
    }) {
        Ok((tag, version)) => (tag, version.map(|v| v.to_string()), None),
        Err(error) => (String::new(), None, Some(error)),
    };
    // A partial failure must neither hide other results nor poison the cache.
    if app_error.is_none()
        && !versions.core.is_empty()
        && !versions.ip.is_empty()
        && !versions.site.is_empty()
    {
        let snapshot = Snapshot {
            checked_at,
            app_tag,
            versions: versions.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&snapshot)
            && let Err(error) = platform::save(&path, &bytes)
        {
            journal::record("warn", "Обновления", error);
        }
    }
    Ok(CheckResult {
        checked_at,
        versions,
        app_update,
        app_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_expected_release_targets_are_accepted() {
        assert_eq!(
            redirect_tag(
                app::REPO,
                "https://github.com/sp1ley/Veyl/releases/tag/v0.7.1"
            )
            .unwrap(),
            "v0.7.1"
        );
        assert_eq!(
            redirect_tag(IP, "/v2fly/geoip/releases/tag/202612050636").unwrap(),
            "202612050636"
        );
        for invalid in [
            "https://github.com.example.com/sp1ley/Veyl/releases/tag/v1.0.0",
            "https://github.com/other/Veyl/releases/tag/v1.0.0",
            "http://github.com/sp1ley/Veyl/releases/tag/v1.0.0",
            "/sp1ley/Veyl/releases/latest",
            "/sp1ley/Veyl/releases/tag/",
            "/sp1ley/Veyl/releases/tag/v1.0.0/extra",
            "/sp1ley/Veyl/releases/tag/v1.0.0?foo",
            "/login",
        ] {
            assert!(redirect_tag(app::REPO, invalid).is_err(), "{invalid}");
        }
    }

    fn fixture(path: &Path, time: u64, tag: &str) {
        let data = Snapshot {
            checked_at: time,
            app_tag: tag.into(),
            versions: Versions {
                core: "v1.0.0".into(),
                ip: "123".into(),
                site: "456".into(),
            },
        };
        fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn restart_reuses_only_fresh_valid_tags() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let path = dir.join(FILE);
        let time = now() - 600;
        fixture(&path, time, "v10.11.12");
        let report = check(&dir, false).await.unwrap();
        assert_eq!(report.checked_at, time);
        assert_eq!(report.app_update.as_deref(), Some("10.11.12"));
        assert_eq!(report.versions.site, "456");
        assert!(cached(&path, time + TTL - 1).is_some());
        assert!(cached(&path, time + TTL).is_none());
        assert!(cached(&path, time - 1).is_none());
        fixture(&path, time, env!("CARGO_PKG_VERSION"));
        assert!(cached(&path, time).unwrap().app_update.is_none());
        fixture(&path, time, "v10.11.12-beta.1");
        assert!(cached(&path, time).unwrap().app_update.is_none());
        fixture(&path, time, "not-a-version");
        assert!(cached(&path, time).is_none());
        fs::write(&path, b"unfinished").unwrap();
        assert!(cached(&path, time).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    #[ignore = "queries four public GitHub release redirects without downloading assets"]
    async fn live_discovery() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let path = dir.join(FILE);
        fixture(&path, now() - 600, "v10.11.12");
        let result = check(&dir, true).await.unwrap();
        assert_eq!(result.app_error, None);
        assert_ne!(result.versions.core, "v1.0.0");
        let data: Snapshot = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(result.checked_at, data.checked_at);
        assert_ne!(data.app_tag, "v10.11.12");
        let reused = check(&dir, false).await.unwrap();
        assert_eq!(result.checked_at, reused.checked_at);
        assert_eq!(reused.versions.ip, data.versions.ip);
        assert_eq!(reused.versions.site, data.versions.site);
        println!(
            "Veyl {} · Xray {} · GeoIP {} · GeoSite {}",
            data.app_tag, data.versions.core, data.versions.ip, data.versions.site
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
