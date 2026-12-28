use crate::{Client, Result, portable, record};
use serde_json::Value;
use std::sync::Mutex;
use tauri::{
    App, AppHandle, Emitter, Manager, WebviewWindowBuilder, WindowEvent,
    image::Image,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

#[derive(Default)]
struct TrayState {
    view: Mutex<Value>,
    opening: std::sync::atomic::AtomicBool,
}

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn badge(icon: &Image<'_>, phase: &str) -> Image<'static> {
    let color = match phase {
        "live" => [54, 236, 145, 255],
        "busy" => [255, 188, 95, 255],
        "error" => [255, 110, 125, 255],
        _ => [161, 163, 174, 255],
    };
    let (w, h) = (icon.width(), icon.height());
    let mut rgba = icon.rgba().to_vec();
    for (i, p) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 / w as f32 - 0.77;
        let y = (i as u32 / w) as f32 / h as f32 - 0.77;
        let r = x * x + y * y;
        if r < 0.23 * 0.23 {
            p.copy_from_slice(if r < 0.18 * 0.18 {
                &color
            } else {
                &[24, 24, 26, 255]
            });
        }
    }
    Image::new_owned(rgba, w, h)
}

#[tauri::command]
pub fn sync_tray(app: AppHandle, view: Value) -> Result<()> {
    let Some(icon) = app.tray_by_id("veyl") else {
        return Ok(());
    };
    let state = app.state::<TrayState>();
    let phase = view["phase"].as_str().unwrap_or_default();
    let changed = {
        let mut stored = state.view.lock().unwrap_or_else(|e| e.into_inner());
        let changed = stored["phase"] != phase;
        *stored = view.clone();
        changed
    };
    if let Some(menu) = app.get_webview_window("tray") {
        let _ = menu.emit("tray-view", &view);
    }
    if changed && let Some(base) = app.default_window_icon() {
        icon.set_icon(Some(badge(base, phase)))
            .map_err(|e| e.to_string())?;
    }
    let tip = format!(
        "Veyl · {} · {}\n{}",
        view["status"].as_str().unwrap_or_default(),
        view["mode"].as_str().unwrap_or_default(),
        view["name"].as_str().unwrap_or_default()
    );
    // NOTIFYICONDATAW::szTip holds 128 UTF-16 code units including NUL.
    let safe = String::from_utf16_lossy(&tip.encode_utf16().take(126).collect::<Vec<_>>());
    icon.set_tooltip(Some(safe)).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn tray_view(app: AppHandle) -> Value {
    app.state::<TrayState>()
        .view
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
pub fn tray_action(app: AppHandle, action: String, id: Option<String>) -> Result<()> {
    if let Some(menu) = app.get_webview_window("tray") {
        let _ = menu.hide();
    }
    match action.as_str() {
        "open" => show(&app),
        "quit" => {
            let client = app.state::<Client>();
            if let Ok(_guard) = client.operation.try_lock() {
                client.lock().exiting = true;
                app.exit(0);
            } else {
                show(&app);
                portable::show_error("Подождите завершения текущей операции");
            }
        }
        "connect" | "disconnect" | "reconnect" | "choose" => app
            .emit_to("main", "tray-action", (action, id))
            .map_err(|e| e.to_string())?,
        _ => {}
    }
    Ok(())
}

pub fn menu_window(app: &AppHandle) -> WebviewWindowBuilder<'_, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, "tray", tauri::WebviewUrl::default())
        .data_directory(app.state::<Client>().dir.join("webview"))
        .title("Veyl")
        .inner_size(340., 304.)
        .visible(false)
        .focused(false)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .background_color(tauri::window::Color(28, 28, 28, 255))
}

fn popup(app: &AppHandle, x: f64, y: f64) -> tauri::Result<()> {
    let menu = match app.get_webview_window("tray") {
        Some(menu) => menu,
        None => menu_window(app).build()?,
    };
    if let Some(monitor) = app.monitor_from_point(x, y)? {
        let work = monitor.work_area();
        let size = tauri::LogicalSize::new(340., 304.).to_physical::<i32>(monitor.scale_factor());
        let place = |cursor: f64, start: i32, span: u32, width: i32| {
            let end = start + span as i32 - width - 6;
            (cursor as i32 - width - 5).clamp(start + 6, end.max(start + 6))
        };
        menu.set_position(tauri::PhysicalPosition::new(
            place(x, work.position.x, work.size.width, size.width),
            place(y, work.position.y, work.size.height, size.height),
        ))?;
    }
    menu.emit("tray-reset", ())?;
    menu.show()?;
    menu.set_focus()
}

pub fn setup(app: &App) -> tauri::Result<()> {
    app.manage(TrayState::default());
    TrayIconBuilder::with_id("veyl")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Veyl")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
            else {
                return;
            };
            let app = tray.app_handle().clone();
            match button {
                MouseButton::Left => show(&app),
                MouseButton::Right => {
                    use std::sync::atomic::Ordering;
                    if app
                        .state::<TrayState>()
                        .opening
                        .swap(true, Ordering::AcqRel)
                    {
                        return;
                    }
                    // Construct WebView2 off the event thread and only on first use.
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Err(e) = popup(&app, position.x, position.y) {
                            record("error", "Windows", e.to_string());
                            show(&app);
                            if let Some(tray) = app.tray_by_id("veyl") {
                                let _ = tray.set_visible(false);
                            }
                            app.remove_tray_by_id("veyl");
                            if let Some(menu) = app.get_webview_window("tray") {
                                let _ = menu.destroy();
                            }
                        }
                        app.state::<TrayState>()
                            .opening
                            .store(false, Ordering::Release);
                    });
                }
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}

pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() == "tray" {
        if matches!(event, WindowEvent::Focused(false)) {
            let _ = window.hide();
        }
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event
        && window.label() == "main"
        && window.app_handle().tray_by_id("veyl").is_some()
        && window.hide().is_ok()
    {
        api.prevent_close();
    }
}
