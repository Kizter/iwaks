//! Commands behind the Repo page (issue #45) and extension results on the
//! Search page (issue #47).
//!
//! Those that download are `async`, which here means "not on the main thread":
//! the window stays responsive while they wait for a server.

use std::path::Path;
use std::sync::{Arc, Mutex};

use iwaks_extensions::runner::{self, Feed, Runner, SearchPage};
use iwaks_extensions::store::{self, Pending, Repo, SettingState};
use iwaks_extensions::{ExtensionError, Manifest, Url, Version};
use iwaks_library::db::Library;
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::{open_lib, AppState};

/// The checked package whose permissions are on screen, if any.
pub type PendingSlot = Mutex<Option<Pending>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    repos: Vec<Repo>,
    installed: Vec<InstalledView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstalledView {
    manifest: Manifest,
    repo_url: String,
    /// `data:` URL.
    icon: Option<String>,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingView {
    manifest: Manifest,
    repo_url: String,
    icon: Option<String>,
    /// The installed version it would replace.
    replaces: Option<Manifest>,
}

fn app_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo only accepts valid versions")
}

fn text(e: ExtensionError) -> String {
    e.to_string()
}

fn png_url(png: Vec<u8>) -> String {
    data_url("image/png", png)
}

fn data_url(kind: &str, bytes: Vec<u8>) -> String {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{kind};base64,{data}")
}

/// Stands for the folder written by `npm run test-repo`, in debug builds only.
/// `.invalid` can never be a real domain.
#[cfg(debug_assertions)]
const TEST_HOST: &str = "iwaks-test.invalid";

fn fetch(url: &Url, limit: usize) -> Result<Vec<u8>, ExtensionError> {
    #[cfg(debug_assertions)]
    if url.host_str() == Some(TEST_HOST) {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/test-repo");
        let file = url.path_segments().and_then(|mut p| p.next_back());
        return std::fs::read(format!("{folder}/{}", file.unwrap_or_default()))
            .map_err(|_| ExtensionError::Download("run `npm run test-repo` first".into()));
    }
    store::download(url, limit)
}

#[tauri::command]
pub fn get_extensions(state: State<'_, AppState>) -> Result<Overview, String> {
    let library = open_lib(&state)?;
    let installed = store::installed(&library).map_err(text)?;
    Ok(Overview {
        repos: store::repos(&library, &app_version()).map_err(text)?,
        installed: installed
            .into_iter()
            .map(|i| InstalledView {
                manifest: i.manifest,
                repo_url: i.repo_url,
                icon: i.icon.map(png_url),
                enabled: i.enabled,
            })
            .collect(),
    })
}

/// Add the repo at the address the user typed.
#[tauri::command(async)]
pub fn add_repo(address: String, state: State<'_, AppState>) -> Result<(), String> {
    store::add_repo(&open_lib(&state)?, &address, &fetch)
        .map(|_| ())
        .map_err(text)
}

/// Download a known repo's list again, to see new versions.
#[tauri::command(async)]
pub fn refresh_repo(url: String, state: State<'_, AppState>) -> Result<(), String> {
    let url = Url::parse(&url).map_err(|_| text(ExtensionError::BadAddress))?;
    store::refresh_repo(&open_lib(&state)?, &url, &fetch).map_err(text)
}

#[tauri::command]
pub fn remove_repo(url: String, state: State<'_, AppState>) -> Result<(), String> {
    open_lib(&state)?
        .remove_repo(&url)
        .map_err(|e| e.to_string())
}

/// Download and check an extension, and say what it asks for.
#[tauri::command(async)]
pub fn prepare_extension(
    repo_url: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<PendingView, String> {
    let library = open_lib(&state)?;
    let pending = store::prepare(&library, &repo_url, &id, &app_version(), &fetch).map_err(text)?;
    let view = PendingView {
        manifest: pending.package.manifest.clone(),
        repo_url: pending.repo_url.clone(),
        icon: pending.package.icon.clone().map(png_url),
        replaces: pending.replaces.clone(),
    };
    *slot(&state) = Some(pending);
    Ok(view)
}

/// Install the package shown last. `id` and `version` say what the user agreed
/// to, so nothing else can be installed in its place.
#[tauri::command]
pub fn install_extension(
    id: String,
    version: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut slot = slot(&state);
    let pending = slot
        .as_ref()
        .filter(|p| {
            let manifest = &p.package.manifest;
            manifest.id.as_str() == id && manifest.version.to_string() == version
        })
        .ok_or_else(|| text(ExtensionError::NotFound))?;
    store::install(&mut open_lib(&state)?, pending).map_err(text)?;
    *slot = None;
    Ok(())
}

fn slot<'a>(state: &'a State<'_, AppState>) -> std::sync::MutexGuard<'a, Option<Pending>> {
    state
        .pending_extension
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
pub fn set_extension_enabled(
    id: String,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    open_lib(&state)?
        .set_extension_enabled(&id, enabled)
        .map_err(|e| e.to_string())
}

/// Remove an extension with its settings and data.
#[tauri::command]
pub fn remove_extension(id: String, state: State<'_, AppState>) -> Result<(), String> {
    open_lib(&state)?
        .remove_extension(&id)
        .map_err(|e| e.to_string())?;
    Runner::forget_sessions(&id)
        .map_err(|e| format!("The extension is removed, but its saved session is not: {e}"))
}

/// Secrets only say whether they are set.
#[tauri::command]
pub fn get_extension_settings(
    id: String,
    state: State<'_, AppState>,
) -> Result<Vec<SettingState>, String> {
    store::settings(&open_lib(&state)?, &id).map_err(text)
}

#[tauri::command]
pub fn set_extension_setting(
    id: String,
    key: String,
    value: Value,
    state: State<'_, AppState>,
) -> Result<(), String> {
    store::set_setting(&open_lib(&state)?, &id, &key, &value).map_err(text)
}

// ---------- searching (issue #47) ----------

/// Several of these run at once and each may wait half a minute, so they get
/// threads meant for waiting.
pub async fn waiting<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

fn open(db_path: &Path) -> Result<Library, String> {
    Library::open(&db_path.to_string_lossy()).map_err(|e| e.to_string())
}

/// Ask one extension for a page of results; pages start at 1.
#[tauri::command]
pub async fn search_extension(
    id: String,
    query: String,
    page: u32,
    state: State<'_, AppState>,
) -> Result<SearchPage, String> {
    let db_path = state.db_path.clone();
    let runner = Arc::clone(&state.extension_runner);
    waiting(move || {
        let extension = store::load(&open(&db_path)?, &id).map_err(text)?;
        let before = extension.storage.clone();
        let (page, storage) = runner
            .search(extension, &query, page)
            .map_err(|e| e.to_string())?;
        if storage != before {
            store::save_changes(&open(&db_path)?, &id, &before, &storage).map_err(text)?;
        }
        Ok(page)
    })
    .await
}

/// What an extension suggests, or what is in the album, playlist, artist or
/// category `item_id`.
#[tauri::command]
pub async fn browse_extension(
    id: String,
    kind: Option<String>,
    item_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Feed, String> {
    let db_path = state.db_path.clone();
    let runner = Arc::clone(&state.extension_runner);
    waiting(move || {
        let extension = store::load(&open(&db_path)?, &id).map_err(text)?;
        let before = extension.storage.clone();
        let inside = kind.as_deref().zip(item_id.as_deref());
        let (feed, storage) = runner
            .browse(extension, inside)
            .map_err(|e| e.to_string())?;
        if storage != before {
            store::save_changes(&open(&db_path)?, &id, &before, &storage).map_err(text)?;
        }
        Ok(feed)
    })
    .await
}

/// Open the page where the user proves to be human, for an extension that needs
/// it, and wait until they did.
#[tauri::command]
pub async fn verify_extension(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let db_path = state.db_path.clone();
    waiting(move || {
        let manifest = store::load(&open(&db_path)?, &id).map_err(text)?.manifest;
        Runner::verify(&manifest)
    })
    .await
}

/// A result's cover as a `data:` URL. Fetched here because the page itself may
/// not contact anyone.
#[tauri::command]
pub async fn get_extension_cover(
    id: String,
    url: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let db_path = state.db_path.clone();
    waiting(move || {
        let manifest = store::load(&open(&db_path)?, &id).map_err(text)?.manifest;
        let url = Url::parse(&url).map_err(|_| text(ExtensionError::BadAddress))?;
        let picture = runner::cover(&manifest, &url).map_err(|e| e.to_string())?;
        Ok(picture.map(|(kind, bytes)| data_url(kind, bytes)))
    })
    .await
}
