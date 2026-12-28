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

const WRITE_ERROR: &str = "Нет доступа на запись рядом с Veyl.exe. Распакуйте всю папку Veyl в доступный каталог, например в «Документы».";

pub fn show_error(message: &str) {
    // Startup failures occur before the webview can display a translated error.
    let language = std::env::current_exe()
        .ok()
        .and_then(|exe| Settings::load(&exe.parent()?.join("data")).ok())
        .unwrap_or_default()
        .language;
    let catalog: serde_json::Value = if language.resolve(Language::system()) == Language::En {
        serde_json::from_str(include_str!("../../src/en.json")).unwrap_or_default()
    } else {
        serde_json::Value::Null
    };
    let (title, detail) = message.split_once('\n').unwrap_or((message, ""));
    let translated = catalog[title].as_str().unwrap_or(title);
    let message = if detail.is_empty() {
        translated.to_string()
    } else {
        format!("{translated}\n{detail}")
    };
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message.as_str()),
            w!("Veyl"),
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

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Ru,
    En,
}

impl Language {
    pub fn system() -> Self {
        // LANGID contains the primary language in its low 10 bits.
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        if id & 0x03ff == 0x19 {
            Self::Ru
        } else {
            Self::En
        }
    }

    pub fn resolve(self, system: Self) -> Self {
        if self == Self::System { system } else { self }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    #[default]
    Warning,
    Error,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub language: Language,
    pub selected: String,
    pub tun: bool,
    pub automatic: bool,
    pub kill_switch: bool,
    pub log_level: LogLevel,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::System,
            selected: String::new(),
            tun: false,
            automatic: true,
            kill_switch: false,
            log_level: LogLevel::Warning,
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
    fn language_follows_windows_until_overridden() {
        let old: Settings =
            serde_json::from_str(r#"{"selected":"a","tun":true,"automatic":false}"#).unwrap();
        assert!(!old.kill_switch);
        assert_eq!(old.log_level, LogLevel::Warning);
        assert_eq!(old.language, Language::System);
        for system in [Language::En, Language::Ru] {
            assert_eq!(old.language.resolve(system), system);
            assert_eq!(Language::En.resolve(system), Language::En);
            assert_eq!(Language::Ru.resolve(system), Language::Ru);
        }
    }

    #[test]
    fn folder_move() -> Result<()> {
        let root = std::env::temp_dir().join(format!("veyl-test-{}", Uuid::new_v4()));
        let start = root.join("Папка 1");
        let dest = root.join("New location");
        let dir = data_dir(&start.join("Veyl.exe"))?;
        assert_eq!(dir, start.join("data"));
        let profiles = profiles::parse(
            r#"{"remarks":"Example","outbounds":[{"protocol":"freedom"}]}"#,
            Some("https://example.org/private".into()),
            "test".into(),
        )?
        .0;
        let settings = Settings {
            language: Language::En,
            selected: profiles[0].id.clone(),
            tun: true,
            automatic: false,
            ..Default::default()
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
        let dir = data_dir(&dest.join("Veyl.exe"))?;
        let prefs = Settings::load(&dir)?;
        assert!(prefs.tun && !prefs.automatic);
        assert_eq!(prefs.language, Language::En);
        let moved = Client::new(dir)?;
        assert_eq!(moved.read()?[0].id, prefs.selected);
        assert_eq!(moved.read()?[0].source, profiles[0].source);
        fs::remove_dir_all(root).unwrap();
        Ok(())
    }

    #[test]
    fn no_fallback_if_data_is_unwritable() {
        let root = std::env::temp_dir().join(format!("veyl-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("data"), b"occupied").unwrap();
        assert!(data_dir(&root.join("Veyl.exe")).is_err());
        assert_eq!(fs::read(root.join("data")).unwrap(), b"occupied");
        fs::remove_dir_all(root).unwrap();
    }
}
