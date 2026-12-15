//! Native multi-account launcher.
//!
//! One game card starts every selected saved account. For each account the
//! vault yields its `.ROBLOSECURITY` cookie, `auth.roblox.com` issues a
//! single-use ticket, and `roblox-player:` hands the ticket to the official
//! Roblox launcher. Between launches `win32::singleton` drops the client's
//! `ROBLOX_singletonEvent` handle so the next instance is allowed to start.
//!
//! Invariants kept here: cookies and tickets never leave this module, no step
//! is written to a log, and each secret is zeroized as soon as it is used.

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::{AppError, Result},
    game_library::{LaunchTarget, WatchTarget},
    optimizer::Optimizer,
    roblox::{
        client::RobloxClient,
        join::{self, PrivateTarget},
    },
    sessions::{LinkedAccount, SessionAction, Sessions},
    storage::replace_file,
    vault::{AccountDto, Vault},
    watchdog::Watchdog,
    win32::{
        browser,
        process::{self, PlayerId},
        singleton,
        windows::{players, system_ram},
    },
};

const CONFIG_VERSION: u8 = 2;
const MAX_ACCOUNTS: usize = 32;
const WINDOW_WAIT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
struct LauncherConfig {
    version: u8,
    selected_accounts: Vec<Uuid>,
    stagger_secs: u64,
    auto_tile_after_launch: bool,
    same_server: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            selected_accounts: Vec::new(),
            stagger_secs: 8,
            auto_tile_after_launch: true,
            same_server: true,
        }
    }
}

impl LauncherConfig {
    fn valid(&self) -> bool {
        self.version == CONFIG_VERSION
            && self.selected_accounts.len() <= MAX_ACCOUNTS
            && valid_stagger(self.stagger_secs)
    }
}

fn valid_stagger(seconds: u64) -> bool {
    (3..=15).contains(&seconds)
}

#[derive(Serialize)]
pub(crate) struct LauncherStatusDto {
    roblox_installed: bool,
    running_players: usize,
    accounts: Vec<AccountDto>,
    selected_accounts: Vec<Uuid>,
    stagger_secs: u64,
    auto_tile_after_launch: bool,
    same_server: bool,
    running: bool,
    current_index: usize,
    total: usize,
    current_account: Option<String>,
    last_message: Option<String>,
}

struct LauncherRuntime {
    config: LauncherConfig,
    running: bool,
    current_index: usize,
    total: usize,
    current_account: Option<String>,
    last_message: Option<String>,
}

pub(crate) struct Launcher {
    path: PathBuf,
    runtime: Arc<Mutex<LauncherRuntime>>,
    cancel_flag: Arc<AtomicBool>,
}

impl Launcher {
    pub fn new(path: PathBuf) -> Self {
        let config = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<LauncherConfig>(&bytes).ok())
            .filter(LauncherConfig::valid)
            .unwrap_or_default();
        Self {
            path,
            runtime: Arc::new(Mutex::new(LauncherRuntime {
                config,
                running: false,
                current_index: 0,
                total: 0,
                current_account: None,
                last_message: None,
            })),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn status(&self, accounts: &[AccountDto]) -> Result<LauncherStatusDto> {
        let runtime = self.runtime.lock().map_err(|_| AppError::LauncherConfig)?;
        Ok(build_dto(&runtime, accounts))
    }

    pub fn configure(
        &self,
        accounts: Vec<Uuid>,
        stagger_secs: u64,
        auto_tile_after_launch: bool,
        same_server: bool,
        known: &[AccountDto],
    ) -> Result<LauncherStatusDto> {
        if !valid_stagger(stagger_secs) {
            return Err(AppError::LauncherConfig);
        }
        let mut selected: Vec<Uuid> = Vec::new();
        for id in accounts {
            if !known.iter().any(|account| account.id == id) {
                return Err(AppError::AccountMissing);
            }
            if !selected.contains(&id) {
                selected.push(id);
            }
        }
        if selected.len() > MAX_ACCOUNTS {
            return Err(AppError::LauncherConfig);
        }
        let next = LauncherConfig {
            version: CONFIG_VERSION,
            selected_accounts: selected,
            stagger_secs,
            auto_tile_after_launch,
            same_server,
        };
        let bytes = serde_json::to_vec_pretty(&next).map_err(|_| AppError::LauncherConfig)?;
        replace_file(&self.path, &bytes).map_err(|_| AppError::LauncherConfig)?;
        let mut runtime = self.runtime.lock().map_err(|_| AppError::LauncherConfig)?;
        runtime.config = next;
        Ok(build_dto(&runtime, known))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &self,
        target: LaunchTarget,
        watch_target: WatchTarget,
        accounts: Vec<AccountDto>,
        vault: Arc<tokio::sync::Mutex<Vault>>,
        client: RobloxClient,
        sessions: Arc<Sessions>,
        optimizer: Arc<Optimizer>,
        watchdog: Arc<Watchdog>,
    ) -> Result<LauncherStatusDto> {
        if target.invitation.is_some() && target.link_code.is_none() {
            return Err(AppError::InvalidInvitation);
        }
        let (queue, stagger_secs, auto_tile, same_server) = {
            let mut runtime = self.runtime.lock().map_err(|_| AppError::LauncherConfig)?;
            if runtime.running {
                return Err(AppError::LaunchInProgress);
            }
            let queue = queue_for(&runtime.config, &accounts);
            if queue.is_empty() {
                return Err(AppError::NoAccountsSelected);
            }
            self.cancel_flag.store(false, Ordering::SeqCst);
            runtime.running = true;
            runtime.current_index = 0;
            runtime.total = queue.len();
            runtime.current_account = None;
            runtime.last_message = None;
            (
                queue,
                runtime.config.stagger_secs,
                runtime.config.auto_tile_after_launch,
                runtime.config.same_server,
            )
        };

        let runtime_ref = self.runtime.clone();
        let cancel_flag = self.cancel_flag.clone();
        let total = queue.len();
        tauri::async_runtime::spawn(async move {
            let opt_init = optimizer.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                opt_init.ensure_enabled_for_launch();
            })
            .await;

            let mut launched = 0usize;
            let mut final_message: Option<String> = None;
            let mut private: Option<PrivateTarget> = None;
            let mut note: Option<String> = None;
            let mut known_pids = snapshot_player_pids().await;

            // One public server for the whole group, when the game is public.
            let job = if same_server && target.invitation.is_none() {
                join::public_server_job(&client, target.place_id, total).await
            } else {
                None
            };
            if same_server && target.invitation.is_none() && job.is_none() && total > 1 {
                note = Some(format!(
                    "No public server had room for {total} accounts, so they may land in different servers."
                ));
            }

            for (index, account) in queue.iter().enumerate() {
                if cancel_flag.load(Ordering::SeqCst) {
                    final_message = Some(format!(
                        "Launch cancelled after {launched} account(s)."
                    ));
                    break;
                }

                if let (Some((used, memory)), Ok(status)) = (system_ram(), optimizer.status())
                    && memory > 0
                {
                    let percent = (u128::from(used) * 100) / u128::from(memory);
                    if percent >= u128::from(status.ram_guard_percent) {
                        final_message = Some(format!(
                            "Paused before {}: system RAM reached {percent}% (RAM Guard {}%).",
                            account.username, status.ram_guard_percent
                        ));
                        break;
                    }
                }

                if let Ok(mut state) = runtime_ref.lock() {
                    state.current_index = index + 1;
                    state.current_account = Some(account.username.clone());
                }

                let launch_started = Instant::now();
                match launch_one_account(
                    account.id,
                    &target,
                    &vault,
                    &client,
                    job.as_deref(),
                    &mut private,
                )
                .await
                {
                    Ok(()) => launched += 1,
                    Err(error) => {
                        final_message = Some(format!("Stopped on {}: {error}", account.username));
                        break;
                    }
                }

                let is_last = index + 1 == queue.len();
                let wait_budget = if is_last {
                    WINDOW_WAIT_TIMEOUT
                } else {
                    Duration::from_secs(stagger_secs)
                };

                if let Some(pid) = await_and_rename_player_window(
                    &known_pids,
                    &account.username,
                    wait_budget,
                    &cancel_flag,
                )
                .await
                {
                    known_pids.insert(pid.pid);
                    sessions.link_pid(
                        pid.pid,
                        LinkedAccount {
                            account_id: account.id,
                            username: account.username.clone(),
                            avatar_url: account.avatar_url.clone(),
                            game_id: Some(watch_target.game_id()),
                            game_name: Some(target.name.clone()),
                        },
                    );
                    let _ = watchdog.watch_account(
                        pid,
                        watch_target.clone(),
                        true,
                        account.id,
                        account.username.clone(),
                    );
                }

                if !is_last {
                    let remaining = Duration::from_secs(stagger_secs)
                        .saturating_sub(launch_started.elapsed());
                    if !remaining.is_zero()
                        && sleep_cancellable(remaining, &cancel_flag).await
                    {
                        final_message = Some(format!(
                            "Launch cancelled after {launched} account(s)."
                        ));
                        break;
                    }
                }
            }

            if final_message.is_none() {
                if auto_tile && launched > 0 && !cancel_flag.load(Ordering::SeqCst) {
                    let sessions_clone = sessions.clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        let _ = sessions_clone.action(SessionAction::Tile, None);
                    })
                    .await;
                }
                let mut message =
                    format!("Launched {launched} account(s) into {}.", target.name);
                if let Some(note) = note {
                    message.push(' ');
                    message.push_str(&note);
                }
                final_message = Some(message);
            }

            if let Ok(mut state) = runtime_ref.lock() {
                state.running = false;
                state.current_account = None;
                state.last_message = final_message;
            }
        });

        self.status(&accounts)
    }

    /// Relaunches one saved account (used by the Auto-Rejoin Watchdog), renames
    /// its new window, optionally re-tiles, and returns the new `PlayerId` so
    /// the Watchdog can immediately re-arm itself.
    pub async fn relaunch_one(
        &self,
        account_id: Uuid,
        username: String,
        target: LaunchTarget,
        vault: Arc<tokio::sync::Mutex<Vault>>,
        client: RobloxClient,
        sessions: Arc<Sessions>,
    ) -> Result<Option<PlayerId>> {
        let auto_tile = self
            .runtime
            .lock()
            .map(|state| state.config.auto_tile_after_launch)
            .unwrap_or(true);
        let known_pids = snapshot_player_pids().await;
        let mut private: Option<PrivateTarget> = None;
        launch_one_account(account_id, &target, &vault, &client, None, &mut private).await?;
        let never_cancel = AtomicBool::new(false);
        let Some(player_id) = await_and_rename_player_window(
            &known_pids,
            &username,
            WINDOW_WAIT_TIMEOUT,
            &never_cancel,
        )
        .await
        else {
            return Ok(None);
        };
        if auto_tile {
            let sessions_clone = sessions.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                let _ = sessions_clone.action(SessionAction::Tile, None);
            })
            .await;
        }
        Ok(Some(player_id))
    }

    pub fn cancel(&self) -> Result<()> {
        self.cancel_flag.store(true, Ordering::SeqCst);
        Ok(())
    }
}

async fn launch_one_account(
    account_id: Uuid,
    target: &LaunchTarget,
    vault: &Arc<tokio::sync::Mutex<Vault>>,
    client: &RobloxClient,
    job: Option<&str>,
    private: &mut Option<PrivateTarget>,
) -> Result<()> {
    let (_, cookie) = {
        let guard = vault.lock().await;
        guard.launch_material(account_id)?
    };

    if let Some(invitation) = &target.invitation
        && private.is_none()
    {
        let link_code = target
            .link_code
            .clone()
            .ok_or(AppError::InvalidInvitation)?;
        let access_code =
            join::access_code(client, &cookie, invitation, target.place_id).await?;
        *private = Some(PrivateTarget {
            link_code,
            access_code,
        });
    }

    let ticket = client
        .authentication_ticket(&cookie, target.place_id)
        .await?;
    drop(cookie);

    let tracker = join::browser_tracker_id();
    let uri = join::launch_uri(&ticket, target.place_id, &tracker, job, private.as_ref())?;
    drop(ticket);

    tauri::async_runtime::spawn_blocking(move || {
        let report = singleton::clear();
        if report.blocked > 0 {
            return Err(AppError::SingletonElevated);
        }
        browser::open_protocol(&uri)
    })
    .await
    .map_err(|_| AppError::LaunchUnavailable)?
}

async fn snapshot_player_pids() -> HashSet<u32> {
    tauri::async_runtime::spawn_blocking(|| {
        players(false)
            .unwrap_or_default()
            .into_iter()
            .map(|window| window.pid)
            .collect()
    })
    .await
    .unwrap_or_default()
}

async fn await_and_rename_player_window(
    known_pids: &HashSet<u32>,
    username: &str,
    timeout: Duration,
    cancel_flag: &AtomicBool,
) -> Option<PlayerId> {
    let deadline = Instant::now() + timeout;
    let poll = Duration::from_millis(500);
    while Instant::now() < deadline {
        if cancel_flag.load(Ordering::SeqCst) {
            return None;
        }
        let known = known_pids.clone();
        let label = username.to_owned();
        let found = tauri::async_runtime::spawn_blocking(move || {
            let window = players(false)
                .unwrap_or_default()
                .into_iter()
                .find(|window| !known.contains(&window.pid))?;
            let id = window.process_id();
            let _ = window.rename(&label);
            Some(id)
        })
        .await
        .ok()
        .flatten();
        if found.is_some() {
            return found;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        tokio::time::sleep(remaining.min(poll)).await;
    }
    None
}

/// Selected accounts in their saved order; an empty selection means "all".
fn queue_for(config: &LauncherConfig, accounts: &[AccountDto]) -> Vec<AccountDto> {
    let selected: Vec<&AccountDto> = if config.selected_accounts.is_empty() {
        accounts.iter().collect()
    } else {
        config
            .selected_accounts
            .iter()
            .filter_map(|id| accounts.iter().find(|account| account.id == *id))
            .collect()
    };
    selected.into_iter().cloned().collect()
}

async fn sleep_cancellable(duration: Duration, cancel_flag: &AtomicBool) -> bool {
    let step = Duration::from_millis(250);
    let mut elapsed = Duration::ZERO;
    while elapsed < duration {
        if cancel_flag.load(Ordering::SeqCst) {
            return true;
        }
        let remaining = duration.saturating_sub(elapsed);
        tokio::time::sleep(remaining.min(step)).await;
        elapsed += step;
    }
    cancel_flag.load(Ordering::SeqCst)
}

fn roblox_installed() -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let Ok(versions) = fs::read_dir(PathBuf::from(local).join("Roblox").join("Versions")) else {
        return false;
    };
    versions.flatten().any(|entry| {
        entry
            .path()
            .join("RobloxPlayerBeta.exe")
            .is_file()
    })
}

fn running_players() -> usize {
    process::player_identities().map_or(0, |players| players.len())
}

fn build_dto(runtime: &LauncherRuntime, accounts: &[AccountDto]) -> LauncherStatusDto {
    let selected = queue_for(&runtime.config, accounts)
        .into_iter()
        .map(|account| account.id)
        .collect();
    LauncherStatusDto {
        roblox_installed: roblox_installed(),
        running_players: running_players(),
        accounts: accounts.to_vec(),
        selected_accounts: selected,
        stagger_secs: runtime.config.stagger_secs,
        auto_tile_after_launch: runtime.config.auto_tile_after_launch,
        same_server: runtime.config.same_server,
        running: runtime.running,
        current_index: runtime.current_index,
        total: runtime.total,
        current_account: runtime.current_account.clone(),
        last_message: runtime.last_message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::CookieHealth;

    fn account(username: &str) -> AccountDto {
        AccountDto {
            id: Uuid::new_v4(),
            user_id: 1,
            username: username.to_owned(),
            display_name: username.to_owned(),
            avatar_url: None,
            groups: Vec::new(),
            added_at: String::new(),
            last_verified: None,
            health: CookieHealth::Valid,
        }
    }

    #[test]
    fn config_validates_bounds_and_persists_the_account_selection() {
        let root = std::env::temp_dir().join(format!("rbxdeck-launcher-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("launcher.json");
        let launcher = Launcher::new(path.clone());
        let accounts = vec![account("Alpha"), account("Bravo")];
        let ids = || accounts.iter().map(|account| account.id).collect::<Vec<_>>();

        assert!(matches!(
            launcher.configure(ids(), 2, true, true, &accounts),
            Err(AppError::LauncherConfig)
        ));
        assert!(matches!(
            launcher.configure(ids(), 16, true, true, &accounts),
            Err(AppError::LauncherConfig)
        ));
        assert!(matches!(
            launcher.configure(vec![Uuid::new_v4()], 8, true, true, &accounts),
            Err(AppError::AccountMissing)
        ));

        let saved = launcher
            .configure(vec![ids()[1], ids()[0], ids()[1]], 8, false, false, &accounts)
            .unwrap();
        assert_eq!(saved.selected_accounts, vec![ids()[1], ids()[0]]);
        assert_eq!(saved.stagger_secs, 8);
        assert!(!saved.auto_tile_after_launch);
        assert!(!saved.same_server);
        assert_eq!(saved.accounts.len(), 2);

        let reopened = Launcher::new(path);
        let status = reopened.status(&accounts).unwrap();
        assert_eq!(status.selected_accounts, vec![ids()[1], ids()[0]]);
        assert!(!status.same_server);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_empty_selection_means_every_saved_account() {
        let accounts = vec![account("Alpha"), account("Bravo")];
        let queue = queue_for(&LauncherConfig::default(), &accounts);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0].username, "Alpha");

        let config = LauncherConfig {
            selected_accounts: vec![accounts[1].id, Uuid::new_v4()],
            ..LauncherConfig::default()
        };
        let queue = queue_for(&config, &accounts);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].username, "Bravo");
    }
}
