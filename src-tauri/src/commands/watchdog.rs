use tauri::State;
use uuid::Uuid;

use crate::{
    error::{AppError, Result},
    state::AppState,
    win32::{process::PlayerId, windows::players},
};

fn selected_player(session_id: &str) -> Result<PlayerId> {
    players(false)?
        .into_iter()
        .find(|window| window.id() == session_id)
        .map(|window| window.process_id())
        .ok_or(AppError::WatchProcess)
}

#[tauri::command]
pub(crate) async fn watchdog_watch(
    state: State<'_, AppState>,
    session_id: String,
    game_id: Uuid,
    auto_open: bool,
) -> Result<()> {
    let target = state.games.lock().await.watch_target(game_id)?;
    let watchdog = state.watchdog.clone();
    tauri::async_runtime::spawn_blocking(move || {
        watchdog.watch(selected_player(&session_id)?, target, auto_open)
    })
    .await
    .map_err(|_| AppError::WatchUnavailable)?
}

#[tauri::command]
pub(crate) async fn watchdog_rearm(
    state: State<'_, AppState>,
    id: Uuid,
    session_id: String,
) -> Result<()> {
    let watchdog = state.watchdog.clone();
    tauri::async_runtime::spawn_blocking(move || watchdog.rearm(id, selected_player(&session_id)?))
        .await
        .map_err(|_| AppError::WatchUnavailable)?
}

#[tauri::command]
pub(crate) async fn watchdog_remove(state: State<'_, AppState>, id: Uuid) -> Result<()> {
    let watchdog = state.watchdog.clone();
    tauri::async_runtime::spawn_blocking(move || watchdog.remove(id))
        .await
        .map_err(|_| AppError::WatchUnavailable)?
}

#[tauri::command]
pub(crate) async fn watchdog_open(state: State<'_, AppState>, id: Uuid) -> Result<()> {
    let watchdog = state.watchdog.clone();
    let games = state.games.clone();
    tauri::async_runtime::spawn_blocking(move || watchdog.open(id, &games))
        .await
        .map_err(|_| AppError::WatchUnavailable)?
}
