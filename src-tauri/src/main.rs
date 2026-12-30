#![windows_subsystem = "windows"]
mod bypass;
mod engine;
mod journal;
mod kill_switch;
use journal::{clear_events, read_events, record};
mod library;
use library::{Library, configuration, latency, manage};
mod platform;
mod portable;
mod profiles;
#[cfg(test)]
mod startup_test;
mod tray;
mod updates;

use profiles::Profile;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tauri::{Emitter, Manager, State};

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
enum Protection {
    #[default]
    Off,
    Proxy(u16),
    Tun(kill_switch::Guard),
}

impl Protection {
    fn enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Default)]
struct Connection {
    session: Option<engine::Session>,
    protection: Protection,
    incident: u64,
    exiting: bool,
}

struct Client {
    dir: PathBuf,
    restarted_for_tun: bool,
    http: reqwest::Client,
    connection: Mutex<Connection>,
    operation: tokio::sync::Mutex<()>,
}
impl Client {
    fn new(dir: PathBuf) -> Result<Self> {
        Ok(Self {
            dir,
            restarted_for_tun: false,
            http: updates::client()?,
            connection: Mutex::default(),
            operation: tokio::sync::Mutex::new(()),
        })
    }
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn idle(&self) -> Result<()> {
        let live = self.lock();
        if live.session.is_some() || live.protection.enabled() || live.exiting {
            Err("Сначала отключите соединение".into())
        } else {
            Ok(())
        }
    }
    fn stop(&self) -> Result<()> {
        let mut live = self.lock();
        live.session.take();
        platform::restore(&self.dir)?;
        live.protection = Protection::Off;
        Ok(())
    }
    fn check_connection(&self) -> bool {
        let Ok(_guard) = self.operation.try_lock() else {
            return false;
        };
        let mut live = self.lock();
        if !live.session.as_mut().is_some_and(|s| !s.running()) {
            return false;
        }
        live.incident += 1;
        record(
            "error",
            "Xray",
            "Потеряно соединение с Xray или адаптером TUN",
        );
        live.session.take();
        match live.protection {
            Protection::Proxy(_) => {
                record("warn", "Windows", "Системный прокси оставлен включённым")
            }
            Protection::Tun(_) => record("warn", "Windows", "Kill Switch блокирует трафик"),
            Protection::Off => {
                if let Err(e) = platform::restore(&self.dir) {
                    record("error", "Windows", e);
                }
            }
        }
        true
    }
    fn read(&self) -> Result<Vec<Profile>> {
        Ok(self.library()?.profiles)
    }
    fn library(&self) -> Result<Library> {
        let path = self.dir.join("profiles.bin");
        if !path.try_exists().map_err(|_| "Нет доступа к профилям")? {
            return Ok(Library::default());
        }
        let data = fs::read(path).map_err(|_| "Ошибка чтения профилей")?;
        // The distributable ships a zero-length placeholder, never a DPAPI blob.
        if data.is_empty() {
            return Ok(Library::default());
        }
        let plain = platform::protect(&data, false)?;
        if plain.first() == Some(&b'[') {
            return serde_json::from_slice(&plain)
                .map(Library::legacy)
                .map_err(|_| "Ошибка чтения прежнего списка профилей".into());
        }
        serde_json::from_slice(&plain).map_err(|_| "Ошибка формата данных профилей".into())
    }
    #[cfg(test)]
    fn write_legacy_fixture(&self, profiles: &[Profile]) -> Result<()> {
        let rows: Vec<_> = profiles
            .iter()
            .map(|p| {
                json!({
                    "id":p.id,"group":p.group,"name":p.name,"kind":p.kind,
                    "source":p.source,"config":p.config
                })
            })
            .collect();
        let plain = serde_json::to_vec(&rows).unwrap();
        platform::save(
            &self.dir.join("profiles.bin"),
            &platform::protect(&plain, true)?,
        )
    }
    fn save_library(&self, library: &Library) -> Result<()> {
        let plain = serde_json::to_vec(library).map_err(|_| "Ошибка записи профилей")?;
        if plain.len() > 24 * 1024 * 1024 {
            return Err("Хранилище профилей превышает 24 МБ".into());
        }
        platform::save(
            &self.dir.join("profiles.bin"),
            &platform::protect(&plain, true)?,
        )
    }
}
#[tauri::command]
fn snapshot(state: State<Client>) -> Result<Value> {
    let mut value = state.library()?.summary();
    value["admin"] = json!(platform::admin());
    value["installed"] = json!(updates::current(&state.dir.join("xray"))?.map(|x| x.versions));
    Ok(value)
}
#[tauri::command]
fn preferences(state: State<Client>) -> Result<Value> {
    let mut prefs = portable::Settings::load(&state.dir)?;
    if state.restarted_for_tun {
        prefs.tun = true
    }
    let mut result = json!(prefs);
    result["systemLanguage"] = json!(portable::Language::system());
    Ok(result)
}
#[tauri::command]
fn restart_for_tun(app: tauri::AppHandle, state: State<Client>) -> Result<()> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| "Подождите завершения текущей операции")?;
    platform::request_tun_restart().inspect_err(|_| {
        record(
            "warn",
            "Windows",
            "Перезапуск с правами администратора отменён",
        )
    })?;
    state.lock().exiting = true;
    // RunEvent::Exit performs the normal Xray shutdown and proxy restoration.
    app.exit(0);
    Ok(())
}
#[tauri::command]
fn save_preferences(state: State<Client>, settings: portable::Settings) -> Result<()> {
    settings.save(&state.dir)?;
    Ok(())
}
#[tauri::command]
fn status(state: State<Client>) -> Value {
    let live = state.lock();
    let session = live.session.as_ref().map(|s| json!({"id":s.id,"tun":s.tun,"seconds":s.since.elapsed().as_secs(),"port":s.port,"dns":s.dns_status()}));
    json!({"session":session, "blocked":session.is_none() && live.protection.enabled(),"heldProxy":matches!(live.protection, Protection::Proxy(_)),"incident":live.incident})
}

#[tauri::command]
async fn connect(
    state: State<'_, Client>,
    id: String,
    tun: bool,
    replace: Option<String>,
    settings: portable::Settings,
) -> Result<()> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| "Подождите завершения текущей операции")?;
    let previous = {
        let live = state.lock();
        let old = live.session.as_ref().map(|s| (s.id.clone(), s.tun));
        if live.exiting || old.as_ref().map(|v| &v.0) != replace.as_ref() {
            return Err("Состояние подключения изменилось".into());
        }
        if live.protection.enabled() && !settings.kill_switch {
            return Err("Сначала отключите соединение".into());
        }
        old
    };
    let result = connect_profile(&state, &id, tun, &settings).await;
    if let Err(e) = &result {
        record("error", "Veyl", e.clone());
        if let Some((old, mode)) = previous
            && state.lock().session.is_none()
            && (old != id || mode != tun)
        {
            if let Err(error) = connect_profile(&state, &old, mode, &settings).await {
                record("error", "Veyl", error);
                return Err(
                    "Не удалось переключиться или восстановить прежнее подключение.".into(),
                );
            }
            return Err("Переключение не удалось. Прежнее подключение восстановлено.".into());
        }
    }
    result
}

async fn connect_profile(
    state: &Client,
    id: &str,
    tun: bool,
    settings: &portable::Settings,
) -> Result<()> {
    let mode = if tun {
        "TUN"
    } else {
        "Системный прокси"
    };
    record("info", "Veyl", format!("Подключение · {mode}"));
    let profile = state
        .read()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("Выберите профиль")?;
    let engine_dir = state.dir.join("xray");
    let base = updates::current(&engine_dir)?
        .ok_or("Установите Xray-core в разделе обновлений")?
        .verify(&engine_dir)?;
    let rules = bypass::load(&state.dir, &base)?;
    let policy = (tun && settings.kill_switch)
        .then(|| kill_switch::Guard::arm(&base))
        .transpose()?;
    let reuse = {
        let mut live = state.lock();
        if live.exiting {
            return Err("Состояние подключения изменилось".into());
        }
        // Commit the new deny policy before removing the old adapter permit.
        if let Some(guard) = policy {
            live.protection = Protection::Tun(guard);
        }
        live.session.take();
        // Keep the original encrypted backup and Windows proxy intact while
        // restarting Xray on the same local port, including failed attempts.
        match live.protection {
            Protection::Proxy(port) if !tun => Some(port),
            _ => {
                platform::restore(&state.dir)?;
                None
            }
        }
    };
    let protect_proxy = !tun && settings.kill_switch;
    let settings = settings.clone();
    let mut session = tokio::task::spawn_blocking(move || {
        engine::Session::launch(&base, &profile, tun, &rules, &settings, reuse)
    })
    .await
    .map_err(|_| "Не удалось запустить процесс Xray")??;
    let mut live = state.lock();
    if live.exiting || !session.running() {
        return Err("Процесс Xray завершился".into());
    }
    if let (Protection::Tun(guard), Some(id)) = (&mut live.protection, session.adapter) {
        guard.allow_tun(id)?;
    }
    if !tun {
        if reuse.is_some() {
            platform::check_proxy(session.port)?;
        } else if let Err(e) = platform::enable(&state.dir, session.port) {
            platform::restore(&state.dir)?;
            return Err(e);
        }
        // Keep any previous TUN policy until the proxy is actually listening.
        live.protection = if protect_proxy {
            Protection::Proxy(session.port)
        } else {
            Protection::Off
        };
    }
    live.session = Some(session);
    record("ok", "Xray", format!("Ядро запущено · {mode}"));
    Ok(())
}

#[tauri::command]
async fn disconnect(state: State<'_, Client>) -> Result<()> {
    let _guard = state.operation.lock().await;
    let result = state.stop();
    match &result {
        Ok(()) => record("info", "Veyl", "Соединение отключено"),
        Err(e) => record("error", "Windows", e.clone()),
    }
    result
}

#[tauri::command]
async fn check(state: State<'_, Client>) -> Result<updates::Versions> {
    updates::check(&state.http)
        .await
        .inspect_err(|e| record("warn", "Обновления", e.clone()))
}
#[tauri::command]
async fn install(state: State<'_, Client>, geo: bool) -> Result<()> {
    let _guard = state.operation.lock().await;
    state.idle()?;
    let dir = state.dir.join("xray");
    fs::create_dir_all(&dir).map_err(|_| "Не удалось создать data/xray рядом с Veyl.exe")?;
    updates::install(&state.http, &dir, geo)
        .await
        .inspect(|_| {
            record(
                "ok",
                "Обновления",
                if geo {
                    "Базы Geo обновлены"
                } else {
                    "Xray установлен"
                },
            )
        })
        .inspect_err(|e| record("error", "Обновления", e.clone()))
}

fn main() {
    let restarted_for_tun = match platform::wait_for_restart() {
        Ok(value) => value,
        Err(e) => return portable::show_error(&e),
    };
    let dir = match std::env::current_exe()
        .map_err(|_| "Не удалось определить путь к Veyl.exe".to_owned())
        .and_then(|exe| portable::data_dir(&exe))
    {
        Ok(dir) => dir,
        Err(message) => return portable::show_error(&message),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            tray::show(app);
        }))
        .on_window_event(tray::window_event)
        .setup(move |app| {
            if let Err(message)=platform::restore(&dir){
                portable::show_error(&message);
            }
            let mut client=Client::new(dir.clone())?;
            client.restarted_for_tun=restarted_for_tun;
            app.manage(client);
            if let Err(e) = tray::setup(app) {
                record("warn", "Windows", format!("Трей недоступен. Закрытие завершит Veyl. {e}"));
            }
            record("info","Veyl",concat!("Запуск Veyl ",env!("CARGO_PKG_VERSION")));
            match updates::current(&dir.join("xray")) {
                Ok(Some(core))=>record("info","Xray",format!("Установлена версия {}",core.versions.core)),
                _=>record("warn","Xray","Проверьте установку ядра в разделе обновлений"),
            }
            if let Err(error)=portable::window(app,&dir).and_then(|window|window.build()){
                portable::show_error(&format!("Не удалось открыть интерфейс. Проверьте WebView2 и доступ к папке data/webview.\n{error}"));
                app.handle().exit(1);
                return Ok(());
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let client = handle.state::<Client>();
                    if client.check_connection() {
                        let _ = handle.emit_to("main", "connection-lost", ());
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tray::sync_tray,tray::tray_action,tray::tray_view,
            bypass::bypass_list,
            bypass::save_bypass,
            updates::app::check_app,
            updates::app::update_app,
            restart_for_tun,
            read_events,clear_events,snapshot,
            preferences,
            save_preferences,
            status,
            manage,
            configuration,
            latency,
            connect,
            disconnect,
            check,
            install
        ])
        .build(tauri::generate_context!())
        .expect("Veyl startup failed")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                let state = app.state::<Client>();
                state.lock().exiting = true;
                if let Err(e) = state.stop() { portable::show_error(&e); }
            }
        })
}
