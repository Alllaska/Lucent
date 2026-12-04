//! Silent self-update from GitHub Releases (`latest.json`, signed with the Tauri updater key).
//!
//! One check 10 s after start, then every 6 h, and on demand from Settings (`check_for_update`). A newer release is
//! downloaded, the native taskbar is restored (invariant 2), then the passive NSIS installer replaces the exe and
//! relaunches lucent. A dev / cargo build (`debug_assertions`) never checks on its own and never installs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::AppState;
use crate::win32::taskbar::{self, TaskbarMode};
use crate::win32::window_manager;

const FIRST_CHECK: Duration = Duration::from_secs(10);
const EVERY: Duration = Duration::from_secs(6 * 3600);
/// One check (and install) at a time: the loop and the Settings button share it.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn start(app: AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if let Err(err) = check(&app).await {
                crate::win32::exit_log(&format!("update check failed: {err}"));
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// `None`: this is the latest version. `Some(version)`: that release is downloading and installs on its own.
pub async fn check(app: &AppHandle) -> Result<Option<String>, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("an update check is already running".into());
    }
    let found = match app.updater() {
        Ok(updater) => updater.check().await.map_err(|e| e.to_string()),
        Err(err) => Err(err.to_string()),
    };
    let update = match found {
        Ok(Some(update)) if !cfg!(debug_assertions) => update,
        other => {
            BUSY.store(false, Ordering::SeqCst);
            return other.map(|u| u.map(|u| u.version));
        }
    };
    let version = update.version.clone();
    crate::win32::exit_log(&format!("update: installing {version}"));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = install(&app, update).await {
            crate::win32::exit_log(&format!("update install failed: {err}"));
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    Ok(Some(version))
}

async fn install(app: &AppHandle, update: Update) -> tauri_plugin_updater::Result<()> {
    let result = update.download_and_install(|_, _| {}, || crate::win32::taskbar::restore_for_exit()).await;
    if result.is_err() && taskbar::quitting() {
        // The installer never took over (an antivirus blocked it, the download was refused...) and Lucent keeps
        // running: hand the taskbar back to the user's mode instead of leaving Windows' bar out next to the dock,
        // unable to hide it again until the next start (#13).
        taskbar::cancel_quit();
        let mode = app.state::<AppState>().settings.read().taskbar_mode.clone();
        taskbar::apply(TaskbarMode::parse(&mode));
        window_manager::layout_windows(app);
    }
    result
}
