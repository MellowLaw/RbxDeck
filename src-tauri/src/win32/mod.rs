pub(crate) mod affinity;
pub(crate) mod audio;
pub(crate) mod capture;
pub(crate) mod clicker;
pub(crate) mod browser;
pub(crate) mod data_protection;
pub(crate) mod hardware;
pub(crate) mod hotkeys;
pub(crate) mod job;
pub(crate) mod layout;
pub(crate) mod process;
pub(crate) mod singleton;
pub(crate) mod tray_icon;
pub(crate) mod windows;

pub(crate) fn utc_now() -> String {
    // SAFETY: GetSystemTime has no input buffers and returns the current UTC time by value.
    let now = unsafe { ::windows::Win32::System::SystemInformation::GetSystemTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond, now.wMilliseconds,
    )
}
