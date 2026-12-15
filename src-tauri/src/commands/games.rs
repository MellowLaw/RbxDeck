use serde::Deserialize;
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    error::{AppError, Result},
    game_library::{GameDto, InvitationChange},
    roblox::games::{parse_place, private_invitation},
    state::AppState,
    win32::browser,
};

#[derive(Deserialize)]
pub(crate) struct GameInput {
    id: Option<Uuid>,
    place: String,
    name: String,
    private_server: bool,
    invitation: Zeroizing<String>,
}

#[tauri::command]
pub(crate) async fn games_list(state: State<'_, AppState>) -> Result<Vec<GameDto>> {
    state.games.lock().await.list()
}

#[tauri::command]
pub(crate) async fn games_save(
    state: State<'_, AppState>,
    input: GameInput,
) -> Result<Vec<GameDto>> {
    let place = parse_place(&input.place)?;
    if input.name.trim().chars().count() > 100 {
        return Err(AppError::InvalidGameName);
    }
    let invitation = if !input.private_server {
        InvitationChange::Clear
    } else if input.invitation.trim().is_empty() && input.id.is_some() {
        InvitationChange::Keep
    } else {
        InvitationChange::Set(private_invitation(&input.invitation, place)?)
    };
    drop(input.invitation);
    let metadata = state.roblox.game_metadata(place).await;
    state
        .games
        .lock()
        .await
        .save(input.id, place, &input.name, metadata, invitation)
}

#[tauri::command]
pub(crate) async fn games_delete(state: State<'_, AppState>, id: Uuid) -> Result<Vec<GameDto>> {
    state.games.lock().await.delete(id)
}

#[tauri::command]
pub(crate) async fn games_refresh_metadata(state: State<'_, AppState>) -> Result<Vec<GameDto>> {
    let missing = state.games.lock().await.missing_cover_places()?;
    if missing.is_empty() {
        return state.games.lock().await.list();
    }
    let mut updates = Vec::with_capacity(missing.len());
    for (id, place_id) in missing {
        let meta = state.roblox.game_metadata(place_id).await;
        updates.push((id, meta));
    }
    state.games.lock().await.apply_metadata(updates)
}

#[tauri::command]
pub(crate) async fn games_open(state: State<'_, AppState>, id: Uuid) -> Result<()> {
    let url = state.games.lock().await.browser_destination(id)?;
    tauri::async_runtime::spawn_blocking(move || browser::open_https(&url))
        .await
        .map_err(|_| AppError::BrowserUnavailable)?
}
