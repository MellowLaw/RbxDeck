use std::sync::{
    Mutex as SyncMutex,
    atomic::{AtomicBool, Ordering},
};

use tauri::{AppHandle, Manager, WebviewWindowBuilder};
use tokio::sync::Mutex;

use crate::{
    error::{AppError, Result},
    state::AppState,
    win32::tray_icon::{TrayAction, TrayIcon},
};

#[derive(Default)]
pub(crate) struct TrayState {
    pub window_gate: Mutex<()>,
    parked: AtomicBool,
    icon: SyncMutex<Option<TrayIcon>>,
}

impl TrayState {
    pub fn parked(&self) -> bool {
        self.parked.load(Ordering::Acquire)
    }

    pub fn available(&self) -> bool {
        self.icon.lock().is_ok_and(|icon| icon.is_some())
    }

    pub fn install(&self, app: AppHandle) {
        if let Ok(mut icon) = self.icon.lock() {
            *icon = TrayIcon::start(move |action| match action {
                TrayAction::Open => restore(app.clone()),
                TrayAction::Quit => {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move { exit(app).await });
                }
            });
        }
    }

    fn stop(&self) {
        if let Ok(mut icon) = self.icon.lock() {
            icon.take();
        }
    }
}

pub(crate) async fn park(app: &AppHandle, state: &AppState) -> Result<()> {
    let _gate = state.tray.window_gate.lock().await;
    if !state.tray.available() {
        return Err(AppError::TrayUnavailable);
    }
    if app
        .webview_windows()
        .keys()
        .any(|label| label.starts_with("roblox-login-"))
    {
        return Err(AppError::TrayLoginOpen);
    }
    let window = app
        .get_webview_window("main")
        .ok_or(AppError::TrayUnavailable)?;
    state.tray.parked.store(true, Ordering::Release);
    if window.destroy().is_err() {
        state.tray.parked.store(false, Ordering::Release);
        return Err(AppError::TrayUnavailable);
    }
    Ok(())
}

fn restore(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let _gate = state.tray.window_gate.lock().await;
        if state.tray.parked() {
            // A click can arrive just before Windows finishes destroying the parked window.
            for _ in 0..20 {
                if app.get_webview_window("main").is_none() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        } else if let Some(config) = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == "main")
            && let Ok(builder) = WebviewWindowBuilder::from_config(&app, config)
            && builder.build().is_ok()
        {
            state.tray.parked.store(false, Ordering::Release);
        }
    });
}

pub(crate) async fn exit(app: AppHandle) {
    let state = app.state::<AppState>();
    let _gate = state.tray.window_gate.lock().await;
    let watchdog = state.watchdog.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || watchdog.shutdown()).await;
    let cleanup = state.login.cancel(&app).await;
    let optimizer = state.optimizer.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || optimizer.shutdown()).await;
    state.tray.stop();
    app.exit(if cleanup.is_ok() { 0 } else { 1 });
}
