//! Unlocks Roblox's single-instance guard without touching a running client.
//!
//! `RobloxPlayerBeta.exe` publishes the named event
//! `\Sessions\<n>\BaseNamedObjects\ROBLOX_singletonEvent`. While any process
//! holds a handle to that object, a newly started client signals the existing
//! instance and exits. The object only lives as long as somebody holds it, so
//! removing the handle *inside* the running client makes the name disappear
//! from the namespace: the open client keeps running normally and the next
//! client starts instead of deferring to it.
//!
//! Nothing is written to, read from, or injected into the Roblox process. The
//! only operations are `OpenEventW` on the name, a read-only handle-table
//! snapshot (`NtQuerySystemInformation`), and `DuplicateHandle` with
//! `DUPLICATE_CLOSE_SOURCE` to drop the event handle that the client holds.
//!
//! Guards that keep the sweep narrow:
//! - a process is only touched if its executable is `RobloxPlayerBeta.exe`
//!   (verified through `QueryFullProcessImageNameW`);
//! - the handle must belong to the object our own `OpenEventW` probe resolved
//!   to, or - on builds that hide object addresses - carry the exact event
//!   name at a namespace boundary;
//! - `NtQueryObject` is only called on handles whose type index is the probe's
//!   Event type index, because asking for the name of a pipe handle can block;
//! - a client younger than [`GRACE`] is left alone (it may still be creating
//!   its instance guard), and every failure degrades to "nothing to close".

use std::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::{LazyLock, Mutex},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, ERROR_FILE_NOT_FOUND,
            ERROR_INVALID_HANDLE, GetLastError, HANDLE,
        },
        System::{
            SystemInformation::GetSystemTimeAsFileTime,
            Threading::{EVENT_MODIFY_STATE, GetCurrentProcess, OpenEventW, PROCESS_DUP_HANDLE},
        },
    },
    core::PCWSTR,
};

const SINGLETON_EVENT: &str = "ROBLOX_singletonEvent";

/// `SystemExtendedHandleInformation`.
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 0x40;
/// `ObjectNameInformation`.
const OBJECT_NAME_INFORMATION: u32 = 1;
/// `STATUS_INFO_LENGTH_MISMATCH`.
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

const SNAPSHOT_START_BYTES: usize = 1 << 20;
/// A handle table above this size is not worth allocating for one launch.
const SNAPSHOT_MAX_BYTES: usize = 256 << 20;

/// A freshly started client may still be setting up its guard.
const GRACE: Duration = Duration::from_secs(4);

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        info: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    fn NtQueryObject(
        handle: HANDLE,
        class: u32,
        info: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
}

/// `SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX`. Field order and padding must match the
/// kernel layout exactly because the snapshot is reinterpreted byte for byte.
#[repr(C)]
#[derive(Clone, Copy)]
struct HandleEntry {
    object: usize,
    process_id: usize,
    handle: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClearReport {
    /// Handles dropped, each one a client that stopped holding the name.
    pub cleared: usize,
    /// Clients that could not be opened (typically running elevated).
    pub blocked: usize,
}

/// Drops every `ROBLOX_singletonEvent` handle held by a Roblox client so the
/// next `roblox-player:` launch starts a new instance.
pub(crate) fn clear() -> ClearReport {
    static SERIAL: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
    let _one_at_a_time = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let wait = young_client_wait();
    if !wait.is_zero() {
        thread::sleep(wait);
    }
    clear_locked()
}

fn clear_locked() -> ClearReport {
    // The executable name was already filtered, so every pid here is a Roblox
    // client. Using pids instead of full identities keeps one unreadable
    // client from hiding all the others.
    let players = super::process::player_pids().unwrap_or_default();
    let name: Vec<u16> = SINGLETON_EVENT.encode_utf16().chain([0]).collect();

    // SAFETY: The name is NUL-terminated and lives for the duration of the call.
    let probe = match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => handle,
        Err(_) => {
            // SAFETY: Reads the per-thread error left by the failed OpenEventW call.
            let code = unsafe { GetLastError() };
            let blocked = if code == ERROR_FILE_NOT_FOUND
                || code == ERROR_INVALID_HANDLE
                || players.is_empty()
            {
                0
            } else {
                1
            };
            return ClearReport {
                cleared: 0,
                blocked,
            };
        }
    };

    let me = std::process::id() as usize;
    let probe_value = probe.0 as usize;
    let entries = snapshot();
    let anchor = entries
        .iter()
        .find(|entry| entry.process_id == me && entry.handle == probe_value);
    let Some(anchor) = anchor else {
        // SAFETY: The probe handle was opened above and is closed exactly once here.
        let _ = unsafe { CloseHandle(probe) };
        return ClearReport::default();
    };

    let by_object = anchor.object != 0;
    let targets: Vec<(u32, usize)> = entries
        .iter()
        .filter(|entry| entry.process_id != me)
        .filter(|entry| {
            if by_object {
                entry.object == anchor.object
            } else {
                entry.object_type_index == anchor.object_type_index
            }
        })
        .map(|entry| (entry.process_id as u32, entry.handle))
        .collect();

    // SAFETY: The probe handle is owned by this function and closed exactly once.
    let _ = unsafe { CloseHandle(probe) };

    if targets.is_empty() {
        return ClearReport::default();
    }

    let mut report = ClearReport::default();
    for pid in &players {
        let pid = *pid;
        let handles: Vec<usize> = targets
            .iter()
            .filter(|(owner, _)| *owner == pid)
            .map(|(_, handle)| *handle)
            .collect();
        if handles.is_empty() {
            continue;
        }
        let Some(process) = super::windows::Process::open(pid, PROCESS_DUP_HANDLE) else {
            report.blocked += 1;
            continue;
        };
        for handle in handles {
            if (by_object || named_event_in(&process, handle)) && close_in(&process, handle) {
                report.cleared += 1;
            }
        }
    }
    report
}

/// `DuplicateHandle` with `DUPLICATE_CLOSE_SOURCE`: drops the handle inside the
/// client process while leaving the process itself untouched.
fn close_in(process: &super::windows::Process, handle: usize) -> bool {
    let mut sink = HANDLE(ptr::null_mut());
    // SAFETY: Both handles were produced by the OS and are valid for this call;
    // the duplicate is closed immediately so it cannot leak.
    let closed = unsafe {
        windows::Win32::Foundation::DuplicateHandle(
            process.0,
            HANDLE(handle as *mut c_void),
            GetCurrentProcess(),
            &mut sink,
            0,
            false,
            DUPLICATE_CLOSE_SOURCE,
        )
    }
    .is_ok();
    if !sink.0.is_null() {
        // SAFETY: The duplicate handle was just created by DuplicateHandle.
        let _ = unsafe { CloseHandle(sink) };
    }
    closed
}

/// Reads the object name behind a handle of a *verified* Roblox client without
/// closing anything. Used only when the snapshot hides object addresses.
fn named_event_in(process: &super::windows::Process, handle: usize) -> bool {
    let mut probe = HANDLE(ptr::null_mut());
    // SAFETY: The source handle belongs to the opened process and the duplicate
    // is closed below.
    let duplicated = unsafe {
        windows::Win32::Foundation::DuplicateHandle(
            process.0,
            HANDLE(handle as *mut c_void),
            GetCurrentProcess(),
            &mut probe,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }
    .is_ok();
    if !duplicated {
        return false;
    }
    let name = object_name(probe);
    // SAFETY: The duplicate handle was created above and is closed exactly once.
    let _ = unsafe { CloseHandle(probe) };
    name.is_some_and(|name| matches_singleton_name(&name))
}

/// Name of a **local** handle, or `None` on any failure or unnamed object.
fn object_name(handle: HANDLE) -> Option<String> {
    let mut buffer = vec![0u64; 512];
    let capacity = buffer.len() * 8;
    let mut needed = 0u32;
    // SAFETY: The buffer is writable for `capacity` bytes and the handle is live.
    let status = unsafe {
        NtQueryObject(
            handle,
            OBJECT_NAME_INFORMATION,
            buffer.as_mut_ptr().cast(),
            capacity as u32,
            &mut needed,
        )
    };
    if status != 0 {
        return None;
    }
    // OBJECT_NAME_INFORMATION is a UNICODE_STRING { u16 Length; u16 MaximumLength;
    // padding; *const u16 Buffer } followed by the characters in the same buffer.
    let base = buffer.as_ptr() as *const u8;
    // SAFETY: The kernel filled the header of the buffer we passed; both reads are
    // unaligned because the struct starts at an 8-byte offset inside a u64 buffer.
    let (length, text) = unsafe {
        (
            ptr::read_unaligned(base as *const u16),
            ptr::read_unaligned(base.add(size_of::<usize>()) as *const *const u16),
        )
    };
    let chars = length as usize / 2;
    if text.is_null() || chars == 0 || chars > capacity / 2 {
        return None;
    }
    // SAFETY: The kernel wrote `length` bytes of text at the reported pointer.
    let slice = unsafe { std::slice::from_raw_parts(text, chars) };
    Some(String::from_utf16_lossy(slice))
}

/// The name has to end with the event name on a namespace boundary, so
/// `NOT_ROBLOX_singletonEvent` or `ROBLOX_singletonEventX` never match.
fn matches_singleton_name(name: &str) -> bool {
    matches_event_name(name, SINGLETON_EVENT)
}

fn matches_event_name(name: &str, suffix: &str) -> bool {
    if suffix.is_empty() || name.len() < suffix.len() {
        return false;
    }
    let split = name.len() - suffix.len();
    if !name.is_char_boundary(split) || !name[split..].eq_ignore_ascii_case(suffix) {
        return false;
    }
    matches!(name[..split].chars().next_back(), None | Some('\\'))
}

/// How long to wait for the youngest client to leave the startup window.
fn young_client_wait() -> Duration {
    let Some(players) = super::process::player_identities() else {
        return Duration::ZERO;
    };
    let Some(now) = filetime_now() else {
        return Duration::ZERO;
    };
    players
        .iter()
        .filter_map(|player| {
            let age = now
                .checked_sub(player.started)
                .map(|ticks| Duration::from_millis(ticks / 10_000))
                .unwrap_or_default();
            GRACE.checked_sub(age)
        })
        .max()
        .unwrap_or_default()
}

fn filetime_now() -> Option<u64> {
    // SAFETY: The function has no inputs and returns the current time by value.
    let time = unsafe { GetSystemTimeAsFileTime() };
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (ticks != 0).then_some(ticks)
}

/// Read-only snapshot of every handle in the session.
fn snapshot() -> Vec<HandleEntry> {
    let mut bytes = SNAPSHOT_START_BYTES;
    for _ in 0..8 {
        let words = bytes / 8 + 2;
        let mut buffer = vec![0u64; words];
        let capacity = buffer.len() * 8;
        let mut needed = 0u32;
        // SAFETY: The buffer is writable for `capacity` bytes; the call only reads
        // kernel state and writes into the buffer and `needed`.
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buffer.as_mut_ptr().cast(),
                capacity as u32,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            match next_snapshot_size(needed as usize, capacity) {
                Some(grown) => {
                    bytes = grown;
                    continue;
                }
                None => return Vec::new(),
            }
        }
        if status != 0 {
            return Vec::new();
        }
        return parse_snapshot(&buffer, capacity);
    }
    Vec::new()
}

fn next_snapshot_size(needed: usize, capacity: usize) -> Option<usize> {
    let grown = if needed > capacity {
        needed.saturating_add(needed / 8)
    } else {
        capacity.saturating_mul(2)
    };
    (grown > capacity && grown <= SNAPSHOT_MAX_BYTES).then_some(grown)
}

fn parse_snapshot(buffer: &[u64], bytes: usize) -> Vec<HandleEntry> {
    let header = size_of::<usize>() * 2;
    let entry = size_of::<HandleEntry>();
    if bytes < header + entry {
        return Vec::new();
    }
    let base = buffer.as_ptr() as *const u8;
    // SAFETY: `base` points at the buffer the kernel just filled; the declared
    // count is clamped to what actually fits in that buffer.
    let declared = unsafe { ptr::read_unaligned(base as *const usize) };
    let count = declared.min((bytes - header) / entry);
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        // SAFETY: Each entry lies inside the buffer because `count` is clamped.
        entries.push(unsafe {
            ptr::read_unaligned(base.add(header + index * entry) as *const HandleEntry)
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_names_match_only_on_a_namespace_boundary() {
        assert!(matches_event_name(
            r"\Sessions\1\BaseNamedObjects\ROBLOX_singletonEvent",
            SINGLETON_EVENT
        ));
        assert!(matches_event_name(
            r"\Sessions\1\BaseNamedObjects\roblox_singletonevent",
            SINGLETON_EVENT
        ));
        assert!(matches_event_name(SINGLETON_EVENT, SINGLETON_EVENT));
        for name in [
            "",
            r"\Sessions\1\BaseNamedObjects\ROBLOX_singletonMutex",
            r"\Sessions\1\BaseNamedObjects\ROBLOX_singletonEventX",
            r"\Sessions\1\BaseNamedObjects\NOT_ROBLOX_singletonEvent",
            r"\Sessions\1\BaseNamedObjects\ROBLOX_singletonEvent\child",
            "singletonEvent",
        ] {
            assert!(!matches_event_name(name, SINGLETON_EVENT), "{name}");
        }
        assert!(!matches_event_name("", ""));
    }

    #[test]
    fn snapshot_grows_to_the_requested_size_and_stops_at_the_ceiling() {
        let megabyte = 1024 * 1024;
        assert_eq!(
            next_snapshot_size(38 * megabyte, 32 * megabyte),
            Some(38 * megabyte + 38 * megabyte / 8)
        );
        assert_eq!(next_snapshot_size(0, megabyte), Some(2 * megabyte));
        assert_eq!(next_snapshot_size(SNAPSHOT_MAX_BYTES, 1024), None);
        assert_eq!(next_snapshot_size(SNAPSHOT_MAX_BYTES + 1, 1024), None);
    }

    #[test]
    fn the_handle_snapshot_lists_this_process() {
        let entries = snapshot();
        assert!(!entries.is_empty(), "no handles were reported");
        let me = std::process::id() as usize;
        assert!(entries.iter().any(|entry| entry.process_id == me));
    }

    #[test]
    fn our_own_probe_resolves_the_event_type_inside_the_snapshot() {
        let name: Vec<u16> = format!("RbxDeckTypeProbe{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: The name is NUL-terminated and the handle is closed below.
        let probe = unsafe {
            windows::Win32::System::Threading::CreateEventW(
                None,
                true,
                false,
                PCWSTR(name.as_ptr()),
            )
        }
        .expect("CreateEventW failed");
        let entries = snapshot();
        let me = std::process::id() as usize;
        let anchor = entries
            .iter()
            .find(|entry| entry.process_id == me && entry.handle == probe.0 as usize)
            .expect("probe handle missing from the snapshot");
        let anchor_type = anchor.object_type_index;
        assert!(object_name(probe).is_some());
        // SAFETY: The probe handle was created above and is closed once.
        let _ = unsafe { CloseHandle(probe) };
        assert!(
            anchor_type != 0 && anchor_type < 64,
            "unexpected event type index {anchor_type}"
        );
    }
}
