//! New versions of the app: found on GitHub, installed when the person says so.

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{Answer, answer};

/// The version that was found and is waiting for the person.
#[derive(Default)]
pub struct Waiting(tauri::async_runtime::Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct News {
    version: String,
    notes: Option<String>,
}

/// The new version, if there is one. A build that was not installed is updated by whoever built it.
#[tauri::command]
pub async fn find_update(app: AppHandle, waiting: State<'_, Waiting>) -> Answer<Option<News>> {
    if tauri::utils::platform::bundle_type().is_none() {
        return Ok(None);
    }
    let found = answer(async { Ok(app.updater()?.check().await?) }.await)?;
    let news = found.as_ref().map(|u| News { version: u.version.clone(), notes: u.body.clone() });
    *waiting.0.lock().await = found;
    Ok(news)
}

/// Downloads and installs it, and starts the app again. Tells how much is there, in percent.
/// The signature is checked before anything is replaced.
#[tauri::command]
pub async fn install_update(app: AppHandle, waiting: State<'_, Waiting>, progress: Channel<u64>) -> Answer<()> {
    let waiting = waiting.0.lock().await;
    let update = waiting.as_ref().ok_or("there is no new version")?;
    let mut done = 0;
    let tell = |part: usize, all: Option<u64>| {
        done += part as u64;
        if let Some(all) = all.filter(|a| *a > 0) {
            // A window that no longer listens is no reason to stop.
            let _ = progress.send((done * 100 / all).min(100));
        }
    };
    answer(update.download_and_install(tell, || {}).await.map_err(Into::into))?;
    app.restart()
}
