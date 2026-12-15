use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use super::log_tailer::{Signal, Tail, associate};
use crate::{
    error::{AppError, Result},
    game_library::{GameLibrary, WatchTarget},
    launcher::Launcher,
    roblox::client::RobloxClient,
    sessions::Sessions,
    vault::Vault,
    win32::{
        browser::open_https,
        process::{PlayerId, PlayerWatch, ProcessState, player_identities},
        utc_now,
        windows::players,
    },
};

const HISTORY_LIMIT: usize = 12;
const FAILURE_WINDOW: Duration = Duration::from_secs(600);
const DELAYS: [u64; 4] = [10, 30, 60, 120];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Watching,
    Scheduled,
    Ready,
    AwaitingPlayer,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Watching,
    Network,
    Crash,
    Kicked,
    Idle,
    UnclearDisconnect,
    NormalExit,
    UnclearExit,
    Ended,
    BrowserOpened,
    BrowserFailed,
    TargetChanged,
    Breaker,
}

#[derive(Clone, Serialize)]
struct HistoryEvent {
    at: String,
    event: Event,
    code: Option<u16>,
}

#[derive(Serialize)]
pub(crate) struct WatchSnapshot {
    id: Uuid,
    pid: u32,
    session_id: String,
    monitoring_process: bool,
    game: String,
    account_name: Option<String>,
    auto_open: bool,
    stage: Stage,
    delay_seconds: Option<u64>,
    log_attached: bool,
    history: Vec<HistoryEvent>,
}

struct Recovery {
    auto_open: bool,
    stage: Stage,
    due: Option<Instant>,
    failures: VecDeque<Instant>,
}

impl Recovery {
    fn new(auto_open: bool) -> Self {
        Self {
            auto_open,
            stage: Stage::Watching,
            due: None,
            failures: VecDeque::new(),
        }
    }

    fn set(&mut self, stage: Stage) {
        self.stage = stage;
        self.due = None;
    }

    fn recover(&mut self, now: Instant) -> bool {
        self.failures
            .retain(|failure| now.duration_since(*failure) < FAILURE_WINDOW);
        if self.failures.len() >= DELAYS.len() {
            self.set(Stage::Paused);
            return false;
        }
        if self.auto_open {
            let wait = DELAYS[self.failures.len()];
            self.stage = Stage::Scheduled;
            self.due = Some(now + Duration::from_secs(wait));
        } else {
            self.set(Stage::Ready);
        }
        self.failures.push_back(now);
        true
    }

    fn due(&self, now: Instant) -> bool {
        self.due.is_some_and(|deadline| now >= deadline)
    }
}

struct Watch {
    id: Uuid,
    player: PlayerId,
    process: Option<PlayerWatch>,
    target: WatchTarget,
    account: Option<(Uuid, String)>,
    log: Option<Tail>,
    log_failed: bool,
    recovery: Recovery,
    history: VecDeque<HistoryEvent>,
}

impl Watch {
    fn event(&mut self, event: Event, code: Option<u16>) {
        if self.history.len() == HISTORY_LIMIT {
            self.history.pop_back();
        }
        self.history.push_front(HistoryEvent {
            at: utc_now(),
            event,
            code,
        });
    }

    fn snapshot(&self, now: Instant) -> WatchSnapshot {
        WatchSnapshot {
            id: self.id,
            pid: self.player.pid,
            session_id: self.player.id(),
            monitoring_process: self.process.is_some(),
            game: self.target.name.clone(),
            account_name: self.account.as_ref().map(|(_, name)| name.clone()),
            auto_open: self.recovery.auto_open,
            stage: self.recovery.stage,
            delay_seconds: self.recovery.due.map(|due| {
                due.saturating_duration_since(now)
                    .as_millis()
                    .div_ceil(1000) as u64
            }),
            log_attached: self.log.is_some(),
            history: self.history.iter().cloned().collect(),
        }
    }

    fn finish(&mut self, stage: Stage, event: Event) {
        self.recovery.set(stage);
        self.log = None;
        self.process = None;
        self.event(event, None);
    }

    fn recover(&mut self, now: Instant, event: Event, code: Option<u16>) {
        self.event(event, code);
        if !self.recovery.recover(now) {
            self.finish(Stage::Paused, Event::Breaker);
        }
    }

    fn signal(&mut self, signal: Signal, now: Instant) {
        match signal {
            Signal::Kicked => self.finish(Stage::Paused, Event::Kicked),
            Signal::Idle => self.finish(Stage::Paused, Event::Idle),
            Signal::Unclear => self.finish(Stage::Paused, Event::UnclearDisconnect),
            Signal::Network(code) if self.recovery.stage == Stage::Watching => {
                self.recover(now, Event::Network, code);
            }
            Signal::Network(_) => {}
        }
    }

    fn sample(&mut self, now: Instant) {
        if let Some(log) = &mut self.log {
            match log.poll() {
                Ok(Some(signal)) => self.signal(signal, now),
                Ok(None) => {}
                Err(_) => {
                    self.log_failed = true;
                    self.log = None;
                }
            }
        }
        let Some(state) = self.process.as_ref().map(PlayerWatch::state) else {
            return;
        };
        match state {
            ProcessState::Running => {}
            ProcessState::Exited(0) => self.finish(Stage::Stopped, Event::NormalExit),
            ProcessState::Exited(code) if is_crash(code) => {
                self.process = None;
                self.log = None;
                if self.recovery.stage == Stage::Watching {
                    self.recover(now, Event::Crash, None);
                }
            }
            ProcessState::Exited(_) | ProcessState::Unknown => {
                self.finish(Stage::Paused, Event::UnclearExit)
            }
        }
    }

    fn open(
        &mut self,
        now: Instant,
        games: &GameLibrary,
        send: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        if !matches!(self.recovery.stage, Stage::Ready | Stage::Scheduled) {
            return Err(AppError::WatchUnavailable);
        }
        // Run one more check before handing off. A clean exit or a restriction
        // could have arrived while the countdown or browser lock was pending.
        self.sample(now);
        if !matches!(self.recovery.stage, Stage::Ready | Stage::Scheduled) {
            return Err(AppError::WatchUnavailable);
        }
        let result = games
            .watch_destination(&self.target)
            .and_then(|url| send(&url));
        match result {
            Ok(()) => self.finish(Stage::AwaitingPlayer, Event::BrowserOpened),
            Err(AppError::WatchTargetChanged) => self.finish(Stage::Paused, Event::TargetChanged),
            Err(_) => self.recover(now, Event::BrowserFailed, None),
        }
        result
    }
}

fn is_crash(code: u32) -> bool {
    // Only known Windows exception exits qualify. Ordinary termination codes,
    // including those from another manager, are ambiguous.
    matches!(
        code,
        0xC000_0005 | 0xC000_001D | 0xC000_008C
            ..=0xC000_0096 | 0xC000_00FD | 0xC000_0374 | 0xC000_0409
    )
}

struct PendingRelaunch {
    watch_id: Uuid,
    account_id: Uuid,
    username: String,
    stale_pid: u32,
    target: WatchTarget,
}

#[derive(Default)]
struct State {
    watches: Vec<Watch>,
    closing: bool,
}

pub(crate) struct Watchdog {
    log_root: PathBuf,
    state: Mutex<State>,
}

impl Watchdog {
    pub fn new(log_root: PathBuf) -> Self {
        Self {
            log_root,
            state: Mutex::new(State::default()),
        }
    }

    pub fn start(
        self: &Arc<Self>,
        games: Arc<AsyncMutex<GameLibrary>>,
        vault: Arc<AsyncMutex<Vault>>,
        roblox: RobloxClient,
        launcher: Arc<Launcher>,
        sessions: Arc<Sessions>,
    ) {
        let watcher = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let Some(watcher) = watcher.upgrade() else {
                    break;
                };
                if !watcher.state.try_lock().is_ok_and(|state| {
                    !state.closing
                        && state
                            .watches
                            .iter()
                            .any(|watch| watch.process.is_some() || watch.recovery.due.is_some())
                }) {
                    continue;
                }
                let games_tick = games.clone();
                let watcher_tick = watcher.clone();
                let pending = tauri::async_runtime::spawn_blocking(move || {
                    watcher_tick.tick(&games_tick)
                })
                .await
                .unwrap_or_default();

                for item in pending {
                    let stale_pid = item.stale_pid;
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        if let Ok(list) = players(false)
                            && let Some(window) = list.into_iter().find(|w| w.pid == stale_pid)
                        {
                            let _ = window.kill();
                        }
                    })
                    .await;

                    let launch_target = {
                        let guard = games.lock().await;
                        guard.watch_launch_target(&item.target)
                    };
                    let launch_target = match launch_target {
                        Ok(target) => target,
                        Err(AppError::WatchTargetChanged) => {
                            watcher.mark_target_changed(item.watch_id);
                            continue;
                        }
                        Err(_) => {
                            watcher.record_relaunch_failure(item.watch_id);
                            continue;
                        }
                    };

                    match launcher
                        .relaunch_one(
                            item.account_id,
                            item.username,
                            launch_target,
                            vault.clone(),
                            roblox.clone(),
                            sessions.clone(),
                        )
                        .await
                    {
                        Ok(Some(new_player)) => {
                            let _ = watcher.rearm(item.watch_id, new_player);
                        }
                        Ok(None) => {}
                        Err(_) => watcher.record_relaunch_failure(item.watch_id),
                    }
                }
            }
        });
    }

    fn tick(&self, games: &AsyncMutex<GameLibrary>) -> Vec<PendingRelaunch> {
        let Ok(mut state) = self.state.lock() else {
            return Vec::new();
        };
        if state.closing {
            return Vec::new();
        }
        let now = Instant::now();
        let mut reserved: Vec<_> = state
            .watches
            .iter()
            .filter_map(|watch| watch.log.as_ref().map(|log| log.path.clone()))
            .collect();
        let live = if state
            .watches
            .iter()
            .any(|watch| watch.process.is_some() && watch.log.is_none() && !watch.log_failed)
        {
            player_identities()
        } else {
            None
        };
        let mut pending = Vec::new();
        for watch in &mut state.watches {
            if watch.process.is_some()
                && watch.log.is_none()
                && !watch.log_failed
                && let Some(live) = live.as_deref()
                && let Some(tail) = associate(&self.log_root, watch.player, live, &reserved)
            {
                reserved.push(tail.path.clone());
                watch.log = Some(tail);
            }
            watch.sample(now);
            if watch.recovery.due(now) {
                if let Some((account_id, username)) = watch.account.clone() {
                    if matches!(watch.recovery.stage, Stage::Ready | Stage::Scheduled) {
                        let stale_pid = watch.player.pid;
                        watch.finish(Stage::AwaitingPlayer, Event::BrowserOpened);
                        pending.push(PendingRelaunch {
                            watch_id: watch.id,
                            account_id,
                            username,
                            stale_pid,
                            target: watch.target.clone(),
                        });
                    }
                } else {
                    let _ = watch.open(now, &games.blocking_lock(), open_https);
                }
            }
        }
        pending
    }

    fn mark_target_changed(&self, id: Uuid) {
        if let Ok(mut state) = self.state.lock()
            && let Some(watch) = state.watches.iter_mut().find(|watch| watch.id == id)
        {
            watch.finish(Stage::Paused, Event::TargetChanged);
        }
    }

    fn record_relaunch_failure(&self, id: Uuid) {
        if let Ok(mut state) = self.state.lock()
            && let Some(watch) = state.watches.iter_mut().find(|watch| watch.id == id)
        {
            watch.recover(Instant::now(), Event::BrowserFailed, None);
        }
    }

    pub fn snapshot(&self) -> Vec<WatchSnapshot> {
        let now = Instant::now();
        self.state
            .lock()
            .map(|state| {
                state
                    .watches
                    .iter()
                    .map(|watch| watch.snapshot(now))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn watch(&self, player: PlayerId, target: WatchTarget, auto_open: bool) -> Result<()> {
        self.insert_watch(player, target, auto_open, None)
    }

    pub fn watch_account(
        &self,
        player: PlayerId,
        target: WatchTarget,
        auto_open: bool,
        account_id: Uuid,
        username: String,
    ) -> Result<()> {
        self.insert_watch(player, target, auto_open, Some((account_id, username)))
    }

    fn insert_watch(
        &self,
        player: PlayerId,
        target: WatchTarget,
        auto_open: bool,
        account: Option<(Uuid, String)>,
    ) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| AppError::WatchUnavailable)?;
        if state.closing {
            return Err(AppError::WatchUnavailable);
        }
        let process = Self::watch_process(&state.watches, player)?;
        let mut watch = Watch {
            id: Uuid::new_v4(),
            player,
            process: Some(process),
            target,
            account,
            log: None,
            log_failed: false,
            recovery: Recovery::new(auto_open),
            history: VecDeque::new(),
        };
        watch.event(Event::Watching, None);
        state.watches.insert(0, watch);
        Ok(())
    }

    fn watch_process(watches: &[Watch], player: PlayerId) -> Result<PlayerWatch> {
        if watches
            .iter()
            .any(|watch| watch.player == player && watch.process.is_some())
        {
            return Err(AppError::WatchDuplicate);
        }
        player.watch().ok_or(AppError::WatchProcess)
    }

    pub fn rearm(&self, id: Uuid, player: PlayerId) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| AppError::WatchUnavailable)?;
        if state.closing {
            return Err(AppError::WatchUnavailable);
        }
        let process = Self::watch_process(&state.watches, player)?;
        let watch = state
            .watches
            .iter_mut()
            .find(|watch| watch.id == id)
            .ok_or(AppError::WatchUnavailable)?;
        if player == watch.player
            || !matches!(
                watch.recovery.stage,
                Stage::AwaitingPlayer | Stage::Ready | Stage::Stopped | Stage::Paused
            )
        {
            return Err(AppError::WatchUnavailable);
        }
        watch.player = player;
        watch.process = Some(process);
        watch.log = None;
        watch.log_failed = false;
        watch.recovery.set(Stage::Watching);
        watch.event(Event::Watching, None);
        Ok(())
    }

    pub fn remove(&self, id: Uuid) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| AppError::WatchUnavailable)?;
        state.watches.retain(|watch| watch.id != id);
        Ok(())
    }

    pub fn open(&self, id: Uuid, games: &AsyncMutex<GameLibrary>) -> Result<()> {
        let mut state = self.state.lock().map_err(|_| AppError::WatchUnavailable)?;
        if state.closing {
            return Err(AppError::WatchUnavailable);
        }
        let watch = state
            .watches
            .iter_mut()
            .find(|watch| watch.id == id)
            .ok_or(AppError::WatchUnavailable)?;
        watch.open(Instant::now(), &games.blocking_lock(), open_https)
    }

    pub fn end_intentionally(&self, player: PlayerId, end: impl FnOnce() -> bool) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if !end() {
            return false;
        }
        for watch in state
            .watches
            .iter_mut()
            .filter(|watch| watch.player == player && watch.process.is_some())
        {
            watch.finish(Stage::Stopped, Event::Ended);
        }
        true
    }

    pub fn shutdown(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closing = true;
            state.watches.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{game_library::InvitationChange, roblox::games::GameMetadata};
    use std::{
        fs::{self, File, OpenOptions},
        io::Write,
    };
    #[test]
    fn uses_backoff_breaker_and_recovers_after_window() {
        let mut retry = Recovery::new(true);
        let start = Instant::now();
        for (index, delay) in DELAYS.into_iter().enumerate() {
            let now = start + Duration::from_secs(index as u64);
            assert!(retry.recover(now));
            assert!(!retry.due(now + Duration::from_secs(delay - 1)));
            assert!(retry.due(now + Duration::from_secs(delay)));
        }
        assert!(!retry.recover(start + Duration::from_secs(4)));
        assert_eq!(retry.stage, Stage::Paused);
        assert!(retry.recover(start + FAILURE_WINDOW + Duration::from_secs(5)));
        assert_eq!(retry.failures.len(), 1);
    }

    #[test]
    fn manual_recovery_never_schedules_and_normal_exits_do_not_qualify_as_crashes() {
        let mut manual = Recovery::new(false);
        assert!(manual.recover(Instant::now()));
        assert_eq!(manual.stage, Stage::Ready);
        assert!(!manual.due(Instant::now() + FAILURE_WINDOW));
        for code in [0, 1, 259, 0xC000_013A] {
            assert!(!is_crash(code));
        }
        assert!(is_crash(0xC000_0005));
    }

    #[test]
    fn log_fault_schedules_only_affected_watch_and_hands_off_the_selected_link_once() {
        let root = std::env::temp_dir().join(format!("rbxdeck-watch-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let games = GameLibrary::new(root.join("config.json"));
        let entries = games
            .save(
                None,
                1818,
                "Fixture",
                GameMetadata::default(),
                InvitationChange::Clear,
            )
            .unwrap();
        let game_id = entries[0].id_for_test();
        let make_watch = |pid| Watch {
            id: Uuid::new_v4(),
            player: PlayerId::fixture(pid, 0),
            process: None,
            target: games.watch_target(game_id).unwrap(),
            account: None,
            log: None,
            log_failed: false,
            recovery: Recovery::new(true),
            history: VecDeque::new(),
        };
        let (mut affected, other) = (make_watch(1), make_watch(2));
        let path = root.join("player.log");
        fs::write(&path, "").unwrap();
        affected.log = Some(Tail::at_end(path.clone(), File::open(&path).unwrap()).unwrap());
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"[FLog::Network] Error Code: 277 synthetic-private-text\n")
            .unwrap();
        let start = Instant::now();
        affected.sample(start);
        assert_eq!(other.recovery.stage, Stage::Watching);
        assert!(!affected.recovery.due(start + Duration::from_secs(9)));
        assert!(affected.recovery.due(start + Duration::from_secs(10)));
        affected
            .open(start + Duration::from_secs(10), &games, |url| {
                assert_eq!(url, "https://www.roblox.com/games/1818");
                Ok(())
            })
            .unwrap();
        assert_eq!(affected.recovery.stage, Stage::AwaitingPlayer);
        assert!(
            affected
                .open(Instant::now(), &games, |_| panic!("Must not open twice"))
                .is_err()
        );
        assert!(
            !serde_json::to_string(&affected.snapshot(start))
                .unwrap()
                .contains("synthetic-private-text")
        );
        games
            .save(
                Some(game_id),
                42,
                "Changed",
                GameMetadata::default(),
                InvitationChange::Clear,
            )
            .unwrap();
        assert!(matches!(
            games.watch_destination(&affected.target),
            Err(AppError::WatchTargetChanged)
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
