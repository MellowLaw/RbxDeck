use std::{cell::RefCell, mem::size_of, sync::mpsc, thread, time::Duration};

use ::windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, HICON, IDI_APPLICATION,
                LoadIconW, MF_STRING, MSG, PostMessageW, PostThreadMessageW, RegisterClassW,
                RegisterWindowMessageW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, TrackPopupMenu, UnregisterClassW, WINDOW_EX_STYLE, WM_APP,
                WM_LBUTTONUP, WM_NULL, WM_QUIT, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
            },
        },
    },
    core::{PCWSTR, w},
};

const CALLBACK: u32 = WM_APP + 12;
const CLASS: PCWSTR = w!("RbxDeckTrayOwner");

#[derive(Clone, Copy)]
pub(crate) enum TrayAction {
    Open,
    Quit,
}

struct Context {
    handle: Box<dyn Fn(TrayAction) + Send>,
    taskbar_created: u32,
    icon: HICON,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

struct TrayWindow {
    hwnd: HWND,
    module: HINSTANCE,
    data: NOTIFYICONDATAW,
}

impl TrayWindow {
    fn create(handle: impl Fn(TrayAction) + Send + 'static) -> Option<Self> {
        // SAFETY: The executable module is already loaded. Both icons, if found, are shared.
        let (module, icon, taskbar_created) = unsafe {
            let module = HINSTANCE(GetModuleHandleW(PCWSTR::null()).ok()?.0);
            let icon = LoadIconW(Some(module), IDI_APPLICATION)
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .ok()?;
            (module, icon, RegisterWindowMessageW(w!("TaskbarCreated")))
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: The class points to a static callback and the strings are NUL-terminated.
        let hwnd = unsafe {
            if RegisterClassW(&class) == 0 {
                return None;
            }
            match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                w!("RbxDeck tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(_) => {
                    let _ = UnregisterClassW(CLASS, Some(module));
                    return None;
                }
            }
        };
        let tray = Self {
            hwnd,
            module,
            data: icon_data(hwnd, icon),
        };
        CONTEXT.with(|context| {
            context.replace(Some(Context {
                handle: Box::new(handle),
                taskbar_created,
                icon,
            }));
        });
        // SAFETY: The notification data describes the live owner window and icon.
        unsafe { Shell_NotifyIconW(NIM_ADD, &tray.data) }
            .as_bool()
            .then_some(tray)
    }
}

impl Drop for TrayWindow {
    fn drop(&mut self) {
        // SAFETY: All calls run on the owner thread before releasing the window's context.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyWindow(self.hwnd);
            let _ = UnregisterClassW(CLASS, Some(self.module));
        }
        CONTEXT.with(|context| context.replace(None));
    }
}

pub(crate) struct TrayIcon(u32);

impl TrayIcon {
    pub fn start(handle: impl Fn(TrayAction) + Send + 'static) -> Option<Self> {
        let (ready, started) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("rbxdeck-tray".into())
            .spawn(move || {
                let Some(_tray) = TrayWindow::create(handle) else {
                    return;
                };
                // SAFETY: The owner window has created this thread's message queue.
                if ready.send(unsafe { GetCurrentThreadId() }).is_err() {
                    return;
                }
                let mut message = MSG::default();
                // SAFETY: The live buffer receives messages from this worker's own queue.
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                        DispatchMessageW(&message);
                    }
                }
            })
            .ok()?;
        started.recv_timeout(Duration::from_secs(2)).ok().map(Self)
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // SAFETY: The thread reported its ID after its queue and owner window were created.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

fn icon_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut tip = [0; 128];
    for (target, letter) in tip.iter_mut().zip("RbxDeck".encode_utf16()) {
        *target = letter;
    }
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: CALLBACK,
        hIcon: icon,
        szTip: tip,
        ..Default::default()
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = CONTEXT.with_borrow(|context| {
        if let Some(context) = context {
            if msg == CALLBACK {
                let action = match lp.0 as u32 {
                    WM_LBUTTONUP => Some(TrayAction::Open),
                    WM_RBUTTONUP => popup_action(hwnd),
                    _ => None,
                };
                if let Some(action) = action {
                    (context.handle)(action);
                }
                return true;
            }
            if msg != WM_NULL && msg == context.taskbar_created {
                // SAFETY: Windows supplied the live owner window for this tray callback.
                let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd, context.icon)) };
                return true;
            }
        }
        false
    });
    if handled {
        return LRESULT(0);
    }
    // SAFETY: These are the original parameters supplied by Windows to the procedure.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn popup_action(hwnd: HWND) -> Option<TrayAction> {
    // SAFETY: The menu and its notification window are owned by the same thread. The menu
    // is destroyed after the synchronous selection call returns.
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        let menu = CreatePopupMenu().ok()?;
        let selection = if AppendMenuW(menu, MF_STRING, 1, w!("Open RbxDeck")).is_ok()
            && AppendMenuW(menu, MF_STRING, 2, w!("Quit RbxDeck")).is_ok()
        {
            let _ = SetForegroundWindow(hwnd);
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                None,
                hwnd,
                None,
            )
            .0
        } else {
            0
        };
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        match selection {
            1 => Some(TrayAction::Open),
            2 => Some(TrayAction::Quit),
            _ => None,
        }
    }
}
