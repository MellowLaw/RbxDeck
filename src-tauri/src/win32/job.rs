use std::{collections::HashMap, mem::size_of};

use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW,
            JOB_OBJECT_CPU_RATE_CONTROL_ENABLE, JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0,
            JobObjectCpuRateControlInformation, SetInformationJobObject,
        },
        Threading::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE},
    },
};

use super::{process::PlayerId, windows::Process};

struct JobHandle(HANDLE);

// SAFETY: A Windows Job Object kernel handle is thread-safe to transfer between threads
// and is uniquely owned by this wrapper until closed in Drop.
unsafe impl Send for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        // SAFETY: The handle was created by CreateJobObjectW and is closed once here.
        // We never set JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, so closing never terminates Roblox.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn cap_to_rate(cap_percent: u8) -> u32 {
    u32::from(cap_percent.clamp(1, 100)) * 100
}

fn apply_rate(job: HANDLE, cap_percent: Option<u8>) -> bool {
    let info = match cap_percent {
        Some(pct) => JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
            ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE
                | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 {
                CpuRate: cap_to_rate(pct),
            },
        },
        None => JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
            ControlFlags: Default::default(),
            Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 { CpuRate: 0 },
        },
    };
    // SAFETY: `job` is a live Job Object handle and `info` has the exact documented size.
    unsafe {
        SetInformationJobObject(
            job,
            JobObjectCpuRateControlInformation,
            (&info as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION).cast(),
            size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
        )
    }
    .is_ok()
}

#[derive(Default)]
pub(crate) struct CpuLimiter {
    jobs: HashMap<PlayerId, JobHandle>,
}

impl CpuLimiter {
    pub fn set_cap(&mut self, player: PlayerId, cap_percent: Option<u8>) -> bool {
        if let Some(existing) = self.jobs.get(&player) {
            return apply_rate(existing.0, cap_percent);
        }
        let Some(pct) = cap_percent else {
            return true;
        };
        let Some(process) = Process::open(
            player.pid,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA | PROCESS_TERMINATE,
        ) else {
            return false;
        };
        if process.started() != Some(player.creation_time()) || !process.is_roblox_player() {
            return false;
        }
        // SAFETY: Creating an unnamed Job Object with default security attributes.
        let Ok(raw_job) = (unsafe { CreateJobObjectW(None, None) }) else {
            return false;
        };
        let job = JobHandle(raw_job);
        // SAFETY: Both `job.0` and `process.0` are live handles for the verified Roblox process.
        if unsafe { AssignProcessToJobObject(job.0, process.0) }.is_err() {
            return false;
        }
        if !apply_rate(job.0, Some(pct)) {
            return false;
        }
        self.jobs.insert(player, job);
        true
    }

    pub fn retain_alive(&mut self) {
        self.jobs.retain(|player, _| player.is_current());
    }

    pub fn release_all(&mut self) {
        for (_, job) in self.jobs.drain() {
            let _ = apply_rate(job.0, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_to_rate_clamps_percent_to_windows_units() {
        assert_eq!(cap_to_rate(0), 100);
        assert_eq!(cap_to_rate(5), 500);
        assert_eq!(cap_to_rate(10), 1_000);
        assert_eq!(cap_to_rate(100), 10_000);
        assert_eq!(cap_to_rate(250), 10_000);
    }
}
