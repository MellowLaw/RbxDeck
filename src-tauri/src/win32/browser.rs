use windows::{
    Win32::{
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{PCWSTR, w},
};
use zeroize::Zeroizing;

use crate::error::{AppError, Result};

pub(crate) fn open_https(url: &str) -> Result<()> {
    shell_execute(url, || AppError::BrowserUnavailable)
}

pub(crate) fn open_protocol(uri: &str) -> Result<()> {
    if !uri.starts_with("roblox-player:") {
        return Err(AppError::BlockedUrl);
    }
    shell_execute(uri, || AppError::LaunchUnavailable)
}

fn shell_execute(destination: &str, make_error: fn() -> AppError) -> Result<()> {
    // SAFETY: Called on a blocking worker. This initializes COM on the current thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(|_| make_error())?;
    let target = Zeroizing::new(destination.encode_utf16().chain([0]).collect::<Vec<u16>>());
    // SAFETY: The validated destination is NUL-terminated and remains alive for the
    // call. The fixed open verb uses the registered handler and receives no extra parameters.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    drop(target);
    // SAFETY: Balances the successful COM initialization on this same thread.
    unsafe { CoUninitialize() };
    if result.0 as isize <= 32 {
        return Err(make_error());
    }
    Ok(())
}
