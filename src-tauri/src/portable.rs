use crate::{Result, platform};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tauri::{App, WebviewWindowBuilder, Wry};
use uuid::Uuid;
use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::{HSTRING, w},
};

const WRITE_ERROR: &str = "Нет доступа на запись рядом с PonyX.exe. Распакуйте всю папку PonyX в доступный каталог, например в «Документы».";

pub fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("PonyX"),
            MB_OK | MB_ICONERROR,
        );
    }
}

// A shortcut's working directory can be unrelated to the executable location.
pub fn data_dir(exe: &Path) -> Result<PathBuf> {
    let dir = exe.parent().ok_or(WRITE_ERROR)?.join("data");
    fs::create_dir_all(&dir).map_err(|_| WRITE_ERROR)?;
    let probe = dir.join(format!(".write-check-{}", Uuid::new_v4()));
    fs::File::create_new(&probe).map_err(|_| WRITE_ERROR)?;
    fs::remove_file(probe).map_err(|_| WRITE_ERROR)?;
    Ok(dir)
}

// Auto-creation is disabled so that even the first navigation uses the portable path.
pub fn window<'a>(app: &'a App, dir: &Path) -> tauri::Result<WebviewWindowBuilder<'a, Wry, App>> {
    let cfg = &app.config().app.windows[0];
    Ok(WebviewWindowBuilder::from_config(app, cfg)?.data_directory(dir.join("webview")))
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub selected: String,
    pub tun: bool,
    pub automatic: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            selected: String::new(),
            tun: false,
            automatic: true,
        }
    }
}
impl Settings {
    pub fn load(dir: &Path) -> Result<Self> {
        match fs::read(dir.join("settings.json")) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map_err(|_| "Не удалось прочитать data/settings.json".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err("Нет доступа к data/settings.json".into()),
        }
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        platform::save(
            &dir.join("settings.json"),
            &serde_json::to_vec_pretty(self).unwrap(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Client, profiles};

    #[test]
    fn folder_move() -> Result<()> {
        let root = std::env::temp_dir().join(format!("ponyx-test-{}", Uuid::new_v4()));
        let start = root.join("Папка 1");
        let dest = root.join("New location");
        let dir = data_dir(&start.join("PonyX.exe"))?;
        assert_eq!(dir, start.join("data"));
        let profiles = profiles::parse(
            r#"{"remarks":"Example","outbounds":[{"protocol":"freedom"}]}"#,
            Some("https://example.org/private".into()),
            "test".into(),
        )?
        .0;
        let settings = Settings {
            selected: profiles[0].id.clone(),
            tun: true,
            automatic: false,
        };
        settings.save(&dir)?;
        let client = Client::new(dir.clone())?;
        client.write_legacy_fixture(&profiles)?;
        let migrated = client.library()?;
        assert_eq!(migrated.summary()["groups"][0]["source"], "example.org");
        assert_eq!(migrated.summary()["profiles"][0]["favorite"], false);
        client.save_library(&migrated)?;
        drop(client);
        fs::rename(&start, &dest).unwrap();
        let dir = data_dir(&dest.join("PonyX.exe"))?;
        let prefs = Settings::load(&dir)?;
        assert!(prefs.tun && !prefs.automatic);
        let moved = Client::new(dir)?;
        assert_eq!(moved.read()?[0].id, prefs.selected);
        assert_eq!(moved.read()?[0].source, profiles[0].source);
        fs::remove_dir_all(root).unwrap();
        Ok(())
    }

    #[test]
    fn no_fallback_if_data_is_unwritable() {
        let root = std::env::temp_dir().join(format!("ponyx-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("data"), b"occupied").unwrap();
        assert!(data_dir(&root.join("PonyX.exe")).is_err());
        assert_eq!(fs::read(root.join("data")).unwrap(), b"occupied");
        fs::remove_dir_all(root).unwrap();
    }
}
