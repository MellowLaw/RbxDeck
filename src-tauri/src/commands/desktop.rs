use std::collections::HashMap;

use tauri::{AppHandle, State};

use crate::{
    error::{AppError, Result},
    sessions::{DesktopDto, LayoutOptions, LinkedAccount, SessionAction},
    state::AppState,
    tray,
    win32::{layout::WindowSize, process::PowerTier, windows::players},
};

#[tauri::command]
pub(crate) async fn desktop_snapshot(state: State<'_, AppState>) -> Result<DesktopDto> {
    let sessions = state.sessions.clone();
    let hotkeys = state.hotkeys.status();
    let tray = state.tray.available();
    let optimizer = state.optimizer.clone();
    let accounts = state.vault.lock().await.list().unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let opt_status = optimizer.status()?;
        sessions.snapshot(hotkeys, tray, opt_status, &optimizer, &accounts)
    })
    .await
    .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn sessions_previews() -> Result<HashMap<String, String>> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut map = HashMap::new();
        for window in players(false)? {
            if !window.minimized
                && let Some(url) = window.preview()
            {
                map.insert(window.id(), url);
            }
        }
        Ok(map)
    })
    .await
    .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn session_set_power(
    state: State<'_, AppState>,
    id: String,
    tier: PowerTier,
) -> Result<()> {
    let optimizer = state.optimizer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let window = players(false)?
            .into_iter()
            .find(|w| w.id() == id)
            .ok_or(AppError::SessionMissing)?;
        optimizer.set_session_power(window.process_id(), tier)
    })
    .await
    .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn session_toggle_mute(
    state: State<'_, AppState>,
    id: String,
    muted: bool,
) -> Result<()> {
    let optimizer = state.optimizer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let window = players(false)?
            .into_iter()
            .find(|w| w.id() == id)
            .ok_or(AppError::SessionMissing)?;
        optimizer.set_session_mute(window.process_id(), muted)
    })
    .await
    .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn session_relaunch(state: State<'_, AppState>, id: String) -> Result<()> {
    let (stale_pid, linked) = state
        .sessions
        .linked_for_id(&id)
        .ok_or(AppError::SessionMissing)?;
    let game_id = linked.game_id.ok_or(AppError::GameMissing)?;
    let (target, watch_target) = {
        let games = state.games.lock().await;
        (games.launch_target(game_id)?, games.watch_target(game_id)?)
    };
    let watchdog = state.watchdog.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Ok(list) = players(false)
            && let Some(window) = list.into_iter().find(|w| w.pid == stale_pid)
        {
            watchdog.end_intentionally(window.process_id(), || window.kill());
        }
    })
    .await;
    if let Some(new_player) = state
        .launcher
        .relaunch_one(
            linked.account_id,
            linked.username.clone(),
            target,
            state.vault.clone(),
            state.roblox.clone(),
            state.sessions.clone(),
        )
        .await?
    {
        state.sessions.link_pid(
            new_player.pid,
            LinkedAccount {
                account_id: linked.account_id,
                username: linked.username.clone(),
                avatar_url: linked.avatar_url,
                game_id: Some(game_id),
                game_name: linked.game_name,
            },
        );
        let _ = state.watchdog.watch_account(
            new_player,
            watch_target,
            true,
            linked.account_id,
            linked.username,
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn instances_action(
    state: State<'_, AppState>,
    action: SessionAction,
    id: Option<String>,
) -> Result<usize> {
    let sessions = state.sessions.clone();
    tauri::async_runtime::spawn_blocking(move || sessions.action(action, id.as_deref()))
        .await
        .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn instances_rename(
    state: State<'_, AppState>,
    id: String,
    username: String,
) -> Result<()> {
    let sessions = state.sessions.clone();
    tauri::async_runtime::spawn_blocking(move || sessions.rename(&id, &username))
        .await
        .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn layout_set(state: State<'_, AppState>, options: LayoutOptions) -> Result<()> {
    state.sessions.set_layout(options)
}

#[tauri::command]
pub(crate) async fn layout_set_window_size(
    state: State<'_, AppState>,
    id: String,
    size: WindowSize,
) -> Result<()> {
    let sessions = state.sessions.clone();
    tauri::async_runtime::spawn_blocking(move || sessions.set_window_size(id, size))
        .await
        .map_err(|_| AppError::SessionScan)?
}

#[tauri::command]
pub(crate) async fn system_hide_to_tray(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    tray::park(&app, &state).await
}
