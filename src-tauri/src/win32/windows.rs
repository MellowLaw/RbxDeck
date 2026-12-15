use std::{ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt, path::Path};

use ::windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT},
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
                TerminateProcess,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowRect,
            GetWindowTextW, GetWindowThreadProcessId, IDYES, IsIconic, IsWindowVisible, IsZoomed,
            MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MessageBoxW, SW_RESTORE,
            SW_SHOWMINNOACTIVE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSENDCHANGING,
            SWP_NOZORDER, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindowAsync,
            WS_EX_TOOLWINDOW,
        },
    },
    core::{BOOL, PCWSTR, PWSTR, w},
};

use super::layout::Rect;
use crate::error::{AppError, Result};

pub(super) struct Process(pub(super) HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: OpenProcess produced this owned handle and it is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    pub(super) fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: Access is limited to the flags supplied here. No handle is inherited.
        unsafe { OpenProcess(access, false, pid) }.ok().map(Self)
    }

    pub(super) fn is_roblox_player(&self) -> bool {
        let mut path = vec![0; 32_768];
        let mut len = path.len() as u32;
        // SAFETY: The handle is owned, and both writable parameters live for the call.
        if unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut len,
            )
        }
        .is_err()
        {
            return false;
        }
        let path = OsString::from_wide(&path[..len as usize]);
        Path::new(&path)
            .file_name()
            .is_some_and(|file| file.eq_ignore_ascii_case("RobloxPlayerBeta.exe"))
    }

    pub(super) fn started(&self) -> Option<u64> {
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: The handle and four independent writable FILETIME structures are valid.
        unsafe { GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()?;
        Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }

    fn memory_bytes(&self) -> Option<usize> {
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut data = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..Default::default()
        };
        // SAFETY: The process handle and writable structure of the supplied size are valid.
        unsafe { K32GetProcessMemoryInfo(self.0, &mut data, size) }
            .as_bool()
            .then_some(data.WorkingSetSize)
    }
}

pub(crate) struct PlayerWindow {
    hwnd: HWND,
    started: u64,
    pub pid: u32,
    pub title: String,
    pub minimized: bool,
    pub ram_mb: Option<usize>,
}

impl PlayerWindow {
    pub fn is_minimized_now(&self) -> bool {
        // SAFETY: The window and process identity are revalidated before querying window state.
        self.current() && unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    pub fn process_id(&self) -> super::process::PlayerId {
        super::process::PlayerId {
            pid: self.pid,
            started: self.started,
        }
    }

    pub fn id(&self) -> String {
        self.process_id().id()
    }

    pub fn preview(&self) -> Option<String> {
        self.current()
            .then(|| super::capture::capture_preview_data_url(self.hwnd))
            .flatten()
    }

    fn current(&self) -> bool {
        window_pid(self.hwnd) == self.pid
            && Process::open(self.pid, PROCESS_QUERY_LIMITED_INFORMATION)
                .is_some_and(|process| process.started() == Some(self.started))
    }

    pub fn set_minimized(&self, minimize: bool) -> bool {
        if !self.current() {
            return false;
        }
        // SAFETY: The window was revalidated. This posts the show request to its owner.
        unsafe {
            ShowWindowAsync(
                self.hwnd,
                if minimize {
                    SW_SHOWMINNOACTIVE
                } else {
                    SW_RESTORE
                },
            )
        }
        .as_bool()
    }

    pub fn place(&self, rect: Rect) -> bool {
        if !self.current() {
            return false;
        }
        // SAFETY: The window was revalidated. Requests leave z-order and foreground unchanged.
        unsafe {
            if self.minimized || IsZoomed(self.hwnd).as_bool() {
                let _ = ShowWindowAsync(self.hwnd, SW_RESTORE);
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            SetWindowPos(
                self.hwnd,
                None,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOSENDCHANGING | SWP_NOZORDER,
            )
            .is_ok()
        }
    }

    pub fn click_at(&self, rel_x: f64, rel_y: f64) -> Option<(i32, i32)> {
        self.current()
            .then(|| super::clicker::click_window_at(self.hwnd, rel_x, rel_y))
            .flatten()
    }

    pub fn focus(&self) -> Result<()> {
        if !self.current() {
            return Err(AppError::SessionMissing);
        }
        // SAFETY: The window was revalidated. Windows arbitrates foreground activation.
        let focused = unsafe {
            if self.minimized {
                let _ = ShowWindowAsync(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd).as_bool()
        };
        focused.then_some(()).ok_or(AppError::WindowFocus)
    }

    pub fn rename(&self, username: &str) -> Result<()> {
        if !self.current() {
            return Err(AppError::SessionMissing);
        }
        let text: Vec<u16> = format!("[{username}] - Roblox")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: This only changes the caption of a verified top-level window.
        unsafe { SetWindowTextW(self.hwnd, PCWSTR(text.as_ptr())) }.map_err(|_| {
            AppError::WindowAction {
                applied: 0,
                failed: 1,
            }
        })
    }

    pub fn kill(&self) -> bool {
        if !self.current() {
            return false;
        }
        let Some(process) = Process::open(
            self.pid,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
        ) else {
            return false;
        };
        if process.started() != Some(self.started) || !process.is_roblox_player() {
            return false;
        }
        // SAFETY: This handle targets the same verified Roblox process accepted by the user.
        unsafe { TerminateProcess(process.0, 1) }.is_ok()
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: The output pointer addresses a live u32. A stale HWND yields no PID.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

unsafe extern "system" fn collect_window(hwnd: HWND, context: LPARAM) -> BOOL {
    // SAFETY: EnumWindows invokes the callback synchronously with the caller's live Vec.
    unsafe { &mut *(context.0 as *mut Vec<HWND>) }.push(hwnd);
    BOOL(1)
}

pub(crate) fn players(include_memory: bool) -> Result<Vec<PlayerWindow>> {
    let mut handles = Vec::<HWND>::new();
    // SAFETY: The vector is exclusively borrowed for the synchronous enumeration.
    unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM((&mut handles as *mut Vec<HWND>) as isize),
        )
    }
    .map_err(|_| AppError::SessionScan)?;
    let mut candidates = Vec::new();
    for hwnd in handles {
        let mut rect = RECT::default();
        let mut title = [0; 256];
        // SAFETY: Read-only operations on a window from EnumWindows and live output buffers.
        let (length, minimized) = unsafe {
            if (!IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool())
                || GetWindow(hwnd, GW_OWNER).is_ok()
                || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
                || GetWindowRect(hwnd, &mut rect).is_err()
            {
                continue;
            }
            (GetWindowTextW(hwnd, &mut title), IsIconic(hwnd).as_bool())
        };
        if length == 0 {
            continue;
        }
        let area = i64::from(rect.right.saturating_sub(rect.left))
            * i64::from(rect.bottom.saturating_sub(rect.top));
        candidates.push((
            window_pid(hwnd),
            area,
            hwnd,
            String::from_utf16_lossy(&title[..length as usize]),
            minimized,
        ));
    }
    // Select the largest visible owned-by-process top-level window for each PID.
    candidates.sort_by_key(|(pid, area, ..)| (*pid, std::cmp::Reverse(*area)));
    candidates.dedup_by_key(|(pid, ..)| *pid);
    Ok(candidates
        .into_iter()
        .filter_map(|(pid, _, hwnd, title, minimized)| {
            let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
            if !process.is_roblox_player() || window_pid(hwnd) != pid {
                return None;
            }
            Some(PlayerWindow {
                hwnd,
                pid,
                started: process.started()?,
                title,
                minimized,
                ram_mb: include_memory
                    .then(|| process.memory_bytes())
                    .flatten()
                    .map(|bytes| bytes / (1024 * 1024)),
            })
        })
        .collect())
}

pub(crate) fn confirm_kill(count: usize) -> bool {
    let message: Vec<u16> =
        format!("End {count} Roblox session(s)? Unsaved in-game progress may be lost.")
            .encode_utf16()
            .chain([0])
            .collect();
    // SAFETY: The strings are NUL-terminated. No foreign window is used as dialog owner.
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("RbxDeck"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    };
    answer == IDYES
}

pub(crate) fn system_ram() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status is a writable structure with the length required by the API.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((
        status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        status.ullTotalPhys,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_windows_memory_and_excludes_the_launcher_from_roblox_processes() {
        let process = Process::open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        assert!(process.started().is_some());
        assert!(!process.is_roblox_player());
        assert!(process.memory_bytes().is_some_and(|bytes| bytes > 0));
        let (used, total) = system_ram().unwrap();
        assert!(used > 0 && used <= total);
    }
}
