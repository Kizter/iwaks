//! Commands for the download queue (issue #49). The queue itself is in
//! `iwaks-extensions`; its events reach the page as `downloads-changed` and
//! `download-progress`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use iwaks_extensions::downloads::{Event, Item, Queue};
use iwaks_extensions::runner::{Choice, Runner};
use iwaks_library::downloads::NewDownload;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{open_lib, read_setting, AppState};

/// Where songs are saved; absent means `Music\Iwaks`.
pub const SETTING_FOLDER: &str = "downloads.folder";

pub fn start(app: &AppHandle, db_path: &Path, runner: &Arc<Runner>) -> Arc<Queue> {
    let app = app.clone();
    let notify = move |event| {
        let _ = match event {
            Event::Changed => app.emit("downloads-changed", ()),
            Event::Progress(progress) => app.emit("download-progress", progress),
        };
    };
    let runner = Arc::clone(runner);
    Arc::new(Queue::start(db_path.into(), runner, Box::new(notify)))
}

fn folder(app: &AppHandle, db_path: &Path) -> Result<PathBuf, String> {
    let chosen = read_setting(db_path, SETTING_FOLDER).map(PathBuf::from);
    if let Some(folder) = chosen.filter(|f| f.is_absolute()) {
        return Ok(folder);
    }
    let music = app.path().audio_dir();
    music
        .map(|music| music.join("Iwaks"))
        .map_err(|_| "Windows has no Music folder for this user.".into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    extension_id: String,
    song_id: String,
    option_id: String,
    quality: String,
    title: String,
    artist: Option<String>,
    album: Option<String>,
    cover_url: Option<String>,
}

/// The qualities a song can be downloaded in.
#[tauri::command]
pub async fn get_download_options(
    extension_id: String,
    song_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<Choice>, String> {
    let queue = Arc::clone(&state.downloads);
    crate::extensions::waiting(move || Ok(queue.resolve(&extension_id, &song_id)?.options)).await
}

/// Returns the id of the download.
#[tauri::command(async)]
pub fn add_download(
    app: AppHandle,
    song: Wanted,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    let folder = folder(&app, &state.db_path)?;
    let song = NewDownload {
        extension_id: song.extension_id,
        song_id: song.song_id,
        option_id: song.option_id,
        quality: song.quality,
        title: song.title,
        artist: song.artist,
        album: song.album,
        cover_url: song.cover_url,
        folder: folder.to_string_lossy().into_owned(),
    };
    state.downloads.add(&song).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn get_downloads(state: State<'_, AppState>) -> Result<Vec<Item>, String> {
    state.downloads.list().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn cancel_download(id: i64, state: State<'_, AppState>) -> Result<(), String> {
    state.downloads.cancel(id).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn retry_download(id: i64, state: State<'_, AppState>) -> Result<(), String> {
    state.downloads.retry(id).map_err(|e| e.to_string())
}

/// Take a finished, failed or cancelled song off the list.
#[tauri::command(async)]
pub fn dismiss_download(id: i64, state: State<'_, AppState>) -> Result<(), String> {
    state.downloads.dismiss(id).map_err(|e| e.to_string())
}

/// Extension and song id of what was downloaded and is still in the library.
#[tauri::command(async)]
pub fn get_downloaded_songs(state: State<'_, AppState>) -> Result<Vec<(String, String)>, String> {
    open_lib(&state)?
        .downloaded_songs()
        .map_err(|e| e.to_string())
}
