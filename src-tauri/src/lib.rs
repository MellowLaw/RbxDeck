mod clicker;
mod commands;
mod error;
mod game_library;
mod launcher;
mod optimizer;
mod roblox;
mod sessions;
mod state;
mod storage;
mod tray;
mod updater;
mod vault;
mod watchdog;
mod win32;

use tauri::{Manager, RunEvent};

use commands::accounts::*;
use commands::clicker::*;
use commands::desktop::*;
use commands::games::*;
use commands::launcher::*;
use commands::settings::*;
use commands::watchdog::*;
use state::AppState;
use updater::{updater_check, updater_dismiss, updater_install, updater_skip, updater_state};

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            app.manage(AppState::new()?);
            let state = app.state::<AppState>();
            state.optimizer.start();
            state.clicker.start_loop();
            state.watchdog.start(
                state.games.clone(),
                state.vault.clone(),
                state.roblox.clone(),
                state.launcher.clone(),
                state.sessions.clone(),
            );
            state.tray.install(app.handle().clone());
            updater::spawn_startup_check(app.handle().clone(), state.updater.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            accounts_list,
            accounts_start_login,
            accounts_complete_login,
            accounts_cancel_login,
            accounts_verify_all,
            accounts_refresh_avatars,
            accounts_delete,
            accounts_set_groups,
            games_list,
            games_save,
            games_delete,
            games_refresh_metadata,
            games_open,
            launcher_status,
            launcher_configure,
            launcher_start,
            launcher_cancel,
            clicker_status,
            clicker_toggle,
            clicker_configure,
            clicker_set_target,
            clicker_apply_all,
            desktop_snapshot,
            sessions_previews,
            session_set_power,
            session_toggle_mute,
            session_relaunch,
            instances_action,
            instances_rename,
            layout_set,
            layout_set_window_size,
            system_hide_to_tray,
            settings_get,
            settings_update,
            optimizer_restore_defaults,
            optimizer_toggle_afk_boost,
            hotkeys_get,
            hotkeys_update,
            watchdog_watch,
            watchdog_rearm,
            watchdog_remove,
            watchdog_open,
            updater_state,
            updater_check,
            updater_install,
            updater_dismiss,
            updater_skip,
        ])
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| panic!("RbxDeck could not start: {error}"));

    app.run(|app, event| {
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
            if !app.state::<AppState>().tray.parked() {
                tauri::async_runtime::spawn(tray::exit(app.clone()));
            }
        }
    });
}
