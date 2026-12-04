//! Silent self-update from GitHub Releases (`latest.json`, signed with the Tauri updater key).
//!
//! One check 10 s after start, then every 6 h. A newer release is downloaded, the native taskbar is
//! restored (invariant 2), then the passive NSIS installer replaces the exe and relaunches lucent.
//! Never runs from a dev / cargo build (`debug_assertions`).

use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::AppState;
use crate::win32::taskbar::{self, TaskbarMode};
use crate::win32::window_manager;

const FIRST_CHECK: Duration = Duration::from_secs(10);
const EVERY: Duration = Duration::from_secs(6 * 3600);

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

async fn check(app: &AppHandle) -> tauri_plugin_updater::Result<()> {
    let Some(update) = app.updater()?.check().await? else { return Ok(()) };
    crate::win32::exit_log(&format!("update: installing {}", update.version));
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
