use std::collections::{HashMap, HashSet};

use windows::{
    Win32::{
        Media::Audio::{
            DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
            ISimpleAudioVolume, MMDeviceEnumerator, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
    },
    core::Interface,
};

use super::process::PlayerId;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Balances the successful initialization on this same thread.
        unsafe { CoUninitialize() };
    }
}

#[derive(Default)]
pub(crate) struct AudioState {
    muted: HashMap<String, PlayerId>,
}

impl AudioState {
    pub fn refresh(&mut self, players: &HashMap<u32, PlayerId>) -> bool {
        self.muted.retain(|_, player| player.is_current());
        visit(players, |id, player, volume| {
            if self.muted.contains_key(&id) {
                return;
            }
            // SAFETY: The volume interface belongs to a verified live Player audio session.
            let changed = unsafe {
                volume.GetMute().is_ok_and(|muted| !muted.as_bool())
                    && volume.SetMute(true, std::ptr::null()).is_ok()
            };
            if changed {
                self.muted.insert(id, player);
            }
        })
    }

    pub fn restore(&mut self) -> bool {
        self.muted.retain(|_, player| player.is_current());
        if self.muted.is_empty() {
            return true;
        }
        let players = self
            .muted
            .values()
            .map(|player| (player.pid, *player))
            .collect();
        visit(&players, |id, _, volume| {
            // SAFETY: The session interface is live. Only changes previously made here are restored.
            if self.muted.contains_key(&id)
                && unsafe {
                    volume.GetMute().is_ok_and(|muted| {
                        !muted.as_bool() || volume.SetMute(false, std::ptr::null()).is_ok()
                    })
                }
            {
                self.muted.remove(&id);
            }
        });
        self.muted.is_empty()
    }

    pub fn count(&self) -> usize {
        self.muted.len()
    }
}

pub(crate) fn set_pid_mute(player: PlayerId, muted: bool) -> bool {
    let mut players = HashMap::new();
    players.insert(player.pid, player);
    let mut updated = false;
    visit(&players, |_, _, volume| {
        // SAFETY: The volume interface belongs to a verified live Roblox Player audio session.
        if unsafe { volume.SetMute(muted, std::ptr::null()) }.is_ok() {
            updated = true;
        }
    });
    updated
}

pub(crate) fn read_muted_pids(players: &HashMap<u32, PlayerId>) -> HashSet<u32> {
    let mut muted = HashSet::new();
    visit(players, |_, player, volume| {
        // SAFETY: The volume interface belongs to a verified live Roblox Player audio session.
        if unsafe { volume.GetMute() }.is_ok_and(|value| value.as_bool()) {
            muted.insert(player.pid);
        }
    });
    muted
}

fn visit(
    players: &HashMap<u32, PlayerId>,
    mut visit: impl FnMut(String, PlayerId, ISimpleAudioVolume),
) -> bool {
    if players.is_empty() {
        return true;
    }
    // SAFETY: COM is initialized on the current worker. All interfaces drop before the guard.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .is_err()
    {
        return false;
    }
    let _apartment = Apartment;
    // SAFETY: All operations use live COM interfaces, and each task-allocated string is freed.
    unsafe {
        let Ok(devices) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(ends) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return false;
        };
        let Ok(count) = ends.GetCount() else {
            return false;
        };
        for index in 0..count {
            let Ok(device) = ends.Item(index) else {
                continue;
            };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            let Ok(session_count) = sessions.GetCount() else {
                continue;
            };
            for index in 0..session_count {
                let Ok(session) = sessions.GetSession(index) else {
                    continue;
                };
                let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let mut pid = 0;
                // S_OK means a single process owns the session. The COM wrapper also
                // accepts success statuses for shared sessions, which must stay untouched.
                if (control.vtable().GetProcessId)(control.as_raw(), &mut pid).0 != 0 {
                    continue;
                }
                let Some(player) = players
                    .get(&pid)
                    .copied()
                    .filter(|player| player.is_current())
                else {
                    continue;
                };
                let Ok(volume) = session.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                let Ok(raw) = control.GetSessionInstanceIdentifier() else {
                    continue;
                };
                if raw.is_null() {
                    continue;
                }
                let id = raw.to_string();
                CoTaskMemFree(Some(raw.0.cast()));
                if let Ok(id) = id {
                    visit(id, player, volume);
                }
            }
        }
    }
    true
}
