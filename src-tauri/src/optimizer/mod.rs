mod nvapi;
mod roblox_xml;

use crate::{
    error::{AppError, Result},
    sessions::LayoutOptions,
    storage::replace_file,
    win32::{
        affinity,
        audio::{self, AudioState},
        hardware::{self, HardwareInfo},
        job::CpuLimiter,
        process::{Changes, PlayerId, PowerTier, Priority, Restore},
        windows::players,
    },
};
use roblox_xml::Preset;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub fps: Option<u32>,
    pub background_fps: Option<u32>,
    pub auto_enable_on_launch: bool,
    pub cpu_cap_percent: Option<u8>,
    pub pin_background_cores: bool,
    xml_preset: bool,
    eco_qos: bool,
    priority: Priority,
    auto_mute: bool,
    trim_secs: u32,
    ram_guard_percent: u8,
    pub layout: LayoutOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fps: None,
            background_fps: None,
            auto_enable_on_launch: true,
            cpu_cap_percent: Some(10),
            pin_background_cores: true,
            xml_preset: false,
            eco_qos: true,
            priority: Priority::BelowNormal,
            auto_mute: true,
            trim_secs: 60,
            ram_guard_percent: 88,
            layout: LayoutOptions::default(),
        }
    }
}

impl Settings {
    fn valid(&self) -> bool {
        self.fps.is_none_or(|fps| (5..=240).contains(&fps))
            && self
                .background_fps
                .is_none_or(|fps| (20..=200).contains(&fps))
            && self
                .cpu_cap_percent
                .is_none_or(|cap| (5..=50).contains(&cap))
            && matches!(self.trim_secs, 0 | 60 | 120)
            && (75..=95).contains(&self.ram_guard_percent)
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    pub active: bool,
    driver_note: &'static str,
    xml_note: &'static str,
    pub fps_saved: Option<u32>,
    pub bg_fps_saved: Option<u32>,
    pub ram_guard_percent: u8,
    optimized_processes: usize,
    muted_sessions: usize,
    audio_ready: bool,
    restore_pending: bool,
    hardware: HardwareInfo,
}

#[derive(Serialize)]
pub(crate) struct SettingsDto {
    pub preferences: Settings,
    status: Status,
}

struct Runtime {
    preferences: Settings,
    active: bool,
    driver_note: &'static str,
    xml_note: &'static str,
    fps_saved: Option<u32>,
    bg_fps_saved: Option<u32>,
    processes: HashMap<PlayerId, Changes>,
    power_overrides: HashMap<PlayerId, PowerTier>,
    mute_overrides: HashMap<PlayerId, bool>,
    cpu_limiter: CpuLimiter,
    pinned_affinity: HashSet<PlayerId>,
    hardware: HardwareInfo,
    audio: AudioState,
    audio_ready: bool,
    restore_pending: bool,
    last_trim: Instant,
    closing: bool,
}

pub(crate) struct Optimizer {
    preferences: PathBuf,
    driver_journal: PathBuf,
    xml: Preset,
    runtime: Mutex<Runtime>,
}

impl Optimizer {
    pub fn new(roaming: &Path, local: &Path) -> Self {
        let preferences = roaming.join("optimizer.json");
        let backups = roaming.join("backups");
        let driver_journal = backups.join("nvapi-fps.json");
        let xml = Preset::new(local, backups);
        let saved = fs::read(&preferences)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .filter(Settings::valid)
            .unwrap_or_default();
        let restore_pending = driver_journal.exists() || xml.pending();
        Self {
            preferences,
            driver_journal,
            xml,
            runtime: Mutex::new(Runtime {
                preferences: saved,
                active: false,
                driver_note: "Off",
                xml_note: "Off",
                fps_saved: None,
                bg_fps_saved: None,
                processes: HashMap::new(),
                power_overrides: HashMap::new(),
                mute_overrides: HashMap::new(),
                cpu_limiter: CpuLimiter::default(),
                pinned_affinity: HashSet::new(),
                hardware: hardware::probe_hardware(),
                audio: AudioState::default(),
                audio_ready: true,
                restore_pending,
                last_trim: Instant::now(),
                closing: false,
            }),
        }
    }

    pub fn start(self: &Arc<Self>) {
        let optimizer = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(3));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let Some(optimizer) = optimizer.upgrade() else {
                    break;
                };
                if optimizer
                    .runtime
                    .try_lock()
                    .is_ok_and(|state| state.active || state.restore_pending)
                {
                    let _ = tauri::async_runtime::spawn_blocking(move || optimizer.tick()).await;
                }
            }
        });
    }

    pub fn get(&self) -> Result<SettingsDto> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::OptimizerSettings)?;
        Ok(SettingsDto {
            preferences: runtime.preferences.clone(),
            status: runtime.status(),
        })
    }

    pub fn status(&self) -> Result<Status> {
        self.runtime
            .lock()
            .map(|runtime| runtime.status())
            .map_err(|_| AppError::OptimizerSettings)
    }

    pub fn update(&self, settings: Settings, enable: bool) -> Result<SettingsDto> {
        if !settings.valid() {
            return Err(AppError::OptimizerRange);
        }
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::OptimizerSettings)?;
        if runtime.closing || !self.restore_locked(&mut runtime) {
            return Err(AppError::OptimizerRestore);
        }
        let json = serde_json::to_vec_pretty(&settings).map_err(|_| AppError::OptimizerSettings)?;
        replace_file(&self.preferences, &json).map_err(|_| AppError::OptimizerSettings)?;
        runtime.preferences = settings;
        runtime.active = enable;
        runtime.last_trim = Instant::now();
        if enable {
            if runtime.preferences.fps.is_some() || runtime.preferences.background_fps.is_some() {
                if !runtime.hardware.has_nvidia {
                    runtime.fps_saved = None;
                    runtime.bg_fps_saved = None;
                    runtime.driver_note =
                        "No NVIDIA GPU detected — CPU Hard Cap, EcoQoS & Core Pinning apply on all GPUs.";
                } else {
                    let saved = self
                        .driver_journal
                        .parent()
                        .is_some_and(|parent| fs::create_dir_all(parent).is_ok());
                    let (fg_applied, bg_applied, note) = if saved {
                        nvapi::apply(
                            &self.driver_journal,
                            runtime.preferences.fps,
                            runtime.preferences.background_fps,
                        )
                    } else {
                        (
                            false,
                            false,
                            "The NVIDIA recovery file could not be prepared.",
                        )
                    };
                    runtime.fps_saved = fg_applied.then_some(runtime.preferences.fps).flatten();
                    runtime.bg_fps_saved = bg_applied
                        .then_some(runtime.preferences.background_fps)
                        .flatten();
                    runtime.driver_note = note;
                }
            }
            if runtime.preferences.xml_preset {
                runtime.xml_note = self
                    .xml
                    .apply(runtime.preferences.fps, runtime.preferences.auto_mute);
            }
            runtime.refresh();
        }
        Ok(SettingsDto {
            preferences: runtime.preferences.clone(),
            status: runtime.status(),
        })
    }

    pub fn ensure_enabled_for_launch(&self) {
        let should_enable = self
            .runtime
            .lock()
            .ok()
            .filter(|rt| !rt.active && !rt.closing && rt.preferences.auto_enable_on_launch)
            .map(|rt| rt.preferences.clone());
        if let Some(settings) = should_enable {
            let _ = self.update(settings, true);
        }
    }

    pub fn toggle_afk_boost(&self) -> Result<bool> {
        let (is_active, prefs) = {
            let rt = self
                .runtime
                .lock()
                .map_err(|_| AppError::OptimizerSettings)?;
            (rt.active, rt.preferences.clone())
        };
        if is_active {
            let _ = self.restore()?;
            Ok(false)
        } else {
            let _ = self.update(prefs, true)?;
            Ok(true)
        }
    }

    pub fn set_session_power(&self, player: PlayerId, tier: PowerTier) -> Result<()> {
        if !player.set_power_tier(tier) {
            return Err(AppError::SessionMissing);
        }
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::OptimizerSettings)?;
        let topo = affinity::topology();
        match tier {
            PowerTier::Active => {
                let _ = runtime.cpu_limiter.set_cap(player, None);
                if runtime.pinned_affinity.remove(&player) {
                    let _ = affinity::set_affinity(player, topo.full_mask);
                }
            }
            PowerTier::Afk => {
                let cap = runtime.preferences.cpu_cap_percent.or(Some(15));
                let _ = runtime.cpu_limiter.set_cap(player, cap);
                if runtime.preferences.pin_background_cores
                    && let Some(bg_mask) = topo.bg_mask
                    && affinity::set_affinity(player, bg_mask)
                {
                    runtime.pinned_affinity.insert(player);
                }
            }
            PowerTier::Ultra => {
                let _ = runtime.cpu_limiter.set_cap(player, Some(5));
                if runtime.preferences.pin_background_cores
                    && let Some(bg_mask) = topo.bg_mask
                    && affinity::set_affinity(player, bg_mask)
                {
                    runtime.pinned_affinity.insert(player);
                }
            }
        }
        runtime.power_overrides.retain(|id, _| id.is_current());
        runtime.power_overrides.insert(player, tier);
        Ok(())
    }

    pub fn set_session_mute(&self, player: PlayerId, muted: bool) -> Result<()> {
        let _ = audio::set_pid_mute(player, muted);
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::OptimizerSettings)?;
        runtime.mute_overrides.retain(|id, _| id.is_current());
        runtime.mute_overrides.insert(player, muted);
        Ok(())
    }

    pub fn power_tier_of(&self, player: PlayerId) -> PowerTier {
        let Ok(runtime) = self.runtime.lock() else {
            return PowerTier::Active;
        };
        if let Some(tier) = runtime.power_overrides.get(&player).copied() {
            return tier;
        }
        if !runtime.active {
            return PowerTier::Active;
        }
        match (runtime.preferences.eco_qos, runtime.preferences.priority) {
            (true, Priority::Idle) => PowerTier::Ultra,
            (true, _) | (false, Priority::BelowNormal | Priority::Idle) => PowerTier::Afk,
            (false, Priority::Original) => PowerTier::Active,
        }
    }

    pub fn restore(&self) -> Result<SettingsDto> {
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| AppError::OptimizerSettings)?;
        self.restore_locked(&mut runtime);
        Ok(SettingsDto {
            preferences: runtime.preferences.clone(),
            status: runtime.status(),
        })
    }

    pub fn shutdown(&self) {
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.closing = true;
            self.restore_locked(&mut runtime);
        }
    }

    fn restore_locked(&self, runtime: &mut Runtime) -> bool {
        runtime.active = false;
        runtime.fps_saved = None;
        runtime.bg_fps_saved = None;
        runtime.power_overrides.clear();
        runtime.mute_overrides.clear();
        runtime.cpu_limiter.release_all();
        let full_mask = affinity::topology().full_mask;
        for player in runtime.pinned_affinity.drain() {
            let _ = affinity::set_affinity(player, full_mask);
        }
        let driver = nvapi::restore(&self.driver_journal);
        let xml = self.xml.restore();
        runtime.driver_note = if driver {
            "Off"
        } else {
            "Driver profile restore is pending."
        };
        runtime.xml_note = if xml {
            "Off"
        } else {
            "Close Roblox to restore its settings file."
        };
        runtime
            .processes
            .retain(|id, changes| matches!(id.restore(changes), Restore::Retry));
        let audio = runtime.audio.restore();
        runtime.restore_pending = !(driver && xml && runtime.processes.is_empty() && audio);
        !runtime.restore_pending
    }

    fn tick(&self) {
        if let Ok(mut runtime) = self.runtime.lock() {
            if runtime.closing {
                return;
            }
            if runtime.active {
                runtime.refresh();
            } else if runtime.restore_pending {
                self.restore_locked(&mut runtime);
            }
        }
    }
}

impl Runtime {
    fn status(&self) -> Status {
        Status {
            active: self.active,
            driver_note: self.driver_note,
            xml_note: self.xml_note,
            fps_saved: self.fps_saved,
            bg_fps_saved: self.bg_fps_saved,
            ram_guard_percent: self.preferences.ram_guard_percent,
            optimized_processes: self
                .processes
                .values()
                .filter(|changes| changes.is_applied())
                .count(),
            muted_sessions: self.audio.count(),
            audio_ready: self.audio_ready,
            restore_pending: self.restore_pending,
            hardware: self.hardware.clone(),
        }
    }

    fn refresh(&mut self) {
        let Ok(windows) = players(false) else {
            return;
        };
        self.processes.retain(|id, _| id.is_current());
        self.power_overrides.retain(|id, _| id.is_current());
        self.mute_overrides.retain(|id, _| id.is_current());
        self.cpu_limiter.retain_alive();
        self.pinned_affinity.retain(|id| id.is_current());
        let topo = affinity::topology();
        let interval = self.preferences.trim_secs;
        let trim =
            interval != 0 && self.last_trim.elapsed() >= Duration::from_secs(u64::from(interval));
        if trim {
            self.last_trim = Instant::now();
        }
        let mut audio_players = HashMap::new();
        for window in windows {
            let id = window.process_id();
            let settings = &self.preferences;
            if !self.power_overrides.contains_key(&id) {
                if (settings.eco_qos || settings.priority != Priority::Original)
                    && let std::collections::hash_map::Entry::Vacant(entry) =
                        self.processes.entry(id)
                    && let Some(changes) = id.apply(settings.eco_qos, settings.priority)
                {
                    entry.insert(changes);
                }
                if settings.cpu_cap_percent.is_some() {
                    let _ = self.cpu_limiter.set_cap(id, settings.cpu_cap_percent);
                }
                if settings.pin_background_cores
                    && let Some(bg_mask) = topo.bg_mask
                    && !self.pinned_affinity.contains(&id)
                    && affinity::set_affinity(id, bg_mask)
                {
                    self.pinned_affinity.insert(id);
                }
            }
            if trim && window.minimized && window.is_minimized_now() {
                id.trim();
            }
            if settings.auto_mute && self.mute_overrides.get(&id).copied() != Some(false) {
                audio_players.insert(id.pid, id);
            }
        }
        if self.preferences.auto_mute {
            self.audio_ready = self.audio.refresh(&audio_players);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_keep_opt_in_layers_off_and_validate_bounds() {
        let settings = Settings::default();
        assert!(settings.valid());
        assert_eq!(settings.fps, None);
        assert!(!settings.xml_preset);
        assert!(
            !Settings {
                fps: Some(4),
                ..settings.clone()
            }
            .valid()
        );
        assert!(
            Settings {
                fps: Some(240),
                ..settings.clone()
            }
            .valid()
        );
        assert!(
            !Settings {
                ram_guard_percent: 96,
                ..settings
            }
            .valid()
        );
    }
}
