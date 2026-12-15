use std::mem::size_of;

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::K32EmptyWorkingSet,
        Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetExitCodeProcess, GetPriorityClass,
            GetProcessInformation, GetSystemTimes, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
            PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS,
            PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE,
            ProcessPowerThrottling, SetPriorityClass, SetProcessInformation, WaitForSingleObject,
        },
    },
};

pub(crate) fn player_running() -> Option<bool> {
    player_pids().map(|pids| !pids.is_empty())
}

pub(crate) fn player_pids() -> Option<Vec<u32>> {
    // SAFETY: The snapshot is read-only and closed below. All output buffers are initialized.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut result = Process32FirstW(handle, &mut entry).map(|_| Vec::new()).ok();
        if let Some(pids) = result.as_mut() {
            loop {
                let length = entry
                    .szExeFile
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..length])
                    .eq_ignore_ascii_case("RobloxPlayerBeta.exe")
                {
                    pids.push(entry.th32ProcessID);
                }
                if let Err(error) = Process32NextW(handle, &mut entry) {
                    if error.code() != ERROR_NO_MORE_FILES.to_hresult() {
                        result = None;
                    }
                    break;
                }
            }
        }
        let _ = CloseHandle(handle);
        result
    }
}

use super::windows::Process;

pub(crate) fn player_identities() -> Option<Vec<PlayerId>> {
    player_pids()?
        .into_iter()
        .map(|pid| {
            let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
            process.is_roblox_player().then_some(PlayerId {
                pid,
                started: process.started()?,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PlayerId {
    pub pid: u32,
    pub(super) started: u64,
}

pub(crate) enum ProcessState {
    Running,
    Exited(u32),
    Unknown,
}

pub(crate) struct PlayerWatch(Process);

// SAFETY: A Windows process handle remains valid across threads. The wrapper owns
// the handle and only uses it for nonblocking waits and reading the exit status.
unsafe impl Send for PlayerWatch {}

impl PlayerWatch {
    pub fn state(&self) -> ProcessState {
        // SAFETY: The owned process handle remains live and has SYNCHRONIZE access.
        match unsafe { WaitForSingleObject(self.0.0, 0) } {
            WAIT_TIMEOUT => ProcessState::Running,
            WAIT_OBJECT_0 => {
                let mut exit_code = 0;
                // SAFETY: The same live process handle has query access and exit_code is writable.
                if unsafe { GetExitCodeProcess(self.0.0, &mut exit_code) }.is_ok() {
                    ProcessState::Exited(exit_code)
                } else {
                    ProcessState::Unknown
                }
            }
            _ => ProcessState::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PowerTier {
    #[default]
    Active,
    Afk,
    Ultra,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Priority {
    #[default]
    Original,
    BelowNormal,
    Idle,
}

#[derive(Default)]
pub(crate) struct Changes {
    priority: Option<(u32, u32)>,
    power: Option<(
        PROCESS_POWER_THROTTLING_STATE,
        PROCESS_POWER_THROTTLING_STATE,
    )>,
}

impl Changes {
    pub fn is_applied(&self) -> bool {
        self.priority.is_some() || self.power.is_some()
    }
}

pub(crate) enum Restore {
    Done,
    Retry,
}

impl PlayerId {
    #[cfg(test)]
    pub(crate) fn fixture(pid: u32, started: u64) -> Self {
        Self { pid, started }
    }

    pub fn id(self) -> String {
        format!("{}:{}", self.pid, self.started)
    }

    pub fn creation_time(self) -> u64 {
        self.started
    }

    pub fn watch(self) -> Option<PlayerWatch> {
        let watch = PlayerWatch(self.open(PROCESS_SYNCHRONIZE)?);
        matches!(watch.state(), ProcessState::Running).then_some(watch)
    }

    fn open(self, flags: PROCESS_ACCESS_RIGHTS) -> Option<Process> {
        let process = Process::open(self.pid, PROCESS_QUERY_LIMITED_INFORMATION | flags)?;
        (process.started() == Some(self.started) && process.is_roblox_player()).then_some(process)
    }

    pub fn is_current(self) -> bool {
        self.open(PROCESS_ACCESS_RIGHTS(0)).is_some()
    }

    pub fn apply(self, eco: bool, priority: Priority) -> Option<Changes> {
        let process = self.open(PROCESS_SET_INFORMATION)?;
        let mut changes = Changes::default();
        let target = match priority {
            Priority::Original => None,
            Priority::BelowNormal => Some(BELOW_NORMAL_PRIORITY_CLASS),
            Priority::Idle => Some(IDLE_PRIORITY_CLASS),
        };
        if let Some(target) = target {
            // SAFETY: The handle targets the same validated Roblox process and has set rights.
            let original = unsafe { GetPriorityClass(process.0) };
            if original != 0 && original != target.0
                // SAFETY: The same process handle is live and target is a documented class.
                && unsafe { SetPriorityClass(process.0, target) }.is_ok()
            {
                changes.priority = Some((original, target.0));
            }
        }
        if eco && let Some(original) = get_power(&process) {
            let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
            let target = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: original.ControlMask | bit,
                StateMask: original.StateMask | bit,
            };
            if !same_power(original, target) && set_power(&process, &target) {
                changes.power = Some((original, target));
            }
        }
        Some(changes)
    }

    pub fn restore(self, changes: &mut Changes) -> Restore {
        if changes.priority.is_none() && changes.power.is_none() {
            return Restore::Done;
        }
        let Some(process) = self.open(PROCESS_SET_INFORMATION) else {
            return if self.is_current() {
                Restore::Retry
            } else {
                Restore::Done
            };
        };
        if let Some((original, applied)) = changes.priority {
            // SAFETY: The handle is live and belongs to the original process.
            let current = unsafe { GetPriorityClass(process.0) };
            if current != 0
                && (current != applied
                // SAFETY: Original is a priority class read from this validated process.
                || unsafe { SetPriorityClass(process.0, PROCESS_CREATION_FLAGS(original)) }.is_ok())
            {
                changes.priority = None;
            }
        }
        if let Some((original, applied)) = changes.power
            && let Some(current) = get_power(&process)
        {
            let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
            if (current.ControlMask & bit, current.StateMask & bit)
                != (applied.ControlMask & bit, applied.StateMask & bit)
            {
                changes.power = None;
            } else {
                let restored = PROCESS_POWER_THROTTLING_STATE {
                    Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: (current.ControlMask & !bit) | (original.ControlMask & bit),
                    StateMask: (current.StateMask & !bit) | (original.StateMask & bit),
                };
                if set_power(&process, &restored) {
                    changes.power = None;
                }
            }
        }
        if changes.priority.is_none() && changes.power.is_none() {
            Restore::Done
        } else {
            Restore::Retry
        }
    }

    pub fn set_power_tier(self, tier: PowerTier) -> bool {
        let Some(process) = self.open(PROCESS_SET_INFORMATION) else {
            return false;
        };
        let (priority, eco) = match tier {
            PowerTier::Active => (NORMAL_PRIORITY_CLASS, false),
            PowerTier::Afk => (BELOW_NORMAL_PRIORITY_CLASS, true),
            PowerTier::Ultra => (IDLE_PRIORITY_CLASS, true),
        };
        // SAFETY: The process handle is live and verified as RobloxPlayerBeta.exe.
        let prio_ok = unsafe { SetPriorityClass(process.0, priority) }.is_ok();
        let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        let power = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: bit,
            StateMask: if eco { bit } else { 0 },
        };
        let power_ok = set_power(&process, &power);
        if matches!(tier, PowerTier::Ultra) {
            let _ = self.trim();
        }
        prio_ok || power_ok
    }

    pub fn trim(self) -> bool {
        let Some(process) = self.open(PROCESS_SET_QUOTA) else {
            return false;
        };
        // SAFETY: Only a verified Roblox process opened with the quota right is trimmed.
        unsafe { K32EmptyWorkingSet(process.0) }.as_bool()
    }
}

fn same_power(a: PROCESS_POWER_THROTTLING_STATE, b: PROCESS_POWER_THROTTLING_STATE) -> bool {
    a.ControlMask == b.ControlMask && a.StateMask == b.StateMask
}

fn get_power(process: &Process) -> Option<PROCESS_POWER_THROTTLING_STATE> {
    let mut power = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    // SAFETY: This output buffer is a live power-throttling state of the advertised size.
    unsafe {
        GetProcessInformation(
            process.0,
            ProcessPowerThrottling,
            (&mut power as *mut PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .ok()?;
    Some(power)
}

fn set_power(process: &Process, power: &PROCESS_POWER_THROTTLING_STATE) -> bool {
    // SAFETY: The power structure lives through the call and matches the selected information class.
    unsafe {
        SetProcessInformation(
            process.0,
            ProcessPowerThrottling,
            (power as *const PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .is_ok()
}

#[derive(Clone, Copy)]
pub(crate) struct CpuTimes {
    idle: u64,
    total: u64,
}

impl CpuTimes {
    pub fn read() -> Option<Self> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: All three counters refer to independent writable FILETIME values.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        let ticks =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Some(Self {
            idle: ticks(idle),
            total: ticks(kernel).saturating_add(ticks(user)),
        })
    }

    pub fn utilization_since(self, previous: Self) -> Option<f64> {
        let total = self.total.checked_sub(previous.total)?;
        let idle = self.idle.checked_sub(previous.idle)?;
        (total > 0).then(|| 100.0 * (total.saturating_sub(idle) as f64 / total as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_usage_uses_deltas_including_kernel_idle_time() {
        let first = CpuTimes {
            idle: 100,
            total: 200,
        };
        let second = CpuTimes {
            idle: 120,
            total: 300,
        };
        assert_eq!(second.utilization_since(first), Some(80.0));
        assert_eq!(first.utilization_since(first), None);
        assert_eq!(first.utilization_since(second), None);
    }
}
