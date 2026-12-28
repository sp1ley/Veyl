use crate::portable::{Language, Settings};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    App, AppHandle, Manager, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

struct TrayLabels {
    open: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    english: AtomicBool,
}

fn labels(english: bool) -> (&'static str, &'static str) {
    if english {
        ("Open Veyl", "Quit")
    } else {
        ("Открыть Veyl", "Выход")
    }
}

pub fn set_language(app: &AppHandle, language: Language) {
    let Some(items) = app.try_state::<TrayLabels>() else {
        return;
    };
    let english = language.resolve(Language::system()) == Language::En;
    if items.english.swap(english, Ordering::Relaxed) != english {
        let (open, quit) = labels(english);
        let _ = items.open.set_text(open);
        let _ = items.quit.set_text(quit);
    }
}

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn setup(app: &App) -> tauri::Result<()> {
    let language = Settings::load(&app.state::<crate::Client>().dir)
        .unwrap_or_default()
        .language;
    let english = language.resolve(Language::system()) == Language::En;
    let (open_text, quit_text) = labels(english);
    let open = MenuItem::with_id(app, "open", open_text, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit_text, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::with_id("veyl")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Veyl")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show(app),
            "quit" => {
                let client = app.state::<crate::Client>();
                if let Ok(_guard) = client.operation.try_lock() {
                    app.exit(0);
                } else {
                    show(app);
                    crate::portable::show_error(
                        if app.state::<TrayLabels>().english.load(Ordering::Relaxed) {
                            "Wait for the current operation to finish before quitting."
                        } else {
                            "Дождитесь завершения операции перед выходом."
                        },
                    );
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(TrayLabels {
        open,
        quit,
        english: AtomicBool::new(english),
    });
    Ok(())
}

pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && window.label() == "main"
        && window.app_handle().tray_by_id("veyl").is_some()
        && window.hide().is_ok()
    {
        api.prevent_close();
    }
}
