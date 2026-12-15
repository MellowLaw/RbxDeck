#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("The encrypted account vault could not be accessed.")]
    Storage,
    #[error("Windows could not encrypt or decrypt the account vault for this user.")]
    Dpapi,
    #[error("The account vault uses an unsupported format.")]
    InvalidVault,
    #[error("RbxDeck is already open, or its data folder is locked.")]
    InstanceLock,
    #[error("The request was blocked by the Roblox HTTPS allowlist.")]
    BlockedUrl,
    #[error("Roblox could not be reached or returned an unexpected response. Try again.")]
    RobloxUnavailable,
    #[error("The Roblox session has expired. Sign in again.")]
    Expired,
    #[error("The Roblox sign-in window could not be opened.")]
    LoginWindow,
    #[error("The sign-in window is already open.")]
    LoginInProgress,
    #[error("Windows is still using a temporary sign-in profile. Close RbxDeck and try again.")]
    ProfileCleanup,
    #[error("The saved games library could not be read or updated.")]
    GameLibrary,
    #[error("That game is no longer saved.")]
    GameMissing,
    #[error("Enter a Roblox Place ID or a Roblox experience URL.")]
    InvalidPlace,
    #[error("Enter a valid Roblox private-server invitation for this game.")]
    InvalidInvitation,
    #[error("The display name must be 100 characters or fewer.")]
    InvalidGameName,
    #[error("Windows could not open the Roblox link in your browser.")]
    BrowserUnavailable,
    #[error("That Roblox account is no longer saved.")]
    AccountMissing,
    #[error("Use up to 20 group names of 32 characters or fewer.")]
    InvalidGroups,
    #[error("That Roblox window has closed or changed. Refresh the session list.")]
    SessionMissing,
    #[error("Windows could not read the current Roblox windows.")]
    SessionScan,
    #[error(
        "Windows applied the action to {applied} window(s) and could not apply it to {failed}."
    )]
    WindowAction { applied: usize, failed: usize },
    #[error("Windows did not let RbxDeck focus that window. Select Roblox on the taskbar.")]
    WindowFocus,
    #[error("Use a Roblox username of up to 20 letters, numbers, or underscores.")]
    InvalidWindowLabel,
    #[error("Windows could not read an available monitor.")]
    MonitorMissing,
    #[error("The selected monitor fits only {capacity} windows in this layout.")]
    LayoutCapacity { capacity: usize },
    #[error(
        "These window sizes do not fit on the selected monitor. Choose a larger monitor or change the window sizes."
    )]
    MixedLayoutCapacity,
    #[error("Wait for the current Roblox close confirmation to finish.")]
    CloseInProgress,
    #[error("Finish or cancel the Roblox sign-in before parking RbxDeck in the tray.")]
    TrayLoginOpen,
    #[error("The RbxDeck tray icon is unavailable.")]
    TrayUnavailable,
    #[error("Optimizer settings could not be read or saved.")]
    OptimizerSettings,
    #[error(
        "Set the FPS cap to Off or 5–240, RAM Guard to 75–95%, and RAM trimming to Off, 60s, or 120s."
    )]
    OptimizerRange,
    #[error(
        "Some original settings still need restoring. Close Roblox and select Restore Original Settings."
    )]
    OptimizerRestore,
    #[error("That Roblox process could not be monitored or has already closed.")]
    WatchProcess,
    #[error("That Roblox window already has a watchdog.")]
    WatchDuplicate,
    #[error("That watchdog is unavailable or cannot perform this action.")]
    WatchUnavailable,
    #[error(
        "The saved game or its invitation changed. Create a new watchdog for the updated entry."
    )]
    WatchTargetChanged,
    #[error("A multi-account launch is already running. Cancel it or wait for it to finish.")]
    LaunchInProgress,
    #[error("Multi-account launcher settings could not be read or saved.")]
    LauncherConfig,
    #[error(
        "Roblox is not installed or its launcher could not be started. Install Roblox and try again."
    )]
    LaunchUnavailable,
    #[error("Roblox did not issue a launch ticket for this account. Sign in again.")]
    TicketUnavailable,
    #[error("Roblox is rate-limiting launches. Wait a few seconds and try again.")]
    RateLimited,
    #[error("That private-server invitation could not be resolved. Re-save it from Roblox.")]
    PrivateServerUnavailable,
    #[error(
        "The private-server invitation points outside the allowed Roblox website. Use the browser icon on the game card to open the invitation."
    )]
    PrivateInvitationHost,
    #[error("Select at least one saved account before starting a launch.")]
    NoAccountsSelected,
    #[error(
        "Roblox is running as administrator, so RbxDeck cannot unlock another instance. Close Roblox and try again."
    )]
    SingletonElevated,
}

pub type Result<T> = std::result::Result<T, AppError>;

impl serde::Serialize for AppError {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
