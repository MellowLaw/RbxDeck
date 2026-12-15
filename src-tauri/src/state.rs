use std::{env, path::PathBuf, sync::Arc};

use tokio::sync::Mutex;

use crate::{
    clicker::Clicker,
    error::{AppError, Result},
    game_library::GameLibrary,
    launcher::Launcher,
    optimizer::Optimizer,
    roblox::client::RobloxClient,
    sessions::Sessions,
    tray::TrayState,
    updater::Updater,
    vault::{Vault, login_webview::Login},
    watchdog::Watchdog,
    win32::hotkeys::Hotkeys,
};

pub(crate) struct AppState {
    pub vault: Arc<Mutex<Vault>>,
    pub login: Login,
    pub roblox: RobloxClient,
    pub games: Arc<Mutex<GameLibrary>>,
    pub sessions: Arc<Sessions>,
    pub hotkeys: Hotkeys,
    pub tray: TrayState,
    pub optimizer: Arc<Optimizer>,
    pub watchdog: Arc<Watchdog>,
    pub launcher: Arc<Launcher>,
    pub clicker: Arc<Clicker>,
    pub updater: Arc<Updater>,
}

impl AppState {
    pub fn new() -> Result<Self> {
        let roaming = env::var_os("APPDATA").ok_or(AppError::Storage)?;
        let local = env::var_os("LOCALAPPDATA").ok_or(AppError::Storage)?;
        let root = PathBuf::from(roaming).join("RbxDeck");
        let vault = Vault::open(root.clone())?;
        let local = PathBuf::from(local);
        let login = Login::new(local.join("RbxDeck").join("webview2_temp"))?;
        let watchdog = Arc::new(Watchdog::new(local.join("Roblox").join("logs")));
        let sessions = Arc::new(Sessions::new(watchdog.clone()));
        let optimizer = Arc::new(Optimizer::new(&root, &local));
        let launcher = Arc::new(Launcher::new(root.join("launcher.json")));
        let clicker = Arc::new(Clicker::new());
        let updater = Arc::new(Updater::new(
            env!("CARGO_PKG_VERSION").to_string(),
            root.join("updater.json"),
        ));
        sessions.load_layout(optimizer.get()?.preferences.layout)?;
        let controls = sessions.clone();
        let clicker_hotkey = clicker.clone();
        let roblox = RobloxClient::new()?;
        Ok(Self {
            vault: Arc::new(Mutex::new(vault)),
            login,
            roblox,
            games: Arc::new(Mutex::new(GameLibrary::new(root.join("config.json")))),
            sessions,
            hotkeys: Hotkeys::start(root.join("hotkeys.json"), move |action| {
                if matches!(action, crate::win32::hotkeys::HotkeyAction::ToggleClicker) {
                    let _ = clicker_hotkey.toggle();
                } else if matches!(action, crate::win32::hotkeys::HotkeyAction::Kill) {
                    let controls = controls.clone();
                    tauri::async_runtime::spawn_blocking(move || controls.hotkey(action));
                } else {
                    controls.hotkey(action);
                }
            }),
            tray: TrayState::default(),
            optimizer,
            watchdog,
            launcher,
            clicker,
            updater,
        })
    }
}
