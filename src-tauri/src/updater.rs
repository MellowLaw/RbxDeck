use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{state::AppState, storage::replace_file};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: String,
    pub full_notes: String,
    pub pub_date: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateStateSnapshot {
    pub status: String,
    pub current_version: String,
    pub available: Option<UpdateInfo>,
    pub progress_percent: Option<u8>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
    pub dismissed: bool,
}

#[derive(Default, Deserialize, Serialize)]
struct UpdaterPrefs {
    skipped_version: String,
}

pub(crate) struct Updater {
    path: PathBuf,
    snapshot: Mutex<UpdateStateSnapshot>,
    pending: tokio::sync::Mutex<Option<Update>>,
}

impl Updater {
    pub fn new(current_version: String, path: PathBuf) -> Self {
        Self {
            path,
            snapshot: Mutex::new(UpdateStateSnapshot {
                status: "idle".into(),
                current_version,
                available: None,
                progress_percent: None,
                downloaded_bytes: 0,
                total_bytes: None,
                error: None,
                dismissed: false,
            }),
            pending: tokio::sync::Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> UpdateStateSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|poison| poison.into_inner().clone())
    }

    fn emit(&self, app: &AppHandle) -> UpdateStateSnapshot {
        let snap = self.snapshot();
        let _ = app.emit("app-update-state", &snap);
        snap
    }

    fn skipped_version(&self) -> String {
        fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<UpdaterPrefs>(&bytes).ok())
            .map(|p| p.skipped_version)
            .unwrap_or_default()
    }

    fn save_skipped_version(&self, version: String) {
        let prefs = UpdaterPrefs {
            skipped_version: version,
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&prefs) {
            let _ = replace_file(&self.path, &bytes);
        }
    }
}

pub(crate) fn compute_progress_percent(downloaded: u64, total: Option<u64>) -> Option<u8> {
    let total = total?;
    if total == 0 {
        return None;
    }
    let pct = ((downloaded as f64 / total as f64) * 100.0).round();
    Some(pct.clamp(0.0, 100.0) as u8)
}

pub(crate) fn friendly_update_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("404")
        || lower.contains("release json")
        || lower.contains("valid release")
        || lower.contains("not found")
    {
        return "No published release feed found yet".into();
    }
    if lower.contains("timed out") || lower.contains("dns") || lower.contains("connect") {
        return "Could not reach GitHub update feed".into();
    }
    let clean = raw.lines().next().unwrap_or(raw).trim();
    if clean.is_empty() {
        "Update check failed".into()
    } else if clean.chars().count() > 140 {
        let prefix: String = clean.chars().take(137).collect();
        format!("{prefix}...")
    } else {
        clean.to_string()
    }
}

pub(crate) fn summarize_release_notes(body: Option<&str>) -> String {
    let Some(raw) = body else {
        return String::new();
    };
    let lines: Vec<String> = raw
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim().to_string())
        .filter(|l| !l.is_empty())
        .take(2)
        .collect();
    let joined = lines.join(" — ");
    if joined.chars().count() > 120 {
        let prefix: String = joined.chars().take(117).collect();
        format!("{prefix}...")
    } else {
        joined
    }
}

pub(crate) fn format_release_notes_full(body: Option<&str>) -> String {
    let Some(raw) = body else {
        return String::new();
    };
    let normalized = raw.replace("\r\n", "\n").trim().to_string();
    if normalized.chars().count() > 4000 {
        let prefix: String = normalized.chars().take(3997).collect();
        format!("{prefix}...")
    } else {
        normalized
    }
}

async fn run_check(
    app: &AppHandle,
    updater: &Updater,
    manual: bool,
) -> Result<UpdateStateSnapshot, String> {
    {
        let mut guard = updater
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if matches!(guard.status.as_str(), "downloading" | "installing") {
            return Ok(guard.clone());
        }
        guard.status = "checking".into();
        guard.error = None;
    }
    updater.emit(app);

    let checker = app.updater().map_err(|e| e.to_string())?;
    match checker.check().await {
        Ok(Some(update)) => {
            let version = update.version.clone();
            let info = UpdateInfo {
                version: version.clone(),
                current_version: update.current_version.clone(),
                notes: summarize_release_notes(update.body.as_deref()),
                full_notes: format_release_notes_full(update.body.as_deref()),
                pub_date: update.date.map(|d| d.to_string()),
            };
            let skipped = updater.skipped_version();
            let is_skipped = !skipped.is_empty() && skipped == version;
            *updater.pending.lock().await = Some(update);
            {
                let mut guard = updater
                    .snapshot
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                guard.status = "available".into();
                guard.available = Some(info);
                guard.progress_percent = None;
                guard.downloaded_bytes = 0;
                guard.total_bytes = None;
                guard.error = None;
                guard.dismissed = !manual && is_skipped;
            }
            Ok(updater.emit(app))
        }
        Ok(None) => {
            *updater.pending.lock().await = None;
            {
                let mut guard = updater
                    .snapshot
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                guard.status = if manual {
                    "upToDate".into()
                } else {
                    "idle".into()
                };
                guard.available = None;
                guard.progress_percent = None;
                guard.downloaded_bytes = 0;
                guard.total_bytes = None;
                guard.error = None;
                guard.dismissed = false;
            }
            Ok(updater.emit(app))
        }
        Err(err) => {
            let msg = friendly_update_error(&err.to_string());
            {
                let mut guard = updater
                    .snapshot
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                if manual {
                    guard.status = "error".into();
                    guard.error = Some(msg);
                } else {
                    guard.status = "idle".into();
                    guard.error = None;
                }
            }
            Ok(updater.emit(app))
        }
    }
}

pub(crate) fn spawn_startup_check(app: AppHandle, updater: Arc<Updater>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let _ = run_check(&app, &updater, false).await;
    });
}

#[tauri::command]
pub(crate) fn updater_state(state: State<'_, AppState>) -> UpdateStateSnapshot {
    state.updater.snapshot()
}

#[tauri::command]
pub(crate) async fn updater_check(
    app: AppHandle,
    state: State<'_, AppState>,
    manual: Option<bool>,
) -> Result<UpdateStateSnapshot, String> {
    run_check(&app, &state.updater, manual.unwrap_or(true)).await
}

#[tauri::command]
pub(crate) async fn updater_install(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let updater = state.updater.clone();
    let update = {
        let existing = updater.pending.lock().await.take();
        if let Some(u) = existing {
            u
        } else {
            let checker = app.updater().map_err(|e| e.to_string())?;
            checker
                .check()
                .await
                .map_err(|e| friendly_update_error(&e.to_string()))?
                .ok_or_else(|| "No update available".to_string())?
        }
    };

    {
        let mut guard = updater
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard.status = "downloading".into();
        guard.progress_percent = Some(0);
        guard.downloaded_bytes = 0;
        guard.total_bytes = None;
        guard.error = None;
        guard.dismissed = false;
    }
    updater.emit(&app);

    let downloaded = Arc::new(AtomicU64::new(0));
    let last_emitted_pct = Arc::new(AtomicU8::new(0));
    let updater_dl = updater.clone();
    let app_dl = app.clone();
    let downloaded_cb = downloaded.clone();
    let last_pct_cb = last_emitted_pct.clone();

    let updater_done = updater.clone();
    let app_done = app.clone();

    let install_res = update
        .download_and_install(
            move |chunk_len, total_len| {
                let cur = downloaded_cb.fetch_add(chunk_len as u64, Ordering::SeqCst)
                    + chunk_len as u64;
                let pct = compute_progress_percent(cur, total_len);
                let prev = last_pct_cb.load(Ordering::Relaxed);
                let should_emit = match pct {
                    Some(p) => p == 100 || p.saturating_sub(prev) >= 2,
                    None => true,
                };
                if should_emit {
                    if let Some(p) = pct {
                        last_pct_cb.store(p, Ordering::Relaxed);
                    }
                    {
                        let mut guard = updater_dl
                            .snapshot
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        guard.downloaded_bytes = cur;
                        guard.total_bytes = total_len;
                        guard.progress_percent = pct;
                    }
                    updater_dl.emit(&app_dl);
                }
            },
            move || {
                {
                    let mut guard = updater_done
                        .snapshot
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    guard.status = "installing".into();
                    guard.progress_percent = Some(100);
                }
                updater_done.emit(&app_done);
            },
        )
        .await;

    match install_res {
        Ok(()) => {
            state.optimizer.shutdown();
            app.restart();
        }
        Err(err) => {
            let msg = friendly_update_error(&err.to_string());
            {
                let mut guard = updater
                    .snapshot
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                guard.status = "error".into();
                guard.error = Some(msg.clone());
            }
            updater.emit(&app);
            Err(msg)
        }
    }
}

#[tauri::command]
pub(crate) fn updater_dismiss(app: AppHandle, state: State<'_, AppState>) -> UpdateStateSnapshot {
    {
        let mut guard = state
            .updater
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard.dismissed = true;
    }
    state.updater.emit(&app)
}

#[tauri::command]
pub(crate) fn updater_skip(app: AppHandle, state: State<'_, AppState>) -> UpdateStateSnapshot {
    let version = state
        .updater
        .snapshot()
        .available
        .map(|a| a.version)
        .unwrap_or_default();
    if !version.is_empty() {
        state.updater.save_skipped_version(version);
    }
    {
        let mut guard = state
            .updater
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard.dismissed = true;
    }
    state.updater.emit(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_bounded_progress_percentages() {
        assert_eq!(compute_progress_percent(0, None), None);
        assert_eq!(compute_progress_percent(100, Some(0)), None);
        assert_eq!(compute_progress_percent(500, Some(1000)), Some(50));
        assert_eq!(compute_progress_percent(1200, Some(1000)), Some(100));
    }

    #[test]
    fn maps_release_errors_and_notes_cleanly() {
        assert_eq!(
            friendly_update_error("Could not fetch a valid release JSON from the remote: 404"),
            "No published release feed found yet"
        );
        assert_eq!(
            friendly_update_error("error sending request: timed out"),
            "Could not reach GitHub update feed"
        );
        assert_eq!(
            summarize_release_notes(Some("## RbxDeck v0.2.0\n\n- Improved cards\n- Bug fixes")),
            "RbxDeck v0.2.0 — - Improved cards"
        );
        assert_eq!(
            format_release_notes_full(Some("## RbxDeck v0.2.0\r\n- Fix 1\r\n- Fix 2")),
            "## RbxDeck v0.2.0\n- Fix 1\n- Fix 2"
        );
        assert_eq!(summarize_release_notes(None), "");
    }
}
