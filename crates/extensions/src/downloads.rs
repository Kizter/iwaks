//! The download queue (issue #49).
//!
//! The database says what is waiting; only this process knows what is running.
//! So nothing has to be repaired after a crash: what was running is still
//! waiting, and its `.part` file says how far it got.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Seek, SeekFrom, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use iwaks_core::track::TagEdits;
use iwaks_library::db::{Library, LibraryError};
use iwaks_library::downloads::{DownloadRow, DownloadState, NewDownload};
use iwaks_library::scan::{add_file, WORKSPACE_PREFIX};
use iwaks_log::Level;
use iwaks_tags::fill::fill_missing;
use iwaks_tags::read::read_unnamed;
use serde::Serialize;

use crate::net::{Download, NetError, Network, Request};
use crate::place::{claim, place_for};
use crate::runner::{self, Choice, Resolved, Runner};
use crate::sandbox::{CallError, Received, Report, Storage};
use crate::store;
use crate::{ExtensionError, Manifest};

const AT_ONCE: usize = 3;
/// Attempts that get no further before giving up.
const MAX_ATTEMPTS: u32 = 3;
const PAUSE: Duration = Duration::from_secs(2);
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// The file is forced onto the disk each time it grew by this much. After a
/// power cut the rest may be zeros, so continuing starts at such a step.
const STEP: u64 = 4 * 1024 * 1024;
/// The longest hi-res concerts are about 2 GB.
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// A scan of a large folder can keep the database to itself for a while.
const DATABASE_TIME: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The list is different now.
    Changed,
    Progress(Progress),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: i64,
    pub received: u64,
    pub total: Option<u64>,
    /// For a file in many pieces, whose size nobody says.
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Queued,
    Downloading,
    Checking,
    Saved,
    Failed,
    Cancelled,
}

/// A download as the user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    #[serde(flatten)]
    pub progress: Progress,
    pub extension_id: String,
    pub song_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub quality: String,
    pub phase: Phase,
    pub error: Option<String>,
    /// In the library.
    pub track_id: Option<i64>,
}

/// One running download.
#[derive(Default)]
struct Job {
    cancelled: Arc<AtomicBool>,
    checking: AtomicBool,
    received: AtomicU64,
    /// 0 while it is not known.
    total: AtomicU64,
    /// The same.
    percent: AtomicU8,
}

impl Job {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn progress(&self, id: i64) -> Progress {
        Progress {
            id,
            received: self.received.load(Ordering::Relaxed),
            total: Some(self.total.load(Ordering::Relaxed)).filter(|n| *n > 0),
            percent: Some(self.percent.load(Ordering::Relaxed)).filter(|n| *n > 0),
        }
    }
}

/// A folder of the extension's own, removed whatever happens to the download.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        remove_folder(&self.0);
    }
}

fn remove_folder(folder: &Path) {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            iwaks_log::line(Level::Warn, &format!("download folder not removed: {e}"));
        }
        _ => {}
    }
}

/// Why a download stopped before it was saved.
#[derive(Debug)]
enum Stop {
    Cancelled,
    /// Worth another attempt.
    Lost(String),
    /// Shown to the user, who can still try again.
    Failed(String),
}

impl From<NetError> for Stop {
    fn from(e: NetError) -> Self {
        match e {
            NetError::TimedOut => Stop::Lost("The server stopped answering.".into()),
            NetError::Failed(why) => {
                iwaks_log::line(Level::Warn, &format!("download: {why}"));
                Stop::Lost("The connection was lost.".into())
            }
            e => Stop::Failed(format!("The download was refused: {e}.")),
        }
    }
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop::Failed(match e.kind() {
            ErrorKind::StorageFull => "The disk is full.".into(),
            _ => format!("Iwaks could not write the file: {e}"),
        })
    }
}

impl From<LibraryError> for Stop {
    fn from(e: LibraryError) -> Self {
        Stop::Failed(format!("The library could not be updated: {e}"))
    }
}

#[derive(Debug, thiserror::Error)]
enum ResolveError {
    #[error(transparent)]
    Extension(#[from] ExtensionError),
    #[error(transparent)]
    Call(#[from] CallError),
}

/// How a download ended.
#[derive(Debug, Clone)]
enum Outcome {
    /// The id of the new track.
    Saved(i64),
    Failed(String),
}

impl Outcome {
    fn write(&self, library: &Library, id: i64) -> Result<(), LibraryError> {
        match self {
            Self::Saved(track_id) => library.download_saved(id, *track_id),
            Self::Failed(why) => library.download_failed(id, why),
        }
    }
}

type Notify = Box<dyn Fn(Event) + Send + Sync>;

pub struct Queue(Arc<Inner>);

struct Inner {
    db_path: PathBuf,
    runner: Arc<Runner>,
    notify: Notify,
    pause: Duration,
    running: Mutex<HashMap<i64, Arc<Job>>>,
    /// Ended, but the database would not take it and still says "queued".
    /// Locked after `running`, never before it.
    unwritten: Mutex<HashMap<i64, Outcome>>,
    /// Files that are in their place but not in the library yet, so that
    /// trying again does not download them a second time.
    landed: Mutex<HashMap<i64, PathBuf>>,
}

impl Queue {
    /// Goes on with what was left the last time.
    pub fn start(db_path: PathBuf, runner: Arc<Runner>, notify: Notify) -> Self {
        Self::with_pause(db_path, runner, notify, PAUSE)
    }

    fn with_pause(db_path: PathBuf, runner: Arc<Runner>, notify: Notify, pause: Duration) -> Self {
        let queue = Self(Arc::new(Inner {
            db_path,
            runner,
            notify,
            pause,
            running: Mutex::default(),
            unwritten: Mutex::default(),
            landed: Mutex::default(),
        }));
        queue.0.fill();
        queue
    }

    /// What can be downloaded for a song, or `None` when the user has to
    /// verify first. Blocks for up to 30 seconds.
    pub fn resolve(&self, extension_id: &str, song_id: &str) -> Result<Option<Resolved>, String> {
        match self.0.resolve(extension_id, song_id) {
            Ok(resolved) => Ok(Some(resolved)),
            Err(ResolveError::Call(CallError::NeedsVerification)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn list(&self) -> Result<Vec<Item>, LibraryError> {
        let running = self.0.running();
        let unwritten = lock(&self.0.unwritten);
        let rows = self.0.open()?.downloads()?;
        Ok(rows
            .into_iter()
            .map(|mut row| {
                match unwritten.get(&row.id) {
                    Some(Outcome::Saved(track_id)) => {
                        row.state = DownloadState::Saved;
                        row.track_id = Some(*track_id);
                    }
                    Some(Outcome::Failed(why)) => {
                        row.state = DownloadState::Failed;
                        row.error = Some(why.clone());
                    }
                    None => {}
                }
                let job = running.get(&row.id).filter(|job| !job.is_cancelled());
                item(row, job.map(|job| &**job))
            })
            .collect())
    }

    pub fn add(&self, song: &NewDownload) -> Result<i64, LibraryError> {
        self.0.write_outcomes();
        let id = self.0.open()?.add_download(song)?;
        self.0.changed();
        Ok(id)
    }

    pub fn cancel(&self, id: i64) -> Result<(), LibraryError> {
        self.0.write_outcomes();
        let running = self.0.running();
        let library = self.0.open()?;
        if library.cancel_download(id)? {
            match running.get(&id) {
                // It notices, and removes its own file.
                Some(job) => job.cancelled.store(true, Ordering::SeqCst),
                None => remove_part(library.download(id)?),
            }
        }
        drop(running);
        self.0.changed();
        Ok(())
    }

    /// Goes on where it failed, if the server allows it.
    pub fn retry(&self, id: i64) -> Result<(), LibraryError> {
        self.0.write_outcomes();
        self.0.open()?.retry_download(id)?;
        self.0.changed();
        Ok(())
    }

    /// Take a finished, failed or cancelled song off the list.
    pub fn dismiss(&self, id: i64) -> Result<(), LibraryError> {
        self.0.write_outcomes();
        let library = self.0.open()?;
        let row = library.download(id)?;
        library.dismiss_download(id)?;
        remove_part(row.filter(|r| r.state == DownloadState::Failed));
        lock(&self.0.landed).remove(&id);
        self.0.changed();
        Ok(())
    }
}

fn item(row: DownloadRow, job: Option<&Job>) -> Item {
    let phase = match (row.state, job) {
        (DownloadState::Queued, Some(job)) if job.checking.load(Ordering::Relaxed) => {
            Phase::Checking
        }
        (DownloadState::Queued, Some(_)) => Phase::Downloading,
        (DownloadState::Queued, None) => Phase::Queued,
        (DownloadState::Saved, _) => Phase::Saved,
        (DownloadState::Failed, _) => Phase::Failed,
        (DownloadState::Cancelled, _) => Phase::Cancelled,
    };
    let song = row.song;
    Item {
        progress: job.map_or(
            Progress {
                id: row.id,
                received: 0,
                total: None,
                percent: None,
            },
            |job| job.progress(row.id),
        ),
        extension_id: song.extension_id,
        song_id: song.song_id,
        title: song.title,
        artist: song.artist,
        album: song.album,
        cover_url: song.cover_url,
        quality: song.quality,
        phase,
        error: row.error,
        track_id: row.track_id,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn part_path(row: &DownloadRow) -> PathBuf {
    Path::new(&row.song.folder).join(format!("download-{}.part", row.id))
}

/// Where an extension made for Mornye saves the song. The scanner knows the
/// name, so that an unfinished song does not get into the library.
fn workspace_path(row: &DownloadRow) -> PathBuf {
    Path::new(&row.song.folder).join(format!("{WORKSPACE_PREFIX}{}", row.id))
}

fn remove_part(row: Option<DownloadRow>) {
    if let Some(row) = row {
        let _ = fs::remove_file(part_path(&row));
        remove_folder(&workspace_path(&row));
    }
}

impl Inner {
    fn running(&self) -> MutexGuard<'_, HashMap<i64, Arc<Job>>> {
        lock(&self.running)
    }

    fn open(&self) -> Result<Library, LibraryError> {
        Library::open(&self.db_path.to_string_lossy())
    }

    fn changed(self: &Arc<Self>) {
        self.fill();
        (self.notify)(Event::Changed);
    }

    /// Another try for what the database refused before.
    fn write_outcomes(&self) {
        let mut unwritten = lock(&self.unwritten);
        if unwritten.is_empty() {
            return;
        }
        let library = match self.open() {
            Ok(library) => library,
            Err(e) => return iwaks_log::line(Level::Warn, &format!("download queue: {e}")),
        };
        unwritten.retain(|id, outcome| match outcome.write(&library, *id) {
            Ok(()) => false,
            Err(e) => {
                iwaks_log::line(Level::Warn, &format!("download queue: {e}"));
                true
            }
        });
    }

    /// Start waiting songs while there is room.
    fn fill(self: &Arc<Self>) {
        self.write_outcomes();
        loop {
            let mut running = self.running();
            // A cancelled one may still wait for a server, but not in the way of
            // others.
            if running.values().filter(|j| !j.is_cancelled()).count() >= AT_ONCE {
                return;
            }
            // An unwritten one would be started again and again.
            let mut busy: Vec<i64> = running.keys().copied().collect();
            busy.extend(lock(&self.unwritten).keys());
            let row = match self.open().and_then(|l| l.next_download(&busy)) {
                Ok(Some(row)) => row,
                Ok(None) => return,
                Err(e) => {
                    iwaks_log::line(Level::Warn, &format!("download queue: {e}"));
                    return;
                }
            };
            let job = Arc::new(Job::default());
            running.insert(row.id, Arc::clone(&job));
            drop(running);
            let this = Arc::clone(self);
            std::thread::spawn(move || this.work(&row, &job));
        }
    }

    fn work(self: Arc<Self>, row: &DownloadRow, job: &Arc<Job>) {
        (self.notify)(Event::Changed);
        // A bug must not keep the place in the queue, or try forever.
        let result = catch_unwind(AssertUnwindSafe(|| self.run(row, job)))
            .unwrap_or_else(|_| Err(Stop::Failed("Something went wrong inside Iwaks.".into())));
        let outcome = match result {
            Ok(track_id) => Some(Outcome::Saved(track_id)),
            Err(_) if job.is_cancelled() => {
                let _ = fs::remove_file(part_path(row));
                None
            }
            Err(Stop::Cancelled) => None,
            Err(Stop::Lost(why) | Stop::Failed(why)) => {
                let song = &row.song;
                iwaks_log::line(
                    Level::Warn,
                    &format!("download of {} failed: {why}", song.song_id),
                );
                Some(Outcome::Failed(why))
            }
        };
        if let Some(outcome) = outcome {
            if let Err(e) = self.save(|l| outcome.write(l, row.id)) {
                iwaks_log::line(Level::Warn, &format!("download queue: {e}"));
                lock(&self.unwritten).insert(row.id, outcome);
            }
        }
        self.running().remove(&row.id);
        self.changed();
    }

    /// Returns the id of the new track.
    fn run(self: &Arc<Self>, row: &DownloadRow, job: &Arc<Job>) -> Result<i64, Stop> {
        let landed = lock(&self.landed).get(&row.id).cloned();
        if let Some(target) = landed.filter(|t| t.is_file()) {
            return self.add_to_library(row.id, target);
        }
        // Left behind when Iwaks was stopped in the middle; it cannot go on.
        remove_folder(&workspace_path(row));
        let song = &row.song;
        let manifest = store::load(&self.open()?, &song.extension_id)
            .map_err(|e| Stop::Failed(e.to_string()))?
            .manifest;
        // Asked again each time: addresses may only work for a while.
        let resolved = self
            .resolve(&song.extension_id, &song.song_id)
            .map_err(|e| Stop::Failed(e.to_string()))?;
        let choice = resolved
            .options
            .iter()
            .find(|o| o.id == song.option_id)
            .ok_or_else(|| Stop::Failed("This quality is not offered any more.".into()))?;

        fs::create_dir_all(&song.folder)?;
        let (part, _workspace) = self.obtain(&manifest, row, choice, job)?;

        job.checking.store(true, Ordering::Relaxed);
        (self.notify)(Event::Changed);
        let not_music = |e| {
            iwaks_log::line(Level::Warn, &format!("download is not music: {e}"));
            // Going on with it would not help.
            let _ = fs::remove_file(&part);
            Stop::Failed("What was downloaded is not a music file Iwaks can play.".into())
        };
        if crate::fmp4::is_encrypted(&part) {
            let _ = fs::remove_file(&part);
            let why = "This song only comes encrypted, and Iwaks does not decrypt songs.";
            return Err(Stop::Failed(why.into()));
        }
        read_unnamed(&part).map_err(not_music)?;

        // The extension may have had to wait for the user to verify before it
        // could tell what the song is.
        let resolved = if choice.url.is_none() && resolved.tags.title.is_empty() {
            self.resolve(&song.extension_id, &song.song_id)
                .unwrap_or(resolved)
        } else {
            resolved
        };
        let found_cover = || song.cover_url.as_deref()?.parse().ok();
        let cover_url = match manifest.mornye {
            Some(_) => resolved.cover_url.or_else(found_cover),
            None => resolved.cover_url,
        };
        let cover = cover_url.and_then(|url| {
            let picture = runner::cover(&manifest, &url).unwrap_or_else(|e| {
                iwaks_log::line(Level::Warn, &format!("no cover for the download: {e}"));
                None
            });
            picture.map(|(_, bytes)| bytes)
        });
        let tags = complete(resolved.tags, song);
        if let Err(e) = fill_missing(&part, &tags, cover.as_deref()) {
            // The song itself is fine.
            iwaks_log::line(Level::Warn, &format!("tags not completed: {e}"));
        }
        let (meta, extension) = read_unnamed(&part).map_err(not_music)?;

        if job.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let place = place_for(&meta, &song.title);
        let target = claim(Path::new(&song.folder), &place, extension)?;
        if let Err(e) = fs::rename(&part, &target) {
            let _ = fs::remove_file(&target);
            return Err(e.into());
        }
        self.add_to_library(row.id, target)
    }

    /// Get the song into a file: from the address the extension gave, or for
    /// an extension made for Mornye, saved by the extension itself into a
    /// folder of its own.
    fn obtain(
        self: &Arc<Self>,
        manifest: &Manifest,
        row: &DownloadRow,
        choice: &Choice,
        job: &Arc<Job>,
    ) -> Result<(PathBuf, Option<RemoveOnDrop>), Stop> {
        if choice.url.is_some() {
            let part = part_path(row);
            self.fetch(&Network::of(manifest), choice, &part, row, job)?;
            return Ok((part, None));
        }
        let song = &row.song;
        let workspace = workspace_path(row);
        fs::create_dir_all(&workspace)?;
        let guard = RemoveOnDrop(workspace.clone());
        let library = self.open().map_err(|e| Stop::Failed(e.to_string()))?;
        let extension =
            store::load(&library, &song.extension_id).map_err(|e| Stop::Failed(e.to_string()))?;
        drop(library);
        let before = extension.storage.clone();
        // Clears what an earlier try got, until the first bytes arrive.
        (self.notify)(Event::Progress(job.progress(row.id)));
        let saved = self.runner.download(
            extension,
            &song.song_id,
            &choice.id,
            &workspace,
            Arc::clone(&job.cancelled),
            self.report(row.id, job),
        );
        match saved {
            Ok((path, storage)) => {
                self.keep_storage(&song.extension_id, &before, &storage);
                Ok((path, Some(guard)))
            }
            Err(e) => {
                drop(guard);
                if job.is_cancelled() {
                    Err(Stop::Cancelled)
                } else {
                    Err(Stop::Failed(e.to_string()))
                }
            }
        }
    }

    /// Passes on how far an extension's own download is.
    fn report(self: &Arc<Self>, id: i64, job: &Arc<Job>) -> Report {
        let (this, job) = (Arc::clone(self), Arc::clone(job));
        let told: Mutex<Option<Instant>> = Mutex::default();
        Arc::new(move |got: Received| {
            job.received.store(got.bytes, Ordering::Relaxed);
            job.total.store(got.total.unwrap_or(0), Ordering::Relaxed);
            job.percent
                .store(got.percent.unwrap_or(0), Ordering::Relaxed);
            let mut told = lock(&told);
            if told.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                *told = Some(Instant::now());
                (this.notify)(Event::Progress(job.progress(id)));
            }
        })
    }

    fn add_to_library(&self, id: i64, file: PathBuf) -> Result<i64, Stop> {
        match self.save(|l| add_file(l, &file)) {
            Ok(track_id) => {
                lock(&self.landed).remove(&id);
                Ok(track_id)
            }
            Err(e) => {
                iwaks_log::line(Level::Warn, &format!("downloaded song not added: {e}"));
                let why = format!(
                    "The song is saved as {}, but it could not be added to the library.",
                    file.display()
                );
                lock(&self.landed).insert(id, file);
                Err(Stop::Failed(why))
            }
        }
    }

    fn resolve(&self, extension_id: &str, song_id: &str) -> Result<Resolved, ResolveError> {
        let library = self.open().map_err(ExtensionError::from)?;
        let extension = store::load(&library, extension_id)?;
        drop(library);
        let before = extension.storage.clone();
        let (resolved, storage) = self.runner.resolve(extension, song_id)?;
        self.keep_storage(extension_id, &before, &storage);
        Ok(resolved)
    }

    fn keep_storage(&self, extension_id: &str, before: &Storage, storage: &Storage) {
        if storage == before {
            return;
        }
        let saved = self
            .open()
            .map_err(Into::into)
            .and_then(|l| store::save_changes(&l, extension_id, before, storage));
        if let Err(e) = saved {
            iwaks_log::line(Level::Warn, &format!("extension storage: {e}"));
        }
    }

    /// Write to the database, however long someone else is using it.
    fn save<T>(
        &self,
        write: impl Fn(&mut Library) -> Result<T, LibraryError>,
    ) -> Result<T, LibraryError> {
        let deadline = Instant::now() + DATABASE_TIME;
        loop {
            match self.open().and_then(|mut library| write(&mut library)) {
                Err(e) if e.is_busy() && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                result => return result,
            }
        }
    }

    /// Get the whole file into `part`, over several connections if need be.
    fn fetch(
        &self,
        network: &Network,
        choice: &Choice,
        part: &Path,
        row: &DownloadRow,
        job: &Job,
    ) -> Result<(), Stop> {
        let mut validator = row.validator.clone();
        let mut furthest = 0;
        let mut attempts = 0;
        loop {
            let from = match &validator {
                Some(_) => resume_point(part),
                None => 0,
            };
            // Only what can be continued counts as getting further.
            if from > furthest {
                (furthest, attempts) = (from, 0);
            }
            attempts += 1;
            match self.attempt(network, choice, part, from, &mut validator, row.id, job) {
                Err(Stop::Lost(_)) if attempts < MAX_ATTEMPTS => {
                    let until = Instant::now() + self.pause;
                    while Instant::now() < until {
                        if job.is_cancelled() {
                            return Err(Stop::Cancelled);
                        }
                        std::thread::sleep(self.pause.min(Duration::from_millis(100)));
                    }
                }
                result => return result,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        network: &Network,
        choice: &Choice,
        part: &Path,
        from: u64,
        validator: &mut Option<String>,
        id: i64,
        job: &Job,
    ) -> Result<(), Stop> {
        let Some(url) = choice.url.clone() else {
            return Err(Stop::Failed(
                "This download needs an address from the extension.".into(),
            ));
        };
        let mut request = Request::get(url);
        request.headers = choice.headers.clone();
        request.headers.retain(|(name, _)| {
            !name.eq_ignore_ascii_case("range") && !name.eq_ignore_ascii_case("if-range")
        });
        if let (Some(known), 1..) = (validator.as_ref(), from) {
            // "From here on if it is still that file, otherwise all of it."
            let headers = [
                ("Range", format!("bytes={from}-")),
                ("If-Range", known.clone()),
            ];
            request
                .headers
                .extend(headers.map(|(name, value)| (name.to_string(), value)));
        }
        let mut answer = network.download(request)?;

        let (start, total) = match answer.status {
            200 => (0, length(&answer)),
            206 => match content_range(&answer) {
                Some((start, total)) if from > 0 && start == from => (start, total),
                _ => {
                    self.forget(id, validator)?;
                    return Err(Stop::Lost("The server sent the wrong part.".into()));
                }
            },
            416 => {
                self.forget(id, validator)?;
                return Err(Stop::Lost("The server refused to go on.".into()));
            }
            n @ (408 | 429 | 500..=599) => {
                return Err(Stop::Lost(format!("The server is busy (error {n}).")));
            }
            404 | 410 => return Err(Stop::Failed("The file is not there any more.".into())),
            n => return Err(Stop::Failed(format!("The server answered with error {n}."))),
        };
        let too_large = || Stop::Failed("The file is larger than Iwaks accepts.".into());
        if total.is_some_and(|t| t > MAX_BYTES) {
            return Err(too_large());
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(part)?;
        // Emptied before the new name is noted, never the other way round.
        file.set_len(start)?;
        file.seek(SeekFrom::Start(start))?;
        if start == 0 {
            let new = version_of(&answer);
            if new != *validator {
                self.save(|l| l.set_download_validator(id, new.as_deref()))?;
                *validator = new;
            }
        }

        let mut at = start;
        job.total.store(total.unwrap_or(0), Ordering::Relaxed);
        let mut told: Option<Instant> = None;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            job.received.store(at, Ordering::Relaxed);
            if told.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
                (self.notify)(Event::Progress(job.progress(id)));
                told = Some(Instant::now());
            }
            if job.is_cancelled() {
                return Err(Stop::Cancelled);
            }
            let n = answer.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let mut rest = &buffer[..n];
            while !rest.is_empty() {
                let room = (STEP - at % STEP).min(rest.len() as u64) as usize;
                file.write_all(&rest[..room])?;
                rest = &rest[room..];
                at += room as u64;
                if at.is_multiple_of(STEP) {
                    file.sync_data()?;
                }
            }
            if at > total.unwrap_or(MAX_BYTES) {
                return Err(too_large());
            }
        }
        if total.is_some_and(|t| t != at) {
            return Err(Stop::Lost("The connection was lost.".into()));
        }
        file.sync_all()?;
        Ok(())
    }

    fn forget(&self, id: i64, validator: &mut Option<String>) -> Result<(), Stop> {
        *validator = None;
        Ok(self.save(|l| l.set_download_validator(id, None))?)
    }
}

/// What the extension left out is taken from the search result.
fn complete(tags: TagEdits, song: &NewDownload) -> TagEdits {
    TagEdits {
        title: Some(tags.title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| song.title.clone()),
        artist: tags.artist.or_else(|| song.artist.clone()),
        album: tags.album.or_else(|| song.album.clone()),
        ..tags
    }
}

/// Up to where the file is certainly on the disk; see [`STEP`]. The last step
/// is not counted when nothing follows it, as writing it may not have ended.
fn resume_point(part: &Path) -> u64 {
    let length = fs::metadata(part).map_or(0, |m| m.len());
    length.saturating_sub(1) / STEP * STEP
}

/// The size of the file, if the server says so.
pub(crate) fn length(answer: &Download) -> Option<u64> {
    if answer.header("content-encoding").is_some() {
        return None;
    }
    answer.header("content-length")?.trim().parse().ok()
}

/// Start and total of `bytes 100-199/200`; the total can be `*`.
fn content_range(answer: &Download) -> Option<(u64, Option<u64>)> {
    let range = answer.header("content-range")?.strip_prefix("bytes ")?;
    let (range, total) = range.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()))
}

/// What identifies this exact file, if the server says so. A weak ETag only
/// promises something similar.
fn version_of(answer: &Download) -> Option<String> {
    if answer.header("content-encoding").is_some() {
        return None;
    }
    answer
        .header("etag")
        .filter(|tag| tag.starts_with('"'))
        .or_else(|| answer.header("last-modified"))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};

    /// The start of a picture of 1 × 1.
    const JPEG: &[u8] = b"\xff\xd8\xff\xc0\0\x0b\x08\0\x01\0\x01 picture";

    use iwaks_library::extensions::ExtensionRow;

    use crate::testing::{manifest_json, silent_wav, TempDir};

    type Answer = dyn Fn(&str, &str, &mut TcpStream) + Send + Sync;

    /// Answers several requests at once, unlike `testing::serve`. `answer` gets
    /// the path, the whole request and the connection.
    fn serve(answer: Arc<Answer>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, answer) = (stream.unwrap(), Arc::clone(&answer));
                std::thread::spawn(move || {
                    let mut buffer = [0; 8192];
                    let n = stream.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..n]).to_ascii_lowercase();
                    let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                    answer(&path, &request, &mut stream);
                });
            }
        });
        port
    }

    fn send(stream: &mut TcpStream, head: &str, body: &[u8]) {
        let _ = write!(stream, "HTTP/1.1 {head}\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(body);
    }

    /// The whole file, or the part that was asked for if it is still `tag`.
    fn send_file(stream: &mut TcpStream, request: &str, tag: &str, file: &[u8]) {
        let asked = request
            .split_once("range: bytes=")
            .and_then(|(_, r)| r.split_once('-'))
            .map(|(n, _)| n.parse::<usize>().unwrap());
        match asked.filter(|_| request.contains(&format!("if-range: \"{tag}\""))) {
            Some(from) => send(
                stream,
                &format!(
                    "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}",
                    file.len() - from,
                    file.len() - 1,
                    file.len()
                ),
                &file[from..],
            ),
            None => send(
                stream,
                &format!(
                    "200 OK\r\nETag: \"{tag}\"\r\nContent-Length: {}",
                    file.len()
                ),
                file,
            ),
        }
    }

    struct World {
        folder: TempDir,
        queue: Queue,
        events: Arc<Mutex<Vec<Event>>>,
    }

    impl World {
        fn new(
            name: &str,
            answer: impl Fn(&str, &str, &mut TcpStream) + Send + Sync + 'static,
        ) -> Self {
            let folder = TempDir::new(&format!("queue-{name}"));
            let port = serve(Arc::new(answer));
            let script = format!(
                "function resolve({{ id }}) {{
                    if (id === 'gone') throw new Error('not here');
                    const url = 'http://127.0.0.1:{port}/';
                    return {{
                        options: [{{ id: 'wav', label: 'WAV', url: url + id }}],
                        tags: {{ title: 'Song ' + id, artist: 'AC/DC', trackNo: 1 }},
                        coverUrl: url + 'cover',
                    }};
                }}"
            );
            let row = ExtensionRow {
                id: "demo".into(),
                repo_url: String::new(),
                manifest: manifest_json(&["127.0.0.1"], true),
                icon: None,
                enabled: true,
            };
            let mut library = Library::open(&db(&folder)).unwrap();
            library.install_extension(&row, &script, &[]).unwrap();
            let events = Arc::default();
            let queue = open(&folder, Arc::clone(&events));
            Self {
                folder,
                queue,
                events,
            }
        }

        fn library(&self) -> Library {
            self.queue.0.open().unwrap()
        }

        fn song(&self, id: &str) -> NewDownload {
            NewDownload {
                extension_id: "demo".into(),
                song_id: id.into(),
                option_id: "wav".into(),
                quality: "WAV".into(),
                title: "From the search".into(),
                album: Some("Album".into()),
                folder: self.music().to_string_lossy().into(),
                ..Default::default()
            }
        }

        fn music(&self) -> PathBuf {
            self.folder.0.join("Music")
        }

        fn add(&self, id: &str) -> i64 {
            self.queue.add(&self.song(id)).unwrap()
        }

        fn item(&self, id: i64) -> Item {
            let list = self.queue.list().unwrap();
            list.into_iter().find(|i| i.progress.id == id).unwrap()
        }

        fn wait(&self, id: i64, phase: Phase) -> Item {
            let start = Instant::now();
            loop {
                let item = self.item(id);
                if item.phase == phase {
                    return item;
                }
                assert!(start.elapsed() < Duration::from_secs(20), "{item:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn wait_idle(&self) {
            let start = Instant::now();
            while !self.queue.0.running().is_empty() {
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Every file in the music folder, relative to it.
        fn files(&self) -> Vec<String> {
            fn walk(folder: &Path, root: &Path, found: &mut Vec<String>) {
                for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                    match entry.path() {
                        p if p.is_dir() => walk(&p, root, found),
                        p => found.push(
                            p.strip_prefix(root)
                                .unwrap()
                                .to_string_lossy()
                                .replace('\\', "/"),
                        ),
                    }
                }
            }
            let mut found = Vec::new();
            walk(&self.music(), &self.music(), &mut found);
            found.sort();
            found
        }
    }

    fn db(folder: &TempDir) -> String {
        folder.0.join("iwaks.db").to_string_lossy().into()
    }

    fn open(folder: &TempDir, events: Arc<Mutex<Vec<Event>>>) -> Queue {
        Queue::with_pause(
            db(folder).into(),
            Arc::default(),
            Box::new(move |e| events.lock().unwrap().push(e)),
            Duration::from_millis(10),
        )
    }

    /// More than two steps.
    fn large() -> Vec<u8> {
        let mut wav = silent_wav(2 * STEP as usize + 300_000);
        let at = wav.len() - 1000;
        for (i, byte) in wav[at..].iter_mut().enumerate() {
            *byte = i as u8;
        }
        wav
    }

    #[test]
    fn a_song_is_saved_tagged_and_in_the_library() {
        let w = World::new("saved", |path, request, stream| match path {
            "/cover" => send(stream, "200 OK", JPEG),
            _ => send_file(stream, request, "v1", &silent_wav(100_000)),
        });
        fs::create_dir_all(w.music().join("AC-DC/Album")).unwrap();
        fs::write(w.music().join("AC-DC/Album/01 - Song a.wav"), "mine").unwrap();

        let id = w.add("a");
        let item = w.wait(id, Phase::Saved);
        assert_eq!(
            w.files(),
            [
                "AC-DC/Album/01 - Song a (2).wav",
                "AC-DC/Album/01 - Song a.wav"
            ]
        );
        let tracks = w.library().all_tracks().unwrap();
        assert_eq!(Some(tracks[0].id), item.track_id);
        assert_eq!(tracks[0].title, "Song a");
        assert_eq!(tracks[0].artist.as_deref(), Some("AC/DC"));
        assert_eq!(tracks[0].album.as_deref(), Some("Album"), "from the search");
        let cover = iwaks_tags::cover::read_cover(Path::new(&tracks[0].path)).unwrap();
        assert_eq!(cover.unwrap().data, JPEG);
        assert_eq!(w.library().downloaded_songs().unwrap().len(), 1);
        let events = w.events.lock().unwrap();
        assert!(events.contains(&Event::Changed));
        assert!(events.iter().any(|e| matches!(e, Event::Progress(_))));
    }

    #[test]
    fn a_mornye_extension_saves_the_song_itself() {
        let folder = TempDir::new("queue-mornye-download");
        let port = serve(Arc::new(|path, request, stream| match path {
            "/cover" => send(stream, "200 OK", JPEG),
            "/a" => send_file(stream, request, "v1", &silent_wav(100_000)),
            _ => send(stream, "404 Not Found", b""),
        }));
        let script = format!(
            r#"registerExtension({{
                getTrack: function (id) {{
                    return {{ id: id, name: "Song " + id, artists: [{{ name: "AC/DC" }}],
                        album_name: "Album", track_number: 1, release_date: "1999-01-01",
                        images: [{{ url: "http://127.0.0.1:{port}/cover" }}] }};
                }},
                download: function (id, quality, path, onProgress) {{
                    var saved = file.download("http://127.0.0.1:{port}/" + id, path + ".wav", {{}});
                    if (!saved.success) return {{ success: false, error_message: saved.error }};
                    onProgress(100);
                    return {{ success: true, file_path: saved.path }};
                }}
            }});"#
        );
        let manifest = Manifest::from_package(
            serde_json::json!({
                "name": "demo", "displayName": "Demo Music", "version": "1.0.0",
                "minAppVersion": "99.0.0",
                "permissions": { "network": ["127.0.0.1"], "allowHttp": true, "file": true, "storage": true },
                "qualityOptions": [{ "id": "wav", "label": "WAV" }],
                "searchBehavior": { "filters": [{ "id": "tracks" }] }
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        let row = ExtensionRow {
            id: "demo".into(),
            repo_url: String::new(),
            manifest: serde_json::to_string(&manifest).unwrap(),
            icon: None,
            enabled: true,
        };
        let mut library = Library::open(&db(&folder)).unwrap();
        library.install_extension(&row, &script, &[]).unwrap();
        drop(library);
        let events = Arc::default();
        let queue = open(&folder, Arc::clone(&events));
        let music = folder.0.join("Music");
        let id = queue
            .add(&NewDownload {
                extension_id: "demo".into(),
                song_id: "a".into(),
                option_id: "wav".into(),
                quality: "WAV".into(),
                title: "Song a".into(),
                album: Some("Album".into()),
                folder: music.to_string_lossy().into(),
                ..Default::default()
            })
            .unwrap();
        let start = Instant::now();
        let item = loop {
            let item = queue
                .list()
                .unwrap()
                .into_iter()
                .find(|i| i.progress.id == id)
                .unwrap();
            if matches!(item.phase, Phase::Saved | Phase::Failed | Phase::Cancelled) {
                break item;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{item:?}");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(item.phase, Phase::Saved, "{item:?}");
        assert!(item.track_id.is_some());
        let sized = |event: &Event| matches!(event, Event::Progress(p) if p.total > Some(100_000));
        assert!(events.lock().unwrap().iter().any(sized), "no progress told");

        let expected = music.join("AC-DC").join("Album").join("01 - Song a.wav");
        assert!(expected.is_file());
        assert!(fs::metadata(&expected).unwrap().len() >= 100_000);
        let tracks = Library::open(&db(&folder)).unwrap().all_tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Song a");
        assert_eq!(tracks[0].artist.as_deref(), Some("AC/DC"));
        assert_eq!(
            iwaks_tags::cover::read_cover(Path::new(&tracks[0].path))
                .unwrap()
                .unwrap()
                .data,
            JPEG
        );
        // The extension's own folder is gone once the song has been placed.
        assert!(!music.read_dir().unwrap().flatten().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .starts_with("iwaks-download-")));
    }

    #[test]
    fn a_lost_connection_is_continued() {
        let file = large();
        let sent = file.clone();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let w = World::new("lost", move |path, request, stream| {
            if path == "/cover" {
                return send(stream, "404 Not Found", b"");
            }
            let range = request.split_once("range: bytes=");
            let from = range.map(|(_, r)| r.split_once('-').unwrap().0.to_string());
            log.lock().unwrap().push(from.clone());
            match from {
                // Ends in the middle of the second step.
                None => {
                    let head = format!("200 OK\r\nETag: \"v1\"\r\nContent-Length: {}", sent.len());
                    send(stream, &head, &sent[..STEP as usize + 5000]);
                }
                Some(_) => send_file(stream, request, "v1", &sent),
            }
        });
        // No tags, so the file can be compared byte for byte.
        let row = w.library().add_download(&w.song("a")).unwrap();
        let row = w.library().download(row).unwrap().unwrap();
        let choice = w.queue.0.resolve("demo", "a").unwrap().options.remove(0);
        fs::create_dir_all(w.music()).unwrap();
        let domains = crate::testing::manifest(&["127.0.0.1"], true);
        w.queue
            .0
            .fetch(
                &Network::of(&domains),
                &choice,
                &part_path(&row),
                &row,
                &Job::default(),
            )
            .unwrap();
        assert!(fs::read(part_path(&row)).unwrap() == file);
        assert_eq!(*asked.lock().unwrap(), [None, Some(STEP.to_string())]);
    }

    /// What a power cut leaves: a file that is long enough, but with zeros
    /// where the last bytes never reached the disk.
    fn interrupted(w: &World, file: &[u8], validator: &str) -> i64 {
        let id = w.library().add_download(&w.song("a")).unwrap();
        let row = w.library().download(id).unwrap().unwrap();
        let mut part = file[..STEP as usize].to_vec();
        part.resize(STEP as usize + 9000, 0xee);
        fs::create_dir_all(w.music()).unwrap();
        fs::write(part_path(&row), part).unwrap();
        w.library()
            .set_download_validator(id, Some(validator))
            .unwrap();
        id
    }

    #[test]
    fn iwaks_goes_on_after_a_restart_unless_the_file_changed() {
        for (known, expected_start) in [("\"v1\"", STEP), ("\"v0\"", 0)] {
            let file = large();
            let sent = file.clone();
            let w = World::new(
                &format!("restart-{expected_start}"),
                move |path, request, stream| match path {
                    "/cover" => send(stream, "404 Not Found", b""),
                    _ => send_file(stream, request, "v1", &sent),
                },
            );
            let id = interrupted(&w, &file, known);
            let events = Arc::default();
            let _again = open(&w.folder, Arc::clone(&events));
            w.wait(id, Phase::Saved);

            let start = events.lock().unwrap().iter().find_map(|e| match e {
                Event::Progress(p) => Some(p.received),
                Event::Changed => None,
            });
            assert_eq!(start, Some(expected_start));
            let saved = fs::read(w.music().join("AC-DC/Album/01 - Song a.wav")).unwrap();
            // The sizes at the start and what follows the sound are tags.
            assert!(saved[44..file.len()] == file[44..]);
        }
    }

    #[test]
    fn three_at_a_time_and_cancelling_makes_room() {
        let w = World::new("three", |path, request, stream| match path {
            "/cover" => send(stream, "404 Not Found", b""),
            // Trickles, so that it is busy until it is cancelled.
            "/slow" | "/slow2" | "/slow3" => {
                send(stream, "200 OK\r\nContent-Length: 99999", b"RIFF");
                while stream.write_all(b"x").is_ok() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            _ => send_file(stream, request, "v1", &silent_wav(1000)),
        });
        let slow = ["slow", "slow2", "slow3"].map(|id| w.add(id));
        let quick = w.add("quick");
        for id in slow {
            w.wait(id, Phase::Downloading);
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(w.item(quick).phase, Phase::Queued);

        w.queue.cancel(slow[1]).unwrap();
        assert_eq!(w.item(slow[1]).phase, Phase::Cancelled, "at once");
        w.wait(quick, Phase::Saved);
        w.queue.cancel(slow[0]).unwrap();
        w.queue.cancel(slow[2]).unwrap();
        w.wait_idle();
        assert_eq!(w.files(), ["AC-DC/Album/01 - Song quick.wav"], "no .part");
    }

    #[test]
    fn a_failure_says_why_and_can_be_tried_again() {
        let broken = Arc::new(AtomicBool::new(true));
        let switch = Arc::clone(&broken);
        let hits = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&hits);
        let w = World::new("failure", move |path, request, stream| match path {
            "/cover" => send(stream, "404 Not Found", b""),
            "/missing" => send(stream, "404 Not Found", b""),
            "/login" => send(stream, "200 OK", b"<!doctype html><title>Sign in</title>"),
            "/away" => send(stream, "302 Found\r\nLocation: http://localhost:1/", b""),
            _ if switch.load(Ordering::SeqCst) => {
                counter.fetch_add(1, Ordering::SeqCst);
                send(stream, "503 Busy", b"");
            }
            _ => send_file(stream, request, "v1", &silent_wav(1000)),
        });
        for (song, why) in [
            ("missing", "not there any more"),
            ("login", "not a music file"),
            ("away", "localhost is not in the extension's list"),
            ("gone", "not here"),
        ] {
            let id = w.add(song);
            let error = w.wait(id, Phase::Failed).error.unwrap();
            assert!(error.contains(why), "{song}: {error}");
        }

        let id = w.add("busy");
        let error = w.wait(id, Phase::Failed).error.unwrap();
        assert!(error.contains("503"), "{error}");
        assert_eq!(hits.load(Ordering::SeqCst), u64::from(MAX_ATTEMPTS));
        w.wait_idle();
        assert!(w.files().is_empty(), "{:?}", w.files());

        broken.store(false, Ordering::SeqCst);
        w.queue.retry(id).unwrap();
        assert_eq!(w.wait(id, Phase::Saved).error, None);
        w.queue.dismiss(id).unwrap();
        assert_eq!(w.queue.list().unwrap().len(), 4);
    }

    /// A world without covers, and its database for making writes fail.
    fn with_broken(name: &str, trigger: &str) -> (World, rusqlite::Connection, Arc<AtomicU64>) {
        let hits = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&hits);
        let w = World::new(name, move |path, request, stream| match path {
            "/cover" | "/missing" | "/missing2" | "/missing3" => {
                send(stream, "404 Not Found", b"");
            }
            _ => {
                counter.fetch_add(1, Ordering::SeqCst);
                send_file(stream, request, "v1", &silent_wav(1000));
            }
        });
        let raw = rusqlite::Connection::open(db(&w.folder)).unwrap();
        raw.execute_batch(&format!(
            "CREATE TRIGGER broken BEFORE {trigger} BEGIN SELECT RAISE(ABORT, 'no'); END"
        ))
        .unwrap();
        (w, raw, hits)
    }

    #[test]
    fn a_status_that_cannot_be_written_does_not_block_the_queue() {
        let (w, raw, _) = with_broken("status", "UPDATE ON downloads WHEN NEW.state = 'failed'");
        let failed = ["missing", "missing2", "missing3"].map(|id| w.add(id));
        let good = w.add("good");
        w.wait(good, Phase::Saved);
        for id in failed {
            let error = w.wait(id, Phase::Failed).error.unwrap();
            assert!(error.contains("not there any more"), "{error}");
        }
        w.wait_idle();

        raw.execute_batch("DROP TRIGGER broken").unwrap();
        w.queue.dismiss(failed[0]).unwrap();
        assert_eq!(w.queue.list().unwrap().len(), 3);
        let row = w.library().download(failed[1]).unwrap().unwrap();
        assert_eq!(row.state, DownloadState::Failed, "written after all");
    }

    #[test]
    fn a_song_the_library_refused_is_not_downloaded_twice() {
        let (w, raw, hits) = with_broken("refused", "INSERT ON tracks");
        let id = w.add("a");
        let error = w.wait(id, Phase::Failed).error.unwrap();
        assert!(error.contains("01 - Song a.wav"), "{error}");

        raw.execute_batch("DROP TRIGGER broken").unwrap();
        w.queue.retry(id).unwrap();
        w.wait(id, Phase::Saved);
        assert_eq!(w.files(), ["AC-DC/Album/01 - Song a.wav"]);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_scan_that_holds_the_database_only_delays_it() {
        let scanning = Arc::new(AtomicBool::new(false));
        let started = Arc::clone(&scanning);
        let w = World::new("busy-db", move |path, request, stream| {
            while !started.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            match path {
                "/cover" => send(stream, "404 Not Found", b""),
                _ => send_file(stream, request, "v1", &silent_wav(1000)),
            }
        });
        let id = w.add("a");
        let scan = rusqlite::Connection::open(db(&w.folder)).unwrap();
        scan.execute_batch("BEGIN IMMEDIATE").unwrap();
        scanning.store(true, Ordering::SeqCst);
        // Longer than a connection waits by itself.
        std::thread::sleep(Duration::from_millis(5500));
        assert_eq!(w.item(id).phase, Phase::Downloading);
        scan.execute_batch("COMMIT").unwrap();
        w.wait(id, Phase::Saved);
    }
}
