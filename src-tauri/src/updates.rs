//! Updates from the project's GitHub releases.
//!
//! The updater only accepts an installer signed with the key whose public half is in `tauri.conf.json`.

use serde::Serialize;
use std::sync::Mutex;
use tauri::{ipc::Channel, AppHandle, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

/// The update found last, waiting for the user's decision.
#[derive(Default)]
pub struct Found(Mutex<Option<Update>>);

#[derive(Clone, Serialize)]
pub struct Info {
    version: String,
    notes: String,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    done: u64,
    total: Option<u64>,
}

fn explain(e: Error) -> String {
    match e {
        Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) => {
            "Подпись обновления не совпала, файл отброшен. Установка не начиналась.".into()
        }
        Error::ReleaseNotFound => "На GitHub не нашлось сведений об обновлении.".into(),
        Error::Reqwest(_) | Error::Network(_) => format!("Не удалось связаться с GitHub: {e}"),
        e => format!("Обновление не удалось: {e}"),
    }
}

/// Asks GitHub for a newer version; `None` means this one is the latest.
#[tauri::command]
pub async fn update_check(app: AppHandle, found: State<'_, Found>) -> Result<Option<Info>, String> {
    let update = app.updater().map_err(explain)?.check().await.map_err(explain)?;
    let info = update.as_ref().map(|u| Info { version: u.version.clone(), notes: u.body.clone().unwrap_or_default() });
    *found.0.lock().expect("update lock poisoned") = update;
    Ok(info)
}

/// Downloads the found update, checks its signature and starts the installer, which closes and reopens Lumi.
#[tauri::command]
pub async fn update_install(found: State<'_, Found>, on_progress: Channel<Progress>) -> Result<(), String> {
    // Taking it out also stops a second click from starting a second installer.
    let update = found.0.lock().expect("update lock poisoned").take().ok_or("Сначала проверьте обновления")?;
    let mut done = 0;
    let result = update
        .download_and_install(
            |chunk, total| {
                done += chunk as u64;
                let _ = on_progress.send(Progress { done, total });
            },
            || {},
        )
        .await;
    if result.is_err() {
        *found.0.lock().expect("update lock poisoned") = Some(update);
    }
    result.map_err(explain)
}
