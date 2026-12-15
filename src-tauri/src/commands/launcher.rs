use tauri::State;
use uuid::Uuid;

use crate::{error::Result, launcher::LauncherStatusDto, state::AppState};

#[tauri::command]
pub(crate) async fn launcher_status(state: State<'_, AppState>) -> Result<LauncherStatusDto> {
    let accounts = state.vault.lock().await.list()?;
    state.launcher.status(&accounts)
}

#[tauri::command]
pub(crate) async fn launcher_configure(
    state: State<'_, AppState>,
    accounts: Vec<Uuid>,
    stagger_secs: u64,
    auto_tile_after_launch: bool,
    same_server: bool,
) -> Result<LauncherStatusDto> {
    let known = state.vault.lock().await.list()?;
    state.launcher.configure(
        accounts,
        stagger_secs,
        auto_tile_after_launch,
        same_server,
        &known,
    )
}

#[tauri::command]
pub(crate) async fn launcher_start(
    state: State<'_, AppState>,
    game_id: Uuid,
) -> Result<LauncherStatusDto> {
    let (target, watch_target) = {
        let games = state.games.lock().await;
        (games.launch_target(game_id)?, games.watch_target(game_id)?)
    };
    let accounts = state.vault.lock().await.list()?;
    state.launcher.start(
        target,
        watch_target,
        accounts,
        state.vault.clone(),
        state.roblox.clone(),
        state.sessions.clone(),
        state.optimizer.clone(),
        state.watchdog.clone(),
    )
}

#[tauri::command]
pub(crate) async fn launcher_cancel(state: State<'_, AppState>) -> Result<LauncherStatusDto> {
    state.launcher.cancel()?;
    let accounts = state.vault.lock().await.list()?;
    state.launcher.status(&accounts)
}
