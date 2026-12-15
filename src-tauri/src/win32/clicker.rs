use std::{mem::size_of, thread, time::Duration};

use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
            SendInput,
        },
        WindowsAndMessaging::{
            GetClientRect, GetCursorPos, IsIconic, SetCursorPos, SetForegroundWindow,
        },
    },
};

pub(crate) fn cursor_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    // SAFETY: pt is a valid writable POINT structure.
    unsafe { GetCursorPos(&mut pt) }
        .ok()
        .map(|()| (pt.x, pt.y))
}

pub(crate) fn map_client_point(
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    rel_x: f64,
    rel_y: f64,
) -> (i32, i32) {
    let rx = rel_x.clamp(0.02, 0.98);
    let ry = rel_y.clamp(0.02, 0.98);
    let sx = origin_x + ((f64::from(width) * rx).round() as i32);
    let sy = origin_y + ((f64::from(height) * ry).round() as i32);
    (sx, sy)
}

/// Focuses a non-minimized Roblox window, moves the cursor to its relative
/// client coordinate `(rel_x, rel_y)`, and sends a single left click via
/// `SendInput`. Returns the screen coordinates clicked so the caller can detect
/// subsequent manual mouse movement.
pub(crate) fn click_window_at(hwnd: HWND, rel_x: f64, rel_y: f64) -> Option<(i32, i32)> {
    // SAFETY: Validated live window handle; never click minimized windows.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: rect is a valid writable RECT and hwnd is live.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < 16 || height < 16 {
        return None;
    }
    let mut origin = POINT { x: 0, y: 0 };
    // SAFETY: origin is a valid writable POINT and hwnd is live.
    if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
        return None;
    }
    let (sx, sy) = map_client_point(origin.x, origin.y, width, height, rel_x, rel_y);

    // SAFETY: Standard OS foreground activation, cursor placement, and SendInput mouse click.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        if SetCursorPos(sx, sy).is_err() {
            return None;
        }
        thread::sleep(Duration::from_millis(15));
        let down = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_LEFTDOWN,
                    ..Default::default()
                },
            },
        }];
        if SendInput(&down, size_of::<INPUT>() as i32) != 1 {
            return None;
        }
        thread::sleep(Duration::from_millis(15));
        let up = [INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_LEFTUP,
                    ..Default::default()
                },
            },
        }];
        let _ = SendInput(&up, size_of::<INPUT>() as i32);
    }
    Some((sx, sy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_and_clamps_relative_client_coordinates() {
        assert_eq!(map_client_point(100, 200, 400, 300, 0.5, 0.5), (300, 350));
        assert_eq!(map_client_point(0, 0, 100, 100, -1.0, 2.0), (2, 98));
    }
}
