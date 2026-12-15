use tauri::State;

use crate::{
    clicker::ClickerStatusDto,
    error::{AppError, Result},
    state::AppState,
};

#[tauri::command]
pub(crate) fn clicker_status(state: State<'_, AppState>) -> Result<ClickerStatusDto> {
    state.clicker.status()
}

#[tauri::command]
pub(crate) fn clicker_toggle(state: State<'_, AppState>) -> Result<ClickerStatusDto> {
    state.clicker.toggle()
}

#[tauri::command]
pub(crate) fn clicker_configure(
    state: State<'_, AppState>,
    interval_ms: u64,
    pause_on_mouse_move: bool,
) -> Result<ClickerStatusDto> {
    state.clicker.configure(interval_ms, pause_on_mouse_move)
}

#[tauri::command]
pub(crate) fn clicker_set_target(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
    x: f64,
    y: f64,
) -> Result<ClickerStatusDto> {
    state.clicker.set_target(id, enabled, x, y)
}

#[tauri::command]
pub(crate) async fn clicker_apply_all(
    state: State<'_, AppState>,
    x: f64,
    y: f64,
    enable_all: bool,
) -> Result<ClickerStatusDto> {
    let clicker = state.clicker.clone();
    tauri::async_runtime::spawn_blocking(move || clicker.apply_all(x, y, enable_all))
        .await
        .map_err(|_| AppError::SessionScan)?
}
