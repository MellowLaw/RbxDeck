use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use ::windows::Win32::{
    Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
            UnregisterHotKey,
        },
        WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
            WM_QUIT,
        },
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    error::{AppError, Result},
    storage::replace_file,
};

const WM_RELOAD_HOTKEYS: u32 = WM_APP + 1;

#[derive(Clone, Copy)]
pub(crate) enum HotkeyAction {
    Toggle,
    Tile,
    Kill,
    ToggleClicker,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HotkeyBindings {
    pub toggle: String,
    pub tile: String,
    pub clicker: String,
    pub kill: String,
}

impl Default for HotkeyBindings {
    fn default() -> Self {
        Self {
            toggle: "Ctrl+Alt+M".into(),
            tile: "Ctrl+Alt+L".into(),
            clicker: "Ctrl+Alt+P".into(),
            kill: "Ctrl+Alt+X".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct HotkeyStatus {
    pub toggle_binding: String,
    pub toggle_ok: bool,
    pub toggle_conflict: bool,
    pub tile_binding: String,
    pub tile_ok: bool,
    pub clicker_binding: String,
    pub clicker_ok: bool,
    pub kill_binding: String,
    pub kill_ok: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct HotkeySnapshot {
    pub bindings: HotkeyBindings,
    pub status: HotkeyStatus,
}

struct PendingReload {
    bindings: HotkeyBindings,
    reply: mpsc::SyncSender<HotkeyStatus>,
}

pub(crate) struct Hotkeys {
    path: PathBuf,
    thread_id: Option<u32>,
    bindings: Mutex<HotkeyBindings>,
    status: Mutex<HotkeyStatus>,
    reload_slot: Arc<Mutex<Option<PendingReload>>>,
}

impl Hotkeys {
    pub fn start(path: PathBuf, handle: impl Fn(HotkeyAction) + Send + 'static) -> Self {
        let initial = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<HotkeyBindings>(&bytes).ok())
            .and_then(|b| validate_bindings(b).ok())
            .unwrap_or_default();

        let reload_slot: Arc<Mutex<Option<PendingReload>>> = Arc::new(Mutex::new(None));
        let worker_reload = reload_slot.clone();
        let initial_for_worker = initial.clone();
        let (ready, started) = mpsc::sync_channel(1);

        let worker = thread::Builder::new()
            .name("rbxdeck-hotkeys".into())
            .spawn(move || {
                let mut message = MSG::default();
                // SAFETY: Initializes this worker thread's own Win32 message queue.
                let tid = unsafe {
                    let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                    GetCurrentThreadId()
                };
                let mut active = register_all(&initial_for_worker);
                if ready.send((tid, active.status.clone())).is_ok() {
                    // SAFETY: Reads messages from this thread's own queue.
                    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                        match message.message {
                            WM_HOTKEY => match message.wParam.0 {
                                1 if active.status.toggle_ok => handle(HotkeyAction::Toggle),
                                2 if active.status.tile_ok => handle(HotkeyAction::Tile),
                                3 if active.status.kill_ok => handle(HotkeyAction::Kill),
                                4 if active.status.clicker_ok => {
                                    handle(HotkeyAction::ToggleClicker)
                                }
                                _ => {}
                            },
                            WM_RELOAD_HOTKEYS => {
                                let pending =
                                    worker_reload.lock().ok().and_then(|mut slot| slot.take());
                                if let Some(req) = pending {
                                    unregister_all(&active);
                                    active = register_all(&req.bindings);
                                    let _ = req.reply.send(active.status.clone());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                unregister_all(&active);
            });

        let boot = worker
            .ok()
            .and_then(|_| started.recv_timeout(Duration::from_secs(1)).ok());
        Self {
            path,
            thread_id: boot.as_ref().map(|(id, _)| *id),
            bindings: Mutex::new(initial),
            status: Mutex::new(boot.map_or_else(HotkeyStatus::default, |(_, s)| s)),
            reload_slot,
        }
    }

    pub fn status(&self) -> HotkeyStatus {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn snapshot(&self) -> HotkeySnapshot {
        HotkeySnapshot {
            bindings: self
                .bindings
                .lock()
                .map(|b| b.clone())
                .unwrap_or_default(),
            status: self.status(),
        }
    }

    pub fn update(&self, next: HotkeyBindings) -> Result<HotkeySnapshot> {
        let normalized = validate_bindings(next)?;
        let bytes =
            serde_json::to_vec_pretty(&normalized).map_err(|_| AppError::OptimizerSettings)?;
        replace_file(&self.path, &bytes).map_err(|_| AppError::OptimizerSettings)?;

        if let Some(tid) = self.thread_id {
            let (tx, rx) = mpsc::sync_channel(1);
            if let Ok(mut slot) = self.reload_slot.lock() {
                *slot = Some(PendingReload {
                    bindings: normalized.clone(),
                    reply: tx,
                });
            }
            // SAFETY: The worker thread ID was reported after creating its message queue.
            let _ = unsafe { PostThreadMessageW(tid, WM_RELOAD_HOTKEYS, WPARAM(0), LPARAM(0)) };
            if let Ok(new_status) = rx.recv_timeout(Duration::from_secs(2))
                && let Ok(mut status) = self.status.lock()
            {
                *status = new_status;
            }
        }

        if let Ok(mut b) = self.bindings.lock() {
            *b = normalized;
        }
        Ok(self.snapshot())
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        if let Some(id) = self.thread_id {
            // SAFETY: The worker reported its thread ID after creating the message queue.
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

struct ActiveRegistrations {
    status: HotkeyStatus,
}

fn unregister_all(active: &ActiveRegistrations) {
    // SAFETY: Only unregisters hotkey IDs registered on this same worker thread.
    unsafe {
        for (id, ok) in [
            (1, active.status.toggle_ok),
            (2, active.status.tile_ok),
            (3, active.status.kill_ok),
            (4, active.status.clicker_ok),
        ] {
            if ok {
                let _ = UnregisterHotKey(None, id);
            }
        }
    }
}

fn register_all(bindings: &HotkeyBindings) -> ActiveRegistrations {
    let (toggle_binding, toggle_ok, toggle_conflict) = register_toggle(&bindings.toggle);
    let (tile_binding, tile_ok) = register_one(2, &bindings.tile);
    let (kill_binding, kill_ok) = register_one(3, &bindings.kill);
    let (clicker_binding, clicker_ok) = register_one(4, &bindings.clicker);
    ActiveRegistrations {
        status: HotkeyStatus {
            toggle_binding,
            toggle_ok,
            toggle_conflict,
            tile_binding,
            tile_ok,
            clicker_binding,
            clicker_ok,
            kill_binding,
            kill_ok,
        },
    }
}

fn register_toggle(spec: &str) -> (String, bool, bool) {
    let Some((mods, vk, canonical)) = parse_hotkey(spec) else {
        return (spec.to_owned(), false, false);
    };
    // SAFETY: Registers hotkey ID 1 on this worker thread.
    let primary = unsafe { RegisterHotKey(None, 1, mods | MOD_NOREPEAT, vk) };
    if primary.is_ok() {
        return (canonical, true, false);
    }
    let conflict = primary
        .is_err_and(|error| error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult());
    if conflict && canonical == "Ctrl+Alt+M" {
        // SAFETY: Fallback registration on the same thread when default Ctrl+Alt+M is taken.
        if unsafe {
            RegisterHotKey(
                None,
                1,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(b'M'),
            )
        }
        .is_ok()
        {
            return ("Ctrl+Alt+Shift+M".into(), true, true);
        }
    }
    (canonical, false, conflict)
}

fn register_one(id: i32, spec: &str) -> (String, bool) {
    let Some((mods, vk, canonical)) = parse_hotkey(spec) else {
        return (spec.to_owned(), false);
    };
    // SAFETY: Registers a validated hotkey ID on this worker thread.
    let ok = unsafe { RegisterHotKey(None, id, mods | MOD_NOREPEAT, vk) }.is_ok();
    (canonical, ok)
}

pub(crate) fn validate_bindings(bindings: HotkeyBindings) -> Result<HotkeyBindings> {
    let (_, _, toggle) = parse_hotkey(&bindings.toggle).ok_or(AppError::OptimizerRange)?;
    let (_, _, tile) = parse_hotkey(&bindings.tile).ok_or(AppError::OptimizerRange)?;
    let (_, _, clicker) = parse_hotkey(&bindings.clicker).ok_or(AppError::OptimizerRange)?;
    let (_, _, kill) = parse_hotkey(&bindings.kill).ok_or(AppError::OptimizerRange)?;
    let all = [&toggle, &tile, &clicker, &kill];
    for i in 0..all.len() {
        for j in (i + 1)..all.len() {
            if all[i] == all[j] {
                return Err(AppError::OptimizerRange);
            }
        }
    }
    Ok(HotkeyBindings {
        toggle,
        tile,
        clicker,
        kill,
    })
}

pub(crate) fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32, String)> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key: Option<(u32, String)> = None;

    for raw in spec.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            return None;
        }
        let upper = token.to_ascii_uppercase();
        match upper.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" => alt = true,
            "SHIFT" => shift = true,
            _ => {
                if key.is_some() {
                    return None;
                }
                if upper.len() == 1 {
                    let b = upper.as_bytes()[0];
                    if b.is_ascii_uppercase() || b.is_ascii_digit() {
                        key = Some((u32::from(b), upper));
                        continue;
                    }
                }
                if let Some(num) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
                    && (1..=12).contains(&num)
                {
                    key = Some((0x6F + num, format!("F{num}")));
                    continue;
                }
                return None;
            }
        }
    }

    let (vk, key_label) = key?;
    let is_fn_key = (0x70..=0x7B).contains(&vk);
    if !is_fn_key && !ctrl && !alt && !shift {
        return None;
    }

    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut parts = Vec::new();
    if ctrl {
        mods |= MOD_CONTROL;
        parts.push("Ctrl");
    }
    if alt {
        mods |= MOD_ALT;
        parts.push("Alt");
    }
    if shift {
        mods |= MOD_SHIFT;
        parts.push("Shift");
    }
    parts.push(&key_label);
    Some((mods, vk, parts.join("+")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_hotkeys_and_rejects_invalid_or_duplicates() {
        assert_eq!(parse_hotkey("ctrl+shift+h").unwrap().2, "Ctrl+Shift+H");
        assert_eq!(parse_hotkey("f9").unwrap().2, "F9");
        assert_eq!(parse_hotkey("Alt+F8").unwrap().2, "Alt+F8");
        assert!(parse_hotkey("M").is_none());
        assert!(parse_hotkey("Ctrl+").is_none());
        assert!(parse_hotkey("Ctrl+F13").is_none());

        let dup = HotkeyBindings {
            toggle: "Ctrl+Alt+M".into(),
            tile: "ctrl+alt+m".into(),
            clicker: "Ctrl+Alt+P".into(),
            kill: "Ctrl+Alt+X".into(),
        };
        assert!(validate_bindings(dup).is_err());
    }
}
