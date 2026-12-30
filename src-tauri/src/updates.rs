use crate::{Result, library::Metadata, platform};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;
pub mod app;
mod discovery;
pub use discovery::{CheckResult, check};

const CORE: &str = "XTLS/Xray-core";
const IP: &str = "v2fly/geoip";
const SITE: &str = "v2fly/domain-list-community";
const FILES: [&str; 6] = [
    "xray.exe",
    "wintun.dll",
    "geoip.dat",
    "geosite.dat",
    "LICENSE",
    "LICENSE-Wintun",
];
const NET: &str = "Не удалось загрузить данные. Проверьте адрес, доступ к сети и лимиты сервера.";
const BAD: &str = "Некорректный ответ сервера обновлений";
const DISK: &str = "Не удалось записать файлы Xray";
const LIMIT: usize = 80 * 1024 * 1024;

fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .user_agent(concat!("Veyl/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
}
pub fn client() -> Result<Client> {
    client_builder()
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|_| NET.into())
}
async fn load(http: &Client, url: Url, max: usize) -> Result<Vec<u8>> {
    Ok(download(http, url, max).await?.0)
}
async fn download(
    http: &Client,
    url: Url,
    max: usize,
) -> Result<(Vec<u8>, reqwest::header::HeaderMap)> {
    let response = http.get(url).send().await.map_err(|_| NET)?;
    read_response(response, max).await
}
async fn read_response(
    response: reqwest::Response,
    max: usize,
) -> Result<(Vec<u8>, reqwest::header::HeaderMap)> {
    let mut res = response
        .error_for_status()
        .map_err(|e| format!("HTTP {}. {NET}", e.status().unwrap().as_u16()))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| NET)? {
        if bytes.len() + chunk.len() > max {
            return Err("Слишком большой ответ сервера".into());
        }
        bytes.extend_from_slice(&chunk)
    }
    Ok((bytes, res.headers().clone()))
}
pub async fn subscription(http: &Client, source: &str) -> Result<(String, Metadata)> {
    let url = Url::parse(source).map_err(|_| "Проверьте ссылку подписки")?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err("Нужна HTTPS-ссылка подписки".into());
    }
    let (body, headers) = tokio::time::timeout(
        Duration::from_secs(30),
        download(http, url, 4 * 1024 * 1024),
    )
    .await
    .map_err(|_| NET)??;
    let text = String::from_utf8(body).map_err(|_| "Подписка должна быть в UTF-8")?;
    let meta = Metadata::parse(&text, &headers);
    Ok((text, meta))
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    browser_download_url: String,
}
impl Release {
    // Installation always uses fresh asset metadata, never a cached URL or digest.
    async fn get(http: &Client, repo: &str) -> Result<Self> {
        let url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let response = http.get(url).send().await.map_err(|_| NET)?;
        check_github_limit(&response)?;
        let body = read_response(response, 2 * 1024 * 1024).await?.0;
        serde_json::from_slice(&body).map_err(|_| BAD.into())
    }
    async fn asset(&self, http: &Client, repo: &str, name: &str) -> Result<Vec<u8>> {
        let asset = self.assets.iter().find(|a| a.name == name).ok_or(BAD)?;
        if !asset
            .browser_download_url
            .starts_with(&format!("https://github.com/{repo}/releases/download/"))
        {
            return Err(BAD.into());
        }
        let url = Url::parse(&asset.browser_download_url).map_err(|_| BAD)?;
        let bytes = load(http, url, LIMIT).await?;
        if asset.digest.as_deref() != Some(&format!("sha256:{}", hash(&bytes))) {
            return Err("Не удалось подтвердить SHA-256. Обновление отменено.".into());
        }
        Ok(bytes)
    }
}
fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Versions {
    pub core: String,
    pub ip: String,
    pub site: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Installation {
    // Downloaded updates live in their own UUID folders. The factory copy
    // lives directly inside data/xray, with trusted hashes built into Veyl.
    folder: Option<Uuid>,
    pub versions: Versions,
    hashes: Vec<String>,
}
impl Installation {
    pub fn path(&self, dir: &Path) -> PathBuf {
        self.folder
            .map_or_else(|| dir.to_owned(), |id| dir.join(id.to_string()))
    }
    pub fn verify(&self, dir: &Path) -> Result<PathBuf> {
        let base = self.path(dir);
        for (i, name) in FILES.iter().take(4).enumerate() {
            let bytes =
                fs::read(base.join(name)).map_err(|_| "Нет файлов Xray. Переустановите ядро.")?;
            if self.hashes.get(i) != Some(&hash(&bytes)) {
                return Err("Файлы Xray изменены. Переустановите ядро.".into());
            }
        }
        Ok(base)
    }
}
pub fn current(dir: &Path) -> Result<Option<Installation>> {
    let file = dir.join("engine.bin");
    if !file.exists() {
        if !FILES[..4].iter().all(|name| dir.join(name).is_file()) {
            return Ok(None);
        }
        #[derive(Deserialize)]
        struct Bundle {
            core: String,
            files: std::collections::HashMap<String, String>,
        }
        let bundle: Bundle =
            serde_json::from_str(include_str!("../bundled-xray.json")).map_err(|_| BAD)?;
        let hashes = FILES[..4]
            .iter()
            .map(|name| bundle.files.get(*name).cloned().ok_or(BAD))
            .collect::<std::result::Result<_, _>>()?;
        return Ok(Some(Installation {
            folder: None,
            hashes,
            versions: Versions {
                core: bundle.core,
                ..Versions::default()
            },
        }));
    }
    serde_json::from_slice(&platform::protect(
        &fs::read(file).map_err(|_| DISK)?,
        false,
    )?)
    .map_err(|_| "Ошибка чтения версии ядра".into())
}
fn check_github_limit(response: &reqwest::Response) -> Result<()> {
    let status = response.status();
    let headers = response.headers();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || (status == reqwest::StatusCode::FORBIDDEN
            && (headers
                .get("x-ratelimit-remaining")
                .is_some_and(|v| v == "0")
                || headers.contains_key(reqwest::header::RETRY_AFTER)))
    {
        return Err("GitHub временно ограничил запросы. Повторите позже.".into());
    }
    Ok(())
}

fn extract(archive: Vec<u8>, stage: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|_| BAD)?;
    for name in FILES {
        let mut file = zip.by_name(name).map_err(|_| BAD)?.take(LIMIT as u64 + 1);
        let mut data = Vec::new();
        file.read_to_end(&mut data).map_err(|_| BAD)?;
        if data.is_empty() || data.len() > LIMIT {
            return Err(BAD.into());
        }
        fs::write(stage.join(name), data).map_err(|_| DISK)?;
    }
    Ok(())
}
pub async fn install(http: &Client, dir: &Path, geo: bool) -> Result<()> {
    let old = current(dir)?;
    let folder = Uuid::new_v4();
    let stage = dir.join(folder.to_string());
    fs::create_dir(&stage).map_err(|_| DISK)?;
    let result=async {
        let versions=if geo{
            let prev=old.as_ref().ok_or("Сначала установите Xray-core")?;
            let base=prev.verify(dir)?;
            let (ip,site)=tokio::try_join!(Release::get(http,IP),Release::get(http,SITE))?;
            let (ip_bytes,site_bytes)=tokio::try_join!(ip.asset(http,IP,"geoip.dat"),site.asset(http,SITE,"dlc.dat"))?;
            for name in ["xray.exe","wintun.dll","LICENSE","LICENSE-Wintun"]{
                fs::copy(base.join(name),stage.join(name)).map_err(|_|DISK)?;
            }
            fs::write(stage.join("geoip.dat"),ip_bytes).map_err(|_|DISK)?;
            fs::write(stage.join("geosite.dat"),site_bytes).map_err(|_|DISK)?;
            Versions{core:prev.versions.core.clone(),ip:ip.tag_name,site:site.tag_name}
        }else{
            let core=Release::get(http,CORE).await?;
            let bytes=core.asset(http,CORE,"Xray-windows-64.zip").await?;
            let dest=stage.clone();
            tokio::task::spawn_blocking(move||extract(bytes,&dest)).await.map_err(|_|BAD)??;
            let mut versions=Versions{core:core.tag_name,..Versions::default()};
            if let Some(prev)=&old && !prev.versions.ip.is_empty() && let Ok(base)=prev.verify(dir){
                for name in ["geoip.dat","geosite.dat"]{fs::copy(base.join(name),stage.join(name)).map_err(|_|DISK)?;}
                versions.ip.clone_from(&prev.versions.ip);
                versions.site.clone_from(&prev.versions.site);
            }
            versions
        };
        let hashes=FILES.iter().take(4).map(|name|fs::read(stage.join(name)).map(|d|hash(&d))).collect::<std::io::Result<_>>().map_err(|_|DISK)?;
        let next=Installation{folder:Some(folder),versions,hashes};
        crate::engine::test(&stage,&serde_json::json!({"outbounds":[{"protocol":"freedom"}],"routing":{"rules":[{"type":"field","ip":["geoip:private"],"outboundTag":"direct"},{"type":"field","domain":["geosite:google"],"outboundTag":"direct"}]}}))?;
        platform::save(&dir.join("engine.bin"),&platform::protect(&serde_json::to_vec(&next).unwrap(),true)?)
    }.await;
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    } else if let Some(prev) = old.and_then(|previous| previous.folder) {
        let _ = fs::remove_dir_all(dir.join(prev.to_string()));
    }
    result
}

#[cfg(test)]
#[test]
#[ignore = "VEYL_BUNDLE_DIR must point to a clean extracted release"]
fn offline_bundle() -> Result<()> {
    let data = PathBuf::from(std::env::var_os("VEYL_BUNDLE_DIR").unwrap()).join("data");
    let dir = data.join("xray");
    assert!(data.join("webview").is_dir());
    assert!(crate::portable::Settings::load(&data)?.selected.is_empty());
    assert!(crate::Client::new(data)?.read()?.is_empty());
    let shipped = current(&dir)?.expect("bundled Xray");
    assert_eq!(shipped.verify(&dir)?, dir);
    crate::engine::test(
        &dir,
        &serde_json::json!({
            "outbounds":[{"protocol":"freedom","tag":"direct"}],
            "routing":{"rules":[
                {"type":"field","ip":["geoip:private"],"outboundTag":"direct"},
                {"type":"field","domain":["geosite:google"],"outboundTag":"direct"}
            ]}
        }),
    )?;
    println!("Bundled Xray {} and Geo data OK", shipped.versions.core);
    Ok(())
}

#[cfg(test)]
#[tokio::test]
#[ignore = "downloads official release assets into a fresh temp directory"]
async fn live_updates() -> Result<()> {
    let root = std::env::temp_dir().join(format!("veyl-test-{}", Uuid::new_v4()));
    let original = root.join("Veyl");
    let moved = root.join("Папка с пробелами");
    let dir = crate::portable::data_dir(&original.join("Veyl.exe"))?.join("xray");
    fs::create_dir(&dir).unwrap();
    let http = client()?;
    let outcome = async {
        let latest = check(&original, true).await?.versions;
        install(&http, &dir, false).await?;
        fs::rename(&original, &moved).unwrap();
        let dir = crate::portable::data_dir(&moved.join("Veyl.exe"))?.join("xray");
        current(&dir)?.unwrap().verify(&dir)?;
        install(&http, &dir, true).await?;
        let saved = current(&dir)?.unwrap();
        saved.verify(&dir)?;
        assert_eq!(saved.versions.core, latest.core);
        assert_eq!(saved.versions.ip, latest.ip);
        assert_eq!(saved.versions.site, latest.site);
        Ok(())
    }
    .await;
    fs::remove_dir_all(&root).unwrap();
    outcome
}
