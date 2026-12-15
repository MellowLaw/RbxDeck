use std::{
    io::ErrorKind,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, webview::NewWindowResponse,
};
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    error::{AppError, Result},
    roblox::client::{COOKIE_NAME, LOGIN_URL, is_allowed},
    state::AppState,
};

const REPARSE_POINT: u32 = 0x400;

struct Session {
    label: String,
    profile: PathBuf,
}

pub(crate) enum Capture {
    Pending,
    Closed,
    Captured(Zeroizing<String>),
}

pub(crate) struct Login {
    root: PathBuf,
    active: Mutex<Option<Session>>,
}

impl Login {
    pub fn new(root: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&root).map_err(|_| AppError::ProfileCleanup)?;
        let login = Self {
            root,
            active: Mutex::new(None),
        };
        login.sweep()?;
        Ok(login)
    }

    fn sweep(&self) -> Result<()> {
        let metadata = self
            .root
            .symlink_metadata()
            .map_err(|_| AppError::ProfileCleanup)?;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(AppError::ProfileCleanup);
        }
        for entry in self.root.read_dir().map_err(|_| AppError::ProfileCleanup)? {
            let entry = entry.map_err(|_| AppError::ProfileCleanup)?;
            if Uuid::parse_str(&entry.file_name().to_string_lossy()).is_ok()
                && entry
                    .file_type()
                    .map_err(|_| AppError::ProfileCleanup)?
                    .is_dir()
            {
                std::fs::remove_dir_all(entry.path()).map_err(|_| AppError::ProfileCleanup)?;
            }
        }
        Ok(())
    }

    pub async fn start(&self, app: &AppHandle) -> Result<()> {
        let mut active = self.active.lock().await;
        if let Some(session) = active.as_ref() {
            if let Some(window) = app.get_webview_window(&session.label) {
                let _ = window.set_focus();
                return Err(AppError::LoginInProgress);
            }
            remove_profile(&session.profile).await?;
        }

        let id = Uuid::new_v4();
        let label = format!("roblox-login-{id}");
        let profile = self.root.join(id.to_string());
        let url = Url::parse(LOGIN_URL).map_err(|_| AppError::LoginWindow)?;
        *active = Some(Session {
            label: label.clone(),
            profile: profile.clone(),
        });
        let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
            .title("Roblox sign-in")
            .inner_size(850.0, 720.0)
            .data_directory(profile.clone())
            .incognito(true)
            .devtools(false)
            .on_navigation(is_allowed)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .build();
        let window = match window {
            Ok(window) => window,
            Err(_) => {
                remove_profile(&profile).await?;
                *active = None;
                return Err(AppError::LoginWindow);
            }
        };
        let app = app.clone();
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                let app = app.clone();
                let label = label.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app.state::<AppState>();
                    let mut active = state.login.active.lock().await;
                    if let Some(session) = active.as_ref()
                        && session.label == label
                        && remove_profile(&session.profile).await.is_ok()
                    {
                        *active = None;
                    }
                });
            }
        });
        Ok(())
    }

    pub async fn capture(&self, app: &AppHandle) -> Result<Capture> {
        let mut active = self.active.lock().await;
        let Some(session) = active.as_ref() else {
            return Ok(Capture::Closed);
        };
        let Some(window) = app.get_webview_window(&session.label) else {
            remove_profile(&session.profile).await?;
            *active = None;
            return Ok(Capture::Closed);
        };
        let url = Url::parse(LOGIN_URL).map_err(|_| AppError::LoginWindow)?;
        // WebView2 completes this synchronous wrapper on the UI thread. Invoke once
        // from a blocking worker in response to the user's Finish Login action.
        let cookie = tauri::async_runtime::spawn_blocking(move || {
            window.cookies_for_url(url).map(|cookies| {
                cookies
                    .into_iter()
                    .find(|cookie| cookie.name() == COOKIE_NAME)
                    .map(|cookie| Zeroizing::new(cookie.value().to_owned()))
            })
        })
        .await;
        let capture = match cookie {
            Ok(Ok(None)) => return Ok(Capture::Pending),
            Ok(Ok(Some(cookie))) => Ok(Capture::Captured(cookie)),
            _ => Err(AppError::LoginWindow),
        };
        // Close and remove the temporary profile before making any Roblox API requests.
        Self::close_session(app, session).await?;
        *active = None;
        capture
    }

    pub async fn cancel(&self, app: &AppHandle) -> Result<()> {
        let mut active = self.active.lock().await;
        if let Some(session) = active.as_ref() {
            Self::close_session(app, session).await?;
            *active = None;
        }
        Ok(())
    }

    async fn close_session(app: &AppHandle, session: &Session) -> Result<()> {
        if let Some(window) = app.get_webview_window(&session.label)
            && window.destroy().is_err()
            && app.get_webview_window(&session.label).is_some()
        {
            return Err(AppError::ProfileCleanup);
        }
        remove_profile(&session.profile).await
    }
}

async fn remove_profile(profile: &Path) -> Result<()> {
    // WebView2 may keep the profile open briefly after its window has been destroyed.
    for attempt in 0..=20 {
        match tokio::fs::remove_dir_all(profile).await {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) if attempt < 20 => tokio::time::sleep(Duration::from_millis(250)).await,
            Err(_) => break,
        }
    }
    Err(AppError::ProfileCleanup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_sweeps_owned_profile_directories() {
        let root = std::env::temp_dir().join(format!("rbxdeck-test-{}", Uuid::new_v4()));
        let owned = root.join(Uuid::new_v4().to_string());
        let unrelated = root.join("unrelated");
        std::fs::create_dir_all(&owned).unwrap();
        std::fs::write(owned.join("test"), "synthetic profile").unwrap();
        std::fs::create_dir(&unrelated).unwrap();
        Login::new(root.clone()).unwrap();
        assert!(!owned.exists());
        assert!(unrelated.is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }
}
