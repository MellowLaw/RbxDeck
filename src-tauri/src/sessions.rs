use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::{AppError, Result},
    optimizer::{Optimizer, Status as OptimizerStatus},
    vault::AccountDto,
    watchdog::{WatchSnapshot, Watchdog},
    win32::{
        audio,
        hardware::GpuMonitor,
        hotkeys::{HotkeyAction, HotkeyStatus},
        layout::{LayoutMode, Rect, WindowSize, monitors, window_slots},
        process::{CpuTimes, PowerTier},
        windows::{PlayerWindow, confirm_kill, players, system_ram},
    },
};

#[derive(Clone)]
pub(crate) struct LinkedAccount {
    pub account_id: Uuid,
    pub username: String,
    pub avatar_url: Option<String>,
    pub game_id: Option<Uuid>,
    pub game_name: Option<String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct LayoutOptions {
    mode: LayoutMode,
    monitor_id: Option<String>,
}

#[derive(Serialize)]
struct SessionDto {
    id: String,
    pid: u32,
    title: String,
    account_id: Option<Uuid>,
    username: Option<String>,
    avatar_url: Option<String>,
    game_id: Option<Uuid>,
    game_name: Option<String>,
    uptime_secs: Option<u64>,
    power_tier: PowerTier,
    muted: bool,
    minimized: bool,
    ram_mb: Option<usize>,
    tile_size: WindowSize,
}

#[derive(Serialize)]
struct MonitorDto {
    id: String,
    primary: bool,
    width: i32,
    height: i32,
}

#[derive(Serialize)]
struct RamDto {
    used_bytes: u64,
    total_bytes: u64,
}

#[derive(Serialize)]
pub(crate) struct DesktopDto {
    sessions: Vec<SessionDto>,
    monitors: Vec<MonitorDto>,
    layout: LayoutOptions,
    ram: Option<RamDto>,
    hotkeys: HotkeyStatus,
    tray: bool,
    cpu_percent: Option<f64>,
    gpu_percent: Option<f64>,
    optimizer: OptimizerStatus,
    ram_guard_active: bool,
    toggle_result: Option<String>,
    watches: Vec<WatchSnapshot>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SessionAction {
    Toggle,
    Minimize,
    Restore,
    Tile,
    Focus,
    Kill,
}

pub(crate) struct Sessions {
    layout: Mutex<LayoutOptions>,
    window_sizes: Mutex<HashMap<String, WindowSize>>,
    placed_rects: Mutex<HashMap<String, Rect>>,
    links: Mutex<HashMap<u32, LinkedAccount>>,
    confirming_close: Mutex<()>,
    cpu: Mutex<Option<CpuTimes>>,
    gpu: Mutex<Option<GpuMonitor>>,
    toggle_result: Mutex<Option<String>>,
    watchdog: Arc<Watchdog>,
}

impl Sessions {
    pub fn new(watchdog: Arc<Watchdog>) -> Self {
        Self {
            layout: Mutex::new(LayoutOptions::default()),
            window_sizes: Mutex::new(HashMap::new()),
            placed_rects: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            confirming_close: Mutex::new(()),
            cpu: Mutex::new(None),
            gpu: Mutex::new(GpuMonitor::open()),
            toggle_result: Mutex::new(None),
            watchdog,
        }
    }

    pub fn link_pid(&self, pid: u32, info: LinkedAccount) {
        if let Ok(mut links) = self.links.lock() {
            links.insert(pid, info);
        }
    }

    pub fn linked_for_id(&self, id: &str) -> Option<(u32, LinkedAccount)> {
        let pid = id.split(':').next()?.parse::<u32>().ok()?;
        let links = self.links.lock().ok()?;
        links.get(&pid).cloned().map(|info| (pid, info))
    }

    fn layout(&self) -> Result<LayoutOptions> {
        self.layout
            .lock()
            .map(|layout| layout.clone())
            .map_err(|_| AppError::MonitorMissing)
    }

    pub fn snapshot(
        &self,
        hotkeys: HotkeyStatus,
        tray: bool,
        optimizer_status: OptimizerStatus,
        optimizer: &Optimizer,
        accounts: &[AccountDto],
    ) -> Result<DesktopDto> {
        let now_ticks = current_filetime_ticks();
        let sessions = {
            let mut sizes = self
                .window_sizes
                .lock()
                .map_err(|_| AppError::SessionScan)?;
            let mut links = self.links.lock().map_err(|_| AppError::SessionScan)?;
            let raw_windows = players(true)?;
            let pid_map: HashMap<u32, _> = raw_windows
                .iter()
                .map(|w| (w.pid, w.process_id()))
                .collect();
            let muted_pids = audio::read_muted_pids(&pid_map);

            let sessions: Vec<_> = raw_windows
                .into_iter()
                .map(|window| {
                    let pid = window.pid;
                    let player_id = window.process_id();
                    let id = window.id();
                    let linked = links.get(&pid);
                    let parsed_name = linked
                        .map(|l| l.username.clone())
                        .or_else(|| parse_window_username(&window.title));
                    let matched_account = linked
                        .and_then(|l| accounts.iter().find(|a| a.id == l.account_id))
                        .or_else(|| {
                            parsed_name.as_deref().and_then(|name| {
                                accounts
                                    .iter()
                                    .find(|a| a.username.eq_ignore_ascii_case(name))
                            })
                        });
                    let uptime_secs = now_ticks
                        .checked_sub(player_id.creation_time())
                        .map(|ticks| ticks / 10_000_000);
                    SessionDto {
                        tile_size: sizes.get(&id).copied().unwrap_or_default(),
                        account_id: matched_account
                            .map(|a| a.id)
                            .or_else(|| linked.map(|l| l.account_id)),
                        username: matched_account
                            .map(|a| a.username.clone())
                            .or(parsed_name),
                        avatar_url: matched_account
                            .and_then(|a| a.avatar_url.clone())
                            .or_else(|| linked.and_then(|l| l.avatar_url.clone())),
                        game_id: linked.and_then(|l| l.game_id),
                        game_name: linked.and_then(|l| l.game_name.clone()),
                        uptime_secs,
                        power_tier: optimizer.power_tier_of(player_id),
                        muted: muted_pids.contains(&pid),
                        id,
                        pid,
                        title: window.title,
                        minimized: window.minimized,
                        ram_mb: window.ram_mb,
                    }
                })
                .collect();
            sizes.retain(|id, _| sessions.iter().any(|session| &session.id == id));
            links.retain(|pid, _| sessions.iter().any(|session| session.pid == *pid));
            sessions
        };
        let monitors: Vec<_> = monitors()
            .unwrap_or_default()
            .into_iter()
            .map(|monitor| MonitorDto {
                id: monitor.id,
                primary: monitor.primary,
                width: monitor.work.width,
                height: monitor.work.height,
            })
            .collect();
        let mut layout = self.layout()?;
        if !monitors
            .iter()
            .any(|monitor| Some(&monitor.id) == layout.monitor_id.as_ref())
        {
            layout.monitor_id = None;
        }
        let ram = system_ram().map(|(used_bytes, total_bytes)| RamDto {
            used_bytes,
            total_bytes,
        });
        let ram_guard_active = ram.as_ref().is_some_and(|ram| {
            ram.total_bytes > 0
                && u128::from(ram.used_bytes) * 100
                    >= u128::from(ram.total_bytes) * u128::from(optimizer_status.ram_guard_percent)
        });
        let cpu_percent = CpuTimes::read().and_then(|sample| {
            let mut previous = self.cpu.lock().ok()?;
            previous
                .replace(sample)
                .and_then(|previous| sample.utilization_since(previous))
        });
        let gpu_percent = self
            .gpu
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().and_then(GpuMonitor::sample));
        Ok(DesktopDto {
            sessions,
            monitors,
            layout,
            ram,
            hotkeys,
            tray,
            cpu_percent,
            gpu_percent,
            optimizer: optimizer_status,
            ram_guard_active,
            toggle_result: self
                .toggle_result
                .lock()
                .ok()
                .and_then(|status| status.clone()),
            watches: self.watchdog.snapshot(),
        })
    }

    pub fn set_layout(&self, options: LayoutOptions) -> Result<()> {
        if let Some(id) = options.monitor_id.as_ref()
            && !monitors()?.iter().any(|monitor| &monitor.id == id)
        {
            return Err(AppError::MonitorMissing);
        }
        self.load_layout(options)
    }

    pub fn load_layout(&self, options: LayoutOptions) -> Result<()> {
        *self.layout.lock().map_err(|_| AppError::MonitorMissing)? = options;
        Ok(())
    }

    pub fn set_window_size(&self, id: String, size: WindowSize) -> Result<()> {
        let mut sizes = self
            .window_sizes
            .lock()
            .map_err(|_| AppError::SessionScan)?;
        if !players(false)?.iter().any(|window| window.id() == id) {
            return Err(AppError::SessionMissing);
        }
        if matches!(size, WindowSize::Default) {
            sizes.remove(&id);
        } else {
            sizes.insert(id, size);
        }
        Ok(())
    }

    pub fn rename(&self, id: &str, username: &str) -> Result<()> {
        let username = username.trim();
        if username.is_empty()
            || username.len() > 20
            || !username
                .bytes()
                .all(|char| char.is_ascii_alphanumeric() || char == b'_')
        {
            return Err(AppError::InvalidWindowLabel);
        }
        let window = players(false)?
            .into_iter()
            .find(|player| player.id() == id)
            .ok_or(AppError::SessionMissing)?;
        window.rename(username)
    }

    pub fn hotkey(&self, hotkey: HotkeyAction) {
        let action = match hotkey {
            HotkeyAction::Toggle => SessionAction::Toggle,
            HotkeyAction::Tile => SessionAction::Tile,
            HotkeyAction::Kill => SessionAction::Kill,
            HotkeyAction::ToggleClicker => return,
        };
        let result = self.action(action, None);
        if matches!(hotkey, HotkeyAction::Toggle)
            && let Ok(mut message) = self.toggle_result.lock()
        {
            *message = Some(match result {
                Ok(0) => "Shortcut received. No Roblox Player windows were detected.".into(),
                Ok(count) => format!(
                    "Shortcut received. Windows accepted the request for {count} Roblox window(s)."
                ),
                Err(error) => error.to_string(),
            });
        }
    }

    pub fn action(&self, action: SessionAction, id: Option<&str>) -> Result<usize> {
        let all = players(false)?;
        let windows: Vec<_> = if let Some(id) = id {
            vec![
                all.into_iter()
                    .find(|window| window.id() == id)
                    .ok_or(AppError::SessionMissing)?,
            ]
        } else {
            all
        };
        match action {
            SessionAction::Focus => {
                if id.is_none() {
                    return Err(AppError::SessionMissing);
                }
                let was_min = windows[0].minimized;
                let win_id = windows[0].id();
                windows[0].focus()?;
                if was_min
                    && let Some(rect) = self
                        .placed_rects
                        .lock()
                        .ok()
                        .and_then(|rects| rects.get(&win_id).copied())
                {
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    let _ = windows[0].place(rect);
                }
                Ok(1)
            }
            SessionAction::Tile => self.tile(windows),
            SessionAction::Kill => self.kill(windows),
            SessionAction::Toggle | SessionAction::Minimize | SessionAction::Restore => {
                let minimize = match action {
                    SessionAction::Minimize => true,
                    SessionAction::Restore => false,
                    _ => windows.iter().any(|window| !window.minimized),
                };
                let to_change: Vec<_> = windows
                    .into_iter()
                    .filter(|window| window.minimized != minimize)
                    .collect();
                let count = apply(to_change.iter().map(|window| window.set_minimized(minimize)))?;
                if !minimize && count > 0 {
                    let saved = self
                        .placed_rects
                        .lock()
                        .ok()
                        .map(|rects| rects.clone())
                        .unwrap_or_default();
                    let to_reapply: Vec<_> = to_change
                        .iter()
                        .filter_map(|window| saved.get(&window.id()).copied().map(|r| (window, r)))
                        .collect();
                    if !to_reapply.is_empty() {
                        std::thread::sleep(std::time::Duration::from_millis(80));
                        for (window, rect) in to_reapply {
                            let _ = window.place(rect);
                        }
                    }
                }
                Ok(count)
            }
        }
    }

    fn tile(&self, windows: Vec<PlayerWindow>) -> Result<usize> {
        if windows.is_empty() {
            return Ok(0);
        }
        let options = self.layout()?;
        let monitors = monitors()?;
        let monitor = monitors
            .iter()
            .find(|monitor| Some(&monitor.id) == options.monitor_id.as_ref())
            .unwrap_or(&monitors[0]);
        let sizes: Vec<_> = {
            let sizes = self
                .window_sizes
                .lock()
                .map_err(|_| AppError::SessionScan)?;
            windows
                .iter()
                .map(|window| sizes.get(&window.id()).copied().unwrap_or_default())
                .collect()
        };
        let slots = window_slots(monitor.work, options.mode, &sizes)?;
        if let Ok(mut placed) = self.placed_rects.lock() {
            placed.clear();
            for (window, slot) in windows.iter().zip(slots.iter().copied()) {
                placed.insert(window.id(), slot);
            }
        }
        apply(
            windows
                .iter()
                .zip(slots)
                .map(|(window, slot)| window.place(slot)),
        )
    }

    fn kill(&self, windows: Vec<PlayerWindow>) -> Result<usize> {
        let _confirmation = self
            .confirming_close
            .try_lock()
            .map_err(|_| AppError::CloseInProgress)?;
        if windows.is_empty() || !confirm_kill(windows.len()) {
            return Ok(0);
        }
        apply(windows.iter().map(|window| {
            self.watchdog
                .end_intentionally(window.process_id(), || window.kill())
        }))
    }
}

fn apply(outcomes: impl Iterator<Item = bool>) -> Result<usize> {
    let (mut applied, mut failed) = (0, 0);
    for accepted in outcomes {
        if accepted {
            applied += 1;
        } else {
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(AppError::WindowAction { applied, failed });
    }
    Ok(applied)
}

fn parse_window_username(title: &str) -> Option<String> {
    let inner = title.strip_prefix('[')?.strip_suffix("] - Roblox")?;
    (!inner.is_empty() && inner.len() <= 20).then(|| inner.to_owned())
}

fn current_filetime_ticks() -> u64 {
    // SAFETY: GetSystemTimeAsFileTime has no input buffers and returns UTC FILETIME by value.
    let time = unsafe { ::windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}
