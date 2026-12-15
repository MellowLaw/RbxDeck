use std::sync::OnceLock;

use windows::Win32::System::{
    SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    },
    Threading::{
        GetCurrentProcess, GetProcessAffinityMask, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SET_INFORMATION, SetProcessAffinityMask,
    },
};

use super::{process::PlayerId, windows::Process};

#[derive(Clone, Debug)]
pub(crate) struct CpuTopology {
    #[cfg_attr(not(test), allow(dead_code))]
    pub hybrid: bool,
    pub bg_mask: Option<usize>,
    pub full_mask: usize,
    pub summary: String,
}

static TOPOLOGY: OnceLock<CpuTopology> = OnceLock::new();

pub(crate) fn topology() -> &'static CpuTopology {
    TOPOLOGY.get_or_init(detect_topology)
}

pub(crate) fn set_affinity(player: PlayerId, mask: usize) -> bool {
    if mask == 0 {
        return false;
    }
    let Some(process) = Process::open(
        player.pid,
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION,
    ) else {
        return false;
    };
    if process.started() != Some(player.creation_time()) || !process.is_roblox_player() {
        return false;
    }
    // SAFETY: `process.0` is a live handle for the verified Roblox process with set rights.
    unsafe { SetProcessAffinityMask(process.0, mask) }.is_ok()
}

fn detect_topology() -> CpuTopology {
    let mut proc_mask = 0usize;
    let mut sys_mask = 0usize;
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; output pointers are valid.
    let full_mask =
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut proc_mask, &mut sys_mask) }
            .is_ok()
            && sys_mask != 0
        {
            sys_mask
        } else {
            usize::MAX
        };

    let cores = read_core_classes();
    build_topology(&cores, full_mask)
}

fn read_core_classes() -> Vec<(usize, u8)> {
    let mut needed = 0u32;
    // SAFETY: Querying required buffer length with null pointer is the documented pattern.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut needed) };
    if needed == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buf` is 8-byte aligned with at least `needed` bytes and valid for the call.
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(buf.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()),
            &mut needed,
        )
    }
    .is_err()
    {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut offset = 0usize;
    let total = (needed as usize).min(buf.len() * 8);
    let base = buf.as_ptr().cast::<u8>();
    while offset + std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= total {
        // SAFETY: `offset` advances by `info.Size` within the initialized 8-byte aligned buffer.
        let info = unsafe {
            &*(base
                .add(offset)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>())
        };
        let step = info.Size as usize;
        if step == 0 || offset + step > total {
            break;
        }
        if info.Relationship == RelationProcessorCore {
            // SAFETY: Union variant `Processor` is active for `RelationProcessorCore`.
            let proc = unsafe { &info.Anonymous.Processor };
            let mask = proc.GroupMask[0].Mask;
            if mask != 0 {
                out.push((mask, proc.EfficiencyClass));
            }
        }
        offset += step;
    }
    out
}

fn build_topology(cores: &[(usize, u8)], full_mask: usize) -> CpuTopology {
    let logical_cores = full_mask.count_ones();
    if cores.is_empty() || logical_cores <= 4 {
        return CpuTopology {
            hybrid: false,
            bg_mask: None,
            full_mask,
            summary: format!("{logical_cores} threads (auto)"),
        };
    }

    let min_class = cores.iter().map(|(_, c)| *c).min().unwrap_or(0);
    let max_class = cores.iter().map(|(_, c)| *c).max().unwrap_or(0);
    if min_class != max_class {
        let mut e_mask = 0usize;
        let mut e_cores = 0u32;
        for &(mask, class) in cores {
            if class == min_class {
                e_mask |= mask & full_mask;
                e_cores += 1;
            }
        }
        if e_mask != 0 && e_mask != full_mask {
            return CpuTopology {
                hybrid: true,
                bg_mask: Some(e_mask),
                full_mask,
                summary: format!("Hybrid · {e_cores} E-cores"),
            };
        }
    }

    if logical_cores >= 6 {
        let reserve = (logical_cores / 4).max(2);
        let mut kept = 0u32;
        let mut bg_mask = 0usize;
        for bit in 0..usize::BITS {
            let m = 1usize << bit;
            if full_mask & m != 0 {
                if kept < reserve {
                    kept += 1;
                } else {
                    bg_mask |= m;
                }
            }
        }
        if bg_mask != 0 && bg_mask != full_mask {
            let bg_count = bg_mask.count_ones();
            return CpuTopology {
                hybrid: false,
                bg_mask: Some(bg_mask),
                full_mask,
                summary: format!("{bg_count} background threads"),
            };
        }
    }

    CpuTopology {
        hybrid: false,
        bg_mask: None,
        full_mask,
        summary: format!("{logical_cores} threads (auto)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hybrid_efficiency_cores() {
        // 4 P-cores (2 threads each = 8 threads, class 1) + 4 E-cores (1 thread each, class 0)
        let cores = vec![
            (0b0000_0000_0011, 1),
            (0b0000_0000_1100, 1),
            (0b0000_0011_0000, 1),
            (0b0000_1100_0000, 1),
            (0b0001_0000_0000, 0),
            (0b0010_0000_0000, 0),
            (0b0100_0000_0000, 0),
            (0b1000_0000_0000, 0),
        ];
        let topo = build_topology(&cores, 0xFFF);
        assert!(topo.hybrid);
        assert_eq!(topo.bg_mask, Some(0xF00));
        assert!(topo.summary.contains("4 E-cores"));
    }

    #[test]
    fn splits_uniform_ryzen_or_intel_upper_threads() {
        // 6-core / 12-thread uniform CPU (e.g. Ryzen 5 5600)
        let cores: Vec<(usize, u8)> = (0..6).map(|i| (0b11usize << (i * 2), 0)).collect();
        let topo = build_topology(&cores, 0xFFF);
        assert!(!topo.hybrid);
        assert_eq!(topo.bg_mask.map(|m| m.count_ones()), Some(9));
        assert_eq!(topo.bg_mask.unwrap() & 0b111, 0);
    }

    #[test]
    fn skips_pinning_on_small_four_thread_cpus() {
        let cores = vec![(0b0011, 0), (0b1100, 0)];
        let topo = build_topology(&cores, 0b1111);
        assert_eq!(topo.bg_mask, None);
    }
}
