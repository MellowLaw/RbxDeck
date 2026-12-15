use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    error::{AppError, Result},
    win32::{clicker as win_clicker, windows::players},
};

const MIN_INTERVAL_MS: u64 = 150;
const MAX_INTERVAL_MS: u64 = 600_000;
const MOUSE_MOVE_THRESHOLD_PX: i32 = 30;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub(crate) struct ClickTarget {
    pub enabled: bool,
    pub x: f64,
    pub y: f64,
}

impl Default for ClickTarget {
    fn default() -> Self {
        Self {
            enabled: false,
            x: 0.5,
            y: 0.5,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ClickerStatusDto {
    pub running: bool,
    pub interval_ms: u64,
    pub pause_on_mouse_move: bool,
    pub targets: HashMap<String, ClickTarget>,
    pub last_note: Option<String>,
}

struct ClickerState {
    interval_ms: u64,
    pause_on_mouse_move: bool,
    targets: HashMap<String, ClickTarget>,
    last_expected_cursor: Option<(i32, i32)>,
    last_note: Option<String>,
}

pub(crate) struct Clicker {
    running: Arc<AtomicBool>,
    state: Arc<Mutex<ClickerState>>,
}

impl Clicker {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(ClickerState {
                interval_ms: 500,
                pause_on_mouse_move: true,
                targets: HashMap::new(),
                last_expected_cursor: None,
                last_note: None,
            })),
        }
    }

    pub fn status(&self) -> Result<ClickerStatusDto> {
        let state = self.state.lock().map_err(|_| AppError::SessionScan)?;
        Ok(ClickerStatusDto {
            running: self.running.load(Ordering::SeqCst),
            interval_ms: state.interval_ms,
            pause_on_mouse_move: state.pause_on_mouse_move,
            targets: state.targets.clone(),
            last_note: state.last_note.clone(),
        })
    }

    pub fn configure(
        &self,
        interval_ms: u64,
        pause_on_mouse_move: bool,
    ) -> Result<ClickerStatusDto> {
        if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&interval_ms) {
            return Err(AppError::OptimizerRange);
        }
        {
            let mut state = self.state.lock().map_err(|_| AppError::SessionScan)?;
            state.interval_ms = interval_ms;
            state.pause_on_mouse_move = pause_on_mouse_move;
        }
        self.status()
    }

    pub fn set_target(
        &self,
        id: String,
        enabled: bool,
        x: f64,
        y: f64,
    ) -> Result<ClickerStatusDto> {
        let target = ClickTarget {
            enabled,
            x: x.clamp(0.02, 0.98),
            y: y.clamp(0.02, 0.98),
        };
        {
            let mut state = self.state.lock().map_err(|_| AppError::SessionScan)?;
            state.targets.insert(id, target);
        }
        self.status()
    }

    pub fn apply_all(&self, x: f64, y: f64, enable_all: bool) -> Result<ClickerStatusDto> {
        let windows = players(false)?;
        let rx = x.clamp(0.02, 0.98);
        let ry = y.clamp(0.02, 0.98);
        {
            let mut state = self.state.lock().map_err(|_| AppError::SessionScan)?;
            for window in windows {
                let id = window.id();
                let entry = state.targets.entry(id).or_default();
                entry.x = rx;
                entry.y = ry;
                if enable_all {
                    entry.enabled = true;
                }
            }
        }
        self.status()
    }

    pub fn toggle(&self) -> Result<ClickerStatusDto> {
        let was_running = self.running.load(Ordering::SeqCst);
        if was_running {
            self.stop(None);
        } else {
            if let Ok(mut state) = self.state.lock() {
                state.last_expected_cursor = None;
                state.last_note = None;
            }
            self.running.store(true, Ordering::SeqCst);
        }
        self.status()
    }

    pub fn stop(&self, note: Option<String>) {
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut state) = self.state.lock() {
            state.last_expected_cursor = None;
            state.last_note = note;
        }
    }

    pub fn start_loop(self: &Arc<Self>) {
        let clicker = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            while let Some(clicker) = clicker.upgrade() {
                if !clicker.running.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    continue;
                }

                let (interval_ms, pause_on_move, targets) = {
                    let Ok(state) = clicker.state.lock() else {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    };
                    (
                        state.interval_ms,
                        state.pause_on_mouse_move,
                        state.targets.clone(),
                    )
                };

                let enabled_ids: Vec<(String, ClickTarget)> = targets
                    .into_iter()
                    .filter(|(_, target)| target.enabled)
                    .collect();

                if enabled_ids.is_empty() {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }

                let live_order: Vec<(String, ClickTarget)> =
                    tauri::async_runtime::spawn_blocking(move || {
                        let Ok(mut list) = players(false) else {
                            return Vec::new();
                        };
                        list.sort_by_key(|w| w.pid);
                        list.into_iter()
                            .filter(|w| !w.minimized)
                            .filter_map(|w| {
                                let id = w.id();
                                enabled_ids
                                    .iter()
                                    .find(|(tid, _)| tid == &id)
                                    .map(|(_, t)| (id, *t))
                            })
                            .collect()
                    })
                    .await
                    .unwrap_or_default();

                if live_order.is_empty() {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    continue;
                }

                for (id, target) in live_order {
                    if !clicker.running.load(Ordering::SeqCst) {
                        break;
                    }

                    if pause_on_move {
                        let expected = clicker
                            .state
                            .lock()
                            .ok()
                            .and_then(|s| s.last_expected_cursor);
                        if let Some((ex, ey)) = expected {
                            let moved = tauri::async_runtime::spawn_blocking(win_clicker::cursor_pos)
                                .await
                                .ok()
                                .flatten()
                                .is_some_and(|(cx, cy)| {
                                    (cx - ex).abs() > MOUSE_MOVE_THRESHOLD_PX
                                        || (cy - ey).abs() > MOUSE_MOVE_THRESHOLD_PX
                                });
                            if moved {
                                clicker.stop(Some("Paused (mouse moved)".into()));
                                break;
                            }
                        }
                    }

                    let clicked = tauri::async_runtime::spawn_blocking(move || {
                        let window = players(false)
                            .ok()?
                            .into_iter()
                            .find(|w| w.id() == id)?;
                        window.click_at(target.x, target.y)
                    })
                    .await
                    .ok()
                    .flatten();

                    if let Some(pos) = clicked
                        && let Ok(mut state) = clicker.state.lock()
                    {
                        state.last_expected_cursor = Some(pos);
                    }

                    if sleep_until_stopped(Duration::from_millis(interval_ms), &clicker.running).await
                    {
                        break;
                    }
                }
            }
        });
    }
}

async fn sleep_until_stopped(duration: Duration, running: &AtomicBool) -> bool {
    let step = Duration::from_millis(50);
    let mut elapsed = Duration::ZERO;
    while elapsed < duration {
        if !running.load(Ordering::SeqCst) {
            return true;
        }
        let remaining = duration.saturating_sub(elapsed);
        tokio::time::sleep(remaining.min(step)).await;
        elapsed += step;
    }
    !running.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_interval_bounds_and_clamps_target() {
        let clicker = Clicker::new();
        assert!(clicker.configure(149, true).is_err());
        assert!(clicker.configure(600_001, true).is_err());
        let cfg = clicker.configure(250, false).unwrap();
        assert_eq!(cfg.interval_ms, 250);
        assert!(!cfg.pause_on_mouse_move);

        let updated = clicker.set_target("1:1".into(), true, -0.5, 1.5).unwrap();
        let target = updated.targets.get("1:1").unwrap();
        assert!(target.enabled);
        assert_eq!(target.x, 0.02);
        assert_eq!(target.y, 0.98);
    }
}
