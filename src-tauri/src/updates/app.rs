//! Portable Windows releases. The webview never supplies a URL, path or executable.
use super::{BAD, LIMIT, Release};
use crate::{Client, Result, platform};
use semver::Version;
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::Path,
    process::Command,
};
use tauri::State;
use uuid::Uuid;
use windows::{
    Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    },
    core::{HSTRING, w},
};

const REPO: &str = "sp1ley/Veyl";
const INVALID: &str = "В релизе нет подходящего Veyl.exe для Windows x64";
const WRITE: &str = "Не удалось заменить Veyl.exe. Проверьте права на папку приложения.";

fn candidate(release: &Release) -> Result<Option<(Version, String)>> {
    let tag = &release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).map_err(|_| BAD)?;
    if !version.pre.is_empty()
        || !version.build.is_empty()
        || version <= Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    {
        return Ok(None);
    }
    let name = format!("Veyl-{version}-windows-x64.zip");
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or(INVALID)?;
    let expected = format!("https://github.com/{REPO}/releases/download/{tag}/{name}");
    if asset.browser_download_url != expected
        || !asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(BAD.into());
    }
    Ok(Some((version, name)))
}

#[tauri::command]
pub async fn check_app(state: State<'_, Client>) -> Result<Option<String>> {
    let Some(release) = Release::latest(&state.http, REPO).await? else {
        return Ok(None);
    };
    Ok(candidate(&release)?.map(|(version, _)| version.to_string()))
}

#[tauri::command]
pub async fn update_app(
    app: tauri::AppHandle,
    state: State<'_, Client>,
    version: String,
) -> Result<()> {
    if tauri::is_dev() {
        return Err("Обновление доступно в портативной сборке".into());
    }
    let _guard = state.operation.lock().await;
    state.idle()?;
    let release = Release::get(&state.http, REPO).await?;
    let Some((next, name)) = candidate(&release)? else {
        return Err(INVALID.into());
    };
    if next.to_string() != version {
        return Err("Релиз изменился. Проверьте обновления ещё раз.".into());
    }
    let bytes = release.asset(&state.http, REPO, &name).await?;
    let dir = state.dir.clone();
    tokio::task::spawn_blocking(move || {
        let exe = std::env::current_exe().map_err(|_| WRITE)?;
        let folder = exe.parent().ok_or(WRITE)?;
        let staged = folder.join(format!(".veyl-{}.exe", Uuid::new_v4()));
        let mut file = fs::File::create_new(&staged).map_err(|_| WRITE)?;
        let result = (|| {
            let binary = unpack(&bytes)?;
            file.write_all(&binary)
                .and_then(|_| file.sync_all())
                .map_err(|_| WRITE)?;
            drop(file);
            verify_version(&staged, &next)?;
            // A later EXE can ship with different factory hashes. Pin our verified
            // core before switching so the existing data/xray remains usable.
            let core = dir.join("xray");
            if !core.join("engine.bin").exists()
                && let Some(installed) = super::current(&core)?
            {
                installed.verify(&core)?;
                let json = serde_json::to_vec(&installed).map_err(|_| BAD)?;
                platform::save(&core.join("engine.bin"), &platform::protect(&json, true)?)?;
            }
            activate(&exe, &staged, |target| {
                Command::new(target)
                    .current_dir(folder)
                    .arg(format!("--veyl-update-after={}", std::process::id()))
                    .spawn()
                    .map(|_| ())
            })
        })();
        if result.is_err() {
            let _ = fs::remove_file(staged);
        }
        result
    })
    .await
    .map_err(|_| WRITE)??;
    app.exit(0);
    Ok(())
}

fn unpack(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
    // Read only the exact root entry, never extract data/ or arbitrary paths.
    let entry = zip.by_name("Veyl.exe").map_err(|_| INVALID)?;
    if !entry.is_file() || entry.is_symlink() || entry.size() > LIMIT as u64 {
        return Err(INVALID.into());
    }
    let mut binary = Vec::new();
    entry
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut binary)
        .map_err(|_| INVALID)?;
    let header = binary.get(60..64).ok_or(INVALID)?;
    let pe = u32::from_le_bytes(header.try_into().unwrap()) as usize;
    if binary.len() > LIMIT
        || !binary.starts_with(b"MZ")
        || binary.get(pe..pe + 6) != Some(b"PE\0\0\x64\x86")
    {
        return Err(INVALID.into());
    }
    Ok(binary)
}

fn verify_version(path: &Path, expected: &Version) -> Result<()> {
    let path = HSTRING::from(path.as_os_str());
    // Query the version resource without loading code from the downloaded image.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 || size > 1024 * 1024 {
            return Err(INVALID.into());
        }
        let mut buffer = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, buffer.as_mut_ptr().cast()).map_err(|_| INVALID)?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(buffer.as_ptr().cast(), w!("\\"), &mut ptr, &mut len).as_bool()
            || ptr.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return Err(INVALID.into());
        }
        let info = ptr.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let ms = info.dwProductVersionMS;
        let ls = info.dwProductVersionLS;
        let actual = Version::new((ms >> 16).into(), (ms & 65535).into(), (ls >> 16).into());
        if &actual != expected {
            return Err("Версия Veyl.exe не совпала с тегом релиза".into());
        }
    }
    Ok(())
}

fn activate(
    exe: &Path,
    staged: &Path,
    start: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
    // Windows permits a running image to be renamed, but not overwritten.
    let backup = exe.with_extension("exe.previous");
    fs::rename(exe, &backup).map_err(|_| WRITE)?;
    if fs::rename(staged, exe).and_then(|_| start(exe)).is_err() {
        fs::rename(&backup, exe).map_err(|_| {
            "Не удалось восстановить Veyl.exe. Резервная копия рядом с ним имеет расширение .previous."
        })?;
        return Err("Не удалось запустить обновление. Прежняя версия восстановлена.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::Asset;

    #[test]
    fn release_identity() {
        let name = "Veyl-10.11.12-windows-x64.zip";
        let mut release = Release {
            tag_name: "v10.11.12".into(),
            assets: vec![Asset {
                name: name.into(),
                digest: Some(format!("sha256:{}", "a".repeat(64))),
                browser_download_url: format!(
                    "https://github.com/{REPO}/releases/download/v10.11.12/{name}"
                ),
            }],
        };
        assert_eq!(
            candidate(&release).unwrap().unwrap().0,
            Version::new(10, 11, 12)
        );
        release.assets[0].digest = None;
        assert!(candidate(&release).is_err());
        release.assets[0].digest = Some(format!("sha256:{}", "a".repeat(64)));
        release.assets[0].browser_download_url = "https://example.org/other.zip".into();
        assert!(candidate(&release).is_err());
        release.assets.clear();
        assert!(candidate(&release).is_err());
        for tag in [env!("CARGO_PKG_VERSION"), "v0.4.1", "v10.11.12-beta.1"] {
            release.tag_name = tag.into();
            assert!(candidate(&release).unwrap().is_none());
        }
        assert!(unpack(b"not a zip").is_err());
    }

    #[test]
    fn failed_restart_restores_original() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("Veyl.exe");
        let stage = dir.join("next.exe");
        fs::write(&exe, b"original").unwrap();
        fs::write(&stage, b"new").unwrap();
        assert!(
            activate(&exe, &stage, |_| Err(
                std::io::ErrorKind::PermissionDenied.into()
            ))
            .is_err()
        );
        assert_eq!(fs::read(&exe).unwrap(), b"original");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "VEYL_ZIP points to a locally built release"]
    fn portable_archive() {
        let bytes = fs::read(std::env::var_os("VEYL_ZIP").unwrap()).unwrap();
        let binary = unpack(&bytes).unwrap();
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("Veyl.exe");
        fs::write(&exe, &binary).unwrap();
        verify_version(&exe, &Version::parse(env!("CARGO_PKG_VERSION")).unwrap()).unwrap();
        assert!(verify_version(&exe, &Version::new(0, 0, 0)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_running_copy() {
        let this = std::env::current_exe().unwrap();
        if std::env::var_os("VEYL_TEST_CHILD").is_some()
            && this.file_name().unwrap() == "UpdateTest.exe"
        {
            let stage = this.with_extension("next.exe");
            fs::copy(&this, &stage).unwrap();
            activate(&this, &stage, |target| {
                let result = Command::new(target).arg("--list").output()?;
                assert!(result.status.success());
                Ok(())
            })
            .unwrap();
            return;
        }
        let dir = std::env::temp_dir().join(format!("Veyl тест {}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let exe = dir.join("UpdateTest.exe");
        fs::copy(&this, &exe).unwrap();
        let status = Command::new(&exe)
            .env("VEYL_TEST_CHILD", "1")
            .args(["--exact", "updates::app::tests::replace_running_copy"])
            .status()
            .unwrap();
        assert!(status.success() && exe.exists() && exe.with_extension("exe.previous").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
