use std::{mem::size_of, ptr::null_mut};

use serde::Serialize;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree},
        Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1},
        System::{
            Performance::{
                PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
                PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
                PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
            },
            Power::PowerGetActiveScheme,
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RegCloseKey, RegEnumValueW,
                RegGetValueW, RegOpenKeyExW,
            },
        },
    },
    core::{GUID, w},
};

use super::{affinity, windows::system_ram};

const POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);

#[derive(Clone, Serialize)]
pub(crate) struct HardwareInfo {
    pub cpu_summary: String,
    pub gpus: Vec<String>,
    pub has_nvidia: bool,
    pub dual_gpu: bool,
    pub recommended_clients: u32,
    pub advisories: Vec<String>,
}

pub(crate) fn probe_hardware() -> HardwareInfo {
    let topo = affinity::topology();
    let (gpus, has_nvidia, dual_gpu) = detect_gpus();
    let recommended_clients = system_ram()
        .map(|(_, total_bytes)| {
            let gib = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            ((gib - 4.0) / 1.4).floor().clamp(1.0, 24.0) as u32
        })
        .unwrap_or(4);

    let mut advisories = Vec::new();
    if is_power_saver() {
        advisories.push("Windows Power Saver plan is active — Balanced or High Performance is smoother for multi-accounts.".into());
    }
    if is_game_dvr_enabled() {
        advisories.push("Windows Game Bar background recording is on — turning it off saves GPU & RAM across clients.".into());
    }
    if dual_gpu && !has_roblox_gpu_preference() {
        advisories.push("Dual-GPU laptop detected — set RobloxPlayerBeta.exe to High Performance in Windows Graphics Settings if FPS cap isn't taking effect.".into());
    }

    HardwareInfo {
        cpu_summary: topo.summary.clone(),
        gpus,
        has_nvidia,
        dual_gpu,
        recommended_clients,
        advisories,
    }
}

fn detect_gpus() -> (Vec<String>, bool, bool) {
    // SAFETY: Standard read-only DXGI factory enumeration.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return (Vec::new(), false, false);
    };
    let mut gpus = Vec::new();
    let mut has_nvidia = false;
    let mut has_discrete = false;
    let mut has_integrated = false;
    let mut index = 0u32;
    loop {
        // SAFETY: `EnumAdapters1` returns Err(DXGI_ERROR_NOT_FOUND) past the last adapter.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        index += 1;
        // SAFETY: `GetDesc1` writes into a stack-allocated descriptor.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_owned();
        if !name.is_empty() && !gpus.contains(&name) {
            gpus.push(name);
        }
        match desc.VendorId {
            0x10DE => {
                has_nvidia = true;
                has_discrete = true;
            }
            0x1002 => {
                if desc.DedicatedVideoMemory >= 1024 * 1024 * 1024 {
                    has_discrete = true;
                } else {
                    has_integrated = true;
                }
            }
            0x8086 => {
                if desc.DedicatedVideoMemory >= 2 * 1024 * 1024 * 1024 {
                    has_discrete = true;
                } else {
                    has_integrated = true;
                }
            }
            _ => {}
        }
    }
    (gpus, has_nvidia, has_discrete && has_integrated)
}

fn is_power_saver() -> bool {
    let mut scheme: *mut GUID = null_mut();
    // SAFETY: `PowerGetActiveScheme` allocates a GUID freed with `LocalFree`.
    if unsafe { PowerGetActiveScheme(None, &mut scheme) } != ERROR_SUCCESS || scheme.is_null() {
        return false;
    }
    // SAFETY: `scheme` is non-null and initialized by `PowerGetActiveScheme`.
    let active = unsafe { *scheme };
    // SAFETY: `scheme` was allocated by Windows Power API and must be freed via `LocalFree`.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(scheme.cast())));
    }
    active == POWER_SAVER
}

fn is_game_dvr_enabled() -> bool {
    let mut val = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: Read-only registry DWORD query into stack storage.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("System\\GameConfigStore"),
            w!("AppCaptureEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
    };
    ok == ERROR_SUCCESS && val == 1
}

fn has_roblox_gpu_preference() -> bool {
    let mut key = HKEY::default();
    // SAFETY: Read-only registry open on current user DirectX preferences.
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\DirectX\\UserGpuPreferences"),
            Some(0),
            KEY_READ,
            &mut key,
        )
    } != ERROR_SUCCESS
    {
        return false;
    }
    let mut found = false;
    let mut idx = 0u32;
    let mut name_buf = [0u16; 512];
    loop {
        let mut len = name_buf.len() as u32;
        // SAFETY: Enumerating value names into a live UTF-16 stack buffer.
        let status = unsafe {
            RegEnumValueW(
                key,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        let name = String::from_utf16_lossy(&name_buf[..len as usize]);
        if name.to_ascii_lowercase().contains("robloxplayerbeta.exe") {
            found = true;
            break;
        }
        idx += 1;
    }
    // SAFETY: `key` was opened by `RegOpenKeyExW`.
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

pub(crate) struct GpuMonitor {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: `GpuMonitor` is guarded by a `Mutex` in `Sessions` and exclusively owns its PDH handles.
unsafe impl Send for GpuMonitor {}

impl Drop for GpuMonitor {
    fn drop(&mut self) {
        // SAFETY: `self.query` was created by `PdhOpenQueryW` and is closed once here.
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

impl GpuMonitor {
    pub fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: Opening a local PDH query handle.
        if unsafe { PdhOpenQueryW(None, 0, &mut query) } != 0 {
            return None;
        }
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: Adding the standard Windows 10/11 vendor-agnostic 3D GPU Engine wildcard counter.
        let status = unsafe {
            PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"),
                0,
                &mut counter,
            )
        };
        if status != 0 {
            // SAFETY: Cleaning up query on failure.
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }
        // Prime first sample so subsequent reads return valid deltas.
        // SAFETY: `query` is open and valid.
        let _ = unsafe { PdhCollectQueryData(query) };
        Some(Self { query, counter })
    }

    pub fn sample(&self) -> Option<f64> {
        // SAFETY: `self.query` is open and valid.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let mut buf_size = 0u32;
        let mut item_count = 0u32;
        // SAFETY: First call queries required buffer size.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                None,
            )
        };
        if status != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return None;
        }
        let mut raw = vec![0u64; (buf_size as usize).div_ceil(8)];
        // SAFETY: `raw` is 8-byte aligned with at least `buf_size` bytes for the formatted counter array.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                Some(raw.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>()),
            )
        };
        if status != 0 {
            return None;
        }
        // SAFETY: `item_count` items were initialized by `PdhGetFormattedCounterArrayW`.
        let items = unsafe {
            std::slice::from_raw_parts(
                raw.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                item_count as usize,
            )
        };
        let mut total = 0.0f64;
        for item in items {
            if item.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA {
                // SAFETY: `PDH_FMT_DOUBLE` populates `doubleValue`.
                let val = unsafe { item.FmtValue.Anonymous.doubleValue };
                if val.is_finite() && val > 0.0 {
                    total += val;
                }
            }
        }
        Some(total.clamp(0.0, 100.0))
    }
}
