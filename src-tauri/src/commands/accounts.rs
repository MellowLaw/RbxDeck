use serde::Serialize;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::{
    error::Result,
    state::AppState,
    vault::{AccountDto, login_webview::Capture},
};

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum LoginResult {
    Pending,
    Closed,
    Saved { accounts: Vec<AccountDto> },
}

#[tauri::command]
pub(crate) async fn accounts_list(state: State<'_, AppState>) -> Result<Vec<AccountDto>> {
    state.vault.lock().await.list()
}

#[tauri::command]
pub(crate) async fn accounts_start_login(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    let _gate = state.tray.window_gate.lock().await;
    if state.tray.parked() {
        return Err(crate::error::AppError::LoginWindow);
    }
    state.login.start(&app).await
}

#[tauri::command]
pub(crate) async fn accounts_complete_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LoginResult> {
    let cookie = match state.login.capture(&app).await? {
        Capture::Pending => return Ok(LoginResult::Pending),
        Capture::Closed => return Ok(LoginResult::Closed),
        Capture::Captured(cookie) => cookie,
    };
    let user = state.roblox.authenticated_user(&cookie).await?;
    let avatar = state.roblox.avatar_headshot(user.id).await;
    let accounts = state.vault.lock().await.add(user, cookie, avatar)?;
    Ok(LoginResult::Saved { accounts })
}

#[tauri::command]
pub(crate) async fn accounts_cancel_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<()> {
    state.login.cancel(&app).await
}

#[tauri::command]
pub(crate) async fn accounts_verify_all(state: State<'_, AppState>) -> Result<Vec<AccountDto>> {
    state.vault.lock().await.verify_all(&state.roblox).await
}

#[tauri::command]
pub(crate) async fn accounts_refresh_avatars(
    state: State<'_, AppState>,
) -> Result<Vec<AccountDto>> {
    state
        .vault
        .lock()
        .await
        .refresh_missing_avatars(&state.roblox)
        .await
}

#[tauri::command]
pub(crate) async fn accounts_delete(
    state: State<'_, AppState>,
    id: Uuid,
) -> Result<Vec<AccountDto>> {
    state.vault.lock().await.delete(id)
}

#[tauri::command]
pub(crate) async fn accounts_set_groups(
    state: State<'_, AppState>,
    id: Uuid,
    groups: Vec<String>,
) -> Result<Vec<AccountDto>> {
    state.vault.lock().await.set_groups(id, groups)
}
