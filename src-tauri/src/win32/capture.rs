use std::{ffi::c_void, mem::size_of, ptr};

use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HALFTONE, HBITMAP, HDC,
        HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
    UI::WindowsAndMessaging::{GetClientRect, IsIconic},
};

const PW_CLIENTONLY: u32 = 0x0000_0001;
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
const THUMB_W: i32 = 240;
const THUMB_H: i32 = 135;

struct DcGuard(HDC);
impl Drop for DcGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Memory DC was created with CreateCompatibleDC and is deleted once.
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

struct ScreenDcGuard(HDC);
impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: Screen DC was acquired with GetDC(None) and is released once.
            let _ = unsafe { ReleaseDC(None, self.0) };
        }
    }
}

struct ObjGuard(HGDIOBJ);
impl Drop for ObjGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: GDI bitmap handle was created in this scope and is deleted once.
            let _ = unsafe { DeleteObject(self.0) };
        }
    }
}

/// Captures a non-minimized window via DWM `PrintWindow(PW_RENDERFULLCONTENT)`
/// and downscales it to a `240x135` 24-bit BMP data URL.
pub(crate) fn capture_preview_data_url(hwnd: HWND) -> Option<String> {
    // SAFETY: Validated live window handle; minimized windows have no live DWM surface.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: Output RECT is writable and hwnd is live.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let src_w = rect.right - rect.left;
    let src_h = rect.bottom - rect.top;
    if src_w < 16 || src_h < 16 {
        return None;
    }

    // SAFETY: Acquiring screen DC and compatible memory DCs/bitmaps, all freed via RAII guards.
    unsafe {
        let screen_dc = ScreenDcGuard(GetDC(None));
        if screen_dc.0.0.is_null() {
            return None;
        }
        let src_dc = DcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        if src_dc.0.0.is_null() {
            return None;
        }
        let src_bmp = CreateCompatibleBitmap(screen_dc.0, src_w, src_h);
        if src_bmp.0.is_null() {
            return None;
        }
        let _src_bmp_guard = ObjGuard(HGDIOBJ(src_bmp.0));
        let old_src = SelectObject(src_dc.0, HGDIOBJ(src_bmp.0));

        let flags = PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT | PW_CLIENTONLY);
        let captured = PrintWindow(hwnd, src_dc.0, flags).as_bool();
        if !captured {
            SelectObject(src_dc.0, old_src);
            return None;
        }

        let dst_dc = DcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        if dst_dc.0.0.is_null() {
            SelectObject(src_dc.0, old_src);
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: THUMB_W,
                biHeight: -THUMB_H, // top-down DIB
                biPlanes: 1,
                biBitCount: 24,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let Ok(dst_bmp): Result<HBITMAP, _> =
            CreateDIBSection(Some(dst_dc.0), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            SelectObject(src_dc.0, old_src);
            return None;
        };
        let _dst_bmp_guard = ObjGuard(HGDIOBJ(dst_bmp.0));
        if bits.is_null() {
            SelectObject(src_dc.0, old_src);
            return None;
        }
        let old_dst = SelectObject(dst_dc.0, HGDIOBJ(dst_bmp.0));
        let _ = SetStretchBltMode(dst_dc.0, HALFTONE);
        let blitted = StretchBlt(
            dst_dc.0, 0, 0, THUMB_W, THUMB_H, Some(src_dc.0), 0, 0, src_w, src_h, SRCCOPY,
        )
        .as_bool();

        let pixel_bytes = (THUMB_W as usize) * (THUMB_H as usize) * 3;
        let result = if blitted {
            let slice = std::slice::from_raw_parts(bits as *const u8, pixel_bytes);
            Some(encode_bmp_data_url(THUMB_W, -THUMB_H, slice))
        } else {
            None
        };

        SelectObject(dst_dc.0, old_dst);
        SelectObject(src_dc.0, old_src);
        result
    }
}

fn encode_bmp_data_url(width: i32, height: i32, bgr: &[u8]) -> String {
    let file_size = (54 + bgr.len()) as u32;
    let mut bmp = Vec::with_capacity(54 + bgr.len());
    // BITMAPFILEHEADER (14 bytes)
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes)
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&width.to_le_bytes());
    bmp.extend_from_slice(&height.to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(bgr.len() as u32).to_le_bytes());
    bmp.extend_from_slice(&0i32.to_le_bytes());
    bmp.extend_from_slice(&0i32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(bgr);

    let mut out = String::from("data:image/bmp;base64,");
    base64_append(&bmp, &mut out);
    out
}

fn base64_append(input: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_bmp_base64_data_url() {
        let pixels = vec![0x42u8; 4 * 2 * 3];
        let url = encode_bmp_data_url(4, -2, &pixels);
        assert!(url.starts_with("data:image/bmp;base64,Qk1"));
    }
}
