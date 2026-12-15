use tauri::State;

use crate::{
    error::{AppError, Result},
    optimizer::{Settings, SettingsDto},
    state::AppState,
    win32::hotkeys::{HotkeyBindings, HotkeySnapshot},
};

#[tauri::command]
pub(crate) async fn settings_get(state: State<'_, AppState>) -> Result<SettingsDto> {
    let optimizer = state.optimizer.clone();
    tauri::async_runtime::spawn_blocking(move || optimizer.get())
        .await
        .map_err(|_| AppError::OptimizerSettings)?
}

#[tauri::command]
pub(crate) async fn settings_update(
    state: State<'_, AppState>,
    settings: Settings,
    enable: bool,
) -> Result<SettingsDto> {
    let optimizer = state.optimizer.clone();
    let sessions = state.sessions.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let updated = optimizer.update(settings, enable)?;
        sessions.load_layout(updated.preferences.layout.clone())?;
        Ok(updated)
    })
    .await
    .map_err(|_| AppError::OptimizerSettings)?
}

#[tauri::command]
pub(crate) async fn optimizer_restore_defaults(state: State<'_, AppState>) -> Result<SettingsDto> {
    let optimizer = state.optimizer.clone();
    tauri::async_runtime::spawn_blocking(move || optimizer.restore())
        .await
        .map_err(|_| AppError::OptimizerRestore)?
}

#[tauri::command]
pub(crate) fn hotkeys_get(state: State<'_, AppState>) -> HotkeySnapshot {
    state.hotkeys.snapshot()
}

#[tauri::command]
pub(crate) fn hotkeys_update(
    state: State<'_, AppState>,
    bindings: HotkeyBindings,
) -> Result<HotkeySnapshot> {
    state.hotkeys.update(bindings)
}

#[tauri::command]
pub(crate) async fn optimizer_toggle_afk_boost(state: State<'_, AppState>) -> Result<bool> {
    let optimizer = state.optimizer.clone();
    let sessions = state.sessions.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let enabled = optimizer.toggle_afk_boost()?;
        let action = if enabled {
            crate::sessions::SessionAction::Minimize
        } else {
            crate::sessions::SessionAction::Restore
        };
        let _ = sessions.action(action, None);
        Ok(enabled)
    })
    .await
    .map_err(|_| AppError::OptimizerSettings)?
}
