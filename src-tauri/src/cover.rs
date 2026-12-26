//! Album-art resolution for the Rich Presence.
//!
//! The playback sink fires ~10×/second, so nothing on that path may touch the
//! disk or the network. This module keeps the last answer in memory: the sink
//! asks what to do with the track it just saw, and a background thread does any
//! lookup and publishes the answer for the next tick to pick up. A cover
//! therefore appears within ~100 ms of being resolved, with no second send path
//! and no stale playback position to reconstruct.
//!
//! Everything here is opt-in: with the feature off the sink does no work and
//! no request leaves the machine.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iwaks_core::track::Track;
use iwaks_cover::{CoverError, Song};
use iwaks_library::cover::CoverLookup;
use iwaks_library::db::Library;

/// Settings key holding the opt-in flag (`"true"` / `"false"`).
pub const SETTING_ONLINE_COVER: &str = "discord.online_cover";

/// How long to wait after a lookup that failed, before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The tags a track's cover is looked for by.
pub fn song_of(track: &Track) -> Song<'_> {
    Song {
        // An album by several artists is listed under the album artist.
        artist: track
            .artist
            .as_deref()
            .or(track.album_artist.as_deref())
            .unwrap_or_default(),
        album: track.album.as_deref().unwrap_or_default(),
        title: &track.title,
    }
}

/// What the answer for a track is remembered under. A song without an artist
/// cannot be looked for, but may have been downloaded with a cover.
pub fn key_of(track: &Track) -> String {
    let key = iwaks_cover::cover_key(&song_of(track));
    if key.is_empty() && track.id > 0 {
        format!("\u{1f}{}", track.id)
    } else {
        key
    }
}

/// How a lookup ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// `None` means there is no cover.
    Settled(Option<String>),
    /// Nobody could be asked; worth another try.
    Failed,
}

/// What the sink should do about cover art for the track it just saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverAction {
    /// The answer for this track is already known. `None` means the album has
    /// no cover, which is a settled answer too.
    Known(Option<String>),
    /// Nothing known and nothing in flight — start a lookup.
    Start,
    /// A lookup for this track is running; show the app logo until it lands.
    Waiting,
}

/// Last known cover-art answer, keyed by album.
#[derive(Debug, Default)]
pub struct CoverMemo {
    /// Album key the stored answer belongs to.
    settled: Option<String>,
    /// The answer for `settled` — `None` when that album has no cover.
    url: Option<String>,
    /// Album key of the lookup currently in flight.
    running: Option<String>,
    /// When `settled` is to be looked up again, after a failure.
    retry_at: Option<Instant>,
}

impl CoverMemo {
    pub fn new() -> Self {
        Self::default()
    }

    /// What to do about `key`. A blank key (a track with no album tags) is
    /// never looked up.
    pub fn on_track(&mut self, key: &str) -> CoverAction {
        if key.is_empty() {
            return CoverAction::Known(None);
        }
        let retry = self.retry_at.is_some_and(|at| Instant::now() >= at);
        if self.settled.as_deref() == Some(key) && !retry {
            return CoverAction::Known(self.url.clone());
        }
        if self.running.as_deref() == Some(key) {
            return CoverAction::Waiting;
        }
        self.running = Some(key.to_string());
        CoverAction::Start
    }

    /// Publish the answer for a finished lookup. Answers for a track the user
    /// has already left are dropped, so a slow lookup cannot put album A's
    /// cover on album B.
    pub fn publish(&mut self, key: &str, answer: Answer) {
        if self.running.as_deref() != Some(key) {
            return;
        }
        self.running = None;
        self.settled = Some(key.to_string());
        self.retry_at = (answer == Answer::Failed).then(|| Instant::now() + RETRY_AFTER);
        self.url = match answer {
            Answer::Settled(url) => url,
            Answer::Failed => None,
        };
    }

    /// Forget everything — used when the feature is switched off, so a stale
    /// cover cannot survive the change.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

/// Shared memo handle passed to both the sink and the lookup threads.
pub type SharedMemo = Arc<Mutex<CoverMemo>>;

/// Resolve the cover for one track off the sink thread and publish it.
///
/// `key` is the cache key (`key_of`); the track is passed
/// because its tags are what the provider is asked about.
pub fn resolve_in_background(
    db_path: std::path::PathBuf,
    memo: SharedMemo,
    key: String,
    track: Track,
) {
    std::thread::spawn(move || {
        let answer = resolve(&db_path, &key, &track, iwaks_cover::lookup_chain);
        memo.lock().expect("cover memo").publish(&key, answer);
    });
}

/// The cached answer for one album, consulting the provider only on a miss.
/// A song Iwaks downloaded itself came with the address of its cover.
///
/// A transport failure is deliberately **not** stored: caching it would mean one
/// offline minute hid the cover permanently. Only a successful search with no
/// match is remembered as `Missing`.
pub fn resolve(
    db_path: &Path,
    key: &str,
    track: &Track,
    fetch: impl FnOnce(&Song<'_>) -> Result<Option<String>, CoverError>,
) -> Answer {
    if key.is_empty() {
        return Answer::Settled(None);
    }
    let Ok(lib) = Library::open(&db_path.to_string_lossy()) else {
        return Answer::Failed;
    };
    match lib.cached_cover(key).ok().flatten() {
        Some(CoverLookup::Found(url)) => return Answer::Settled(Some(url)),
        known => {
            let own = lib.downloaded_cover(track.id).ok().flatten();
            if let Some(url) = own.and_then(|url| iwaks_cover::public_cover(&url)) {
                let _ = lib.store_cover(key, &CoverLookup::Found(url.clone()));
                return Answer::Settled(Some(url));
            }
            if known.is_some() {
                return Answer::Settled(None);
            }
        }
    }
    let song = song_of(track);
    if iwaks_cover::cover_key(&song).is_empty() {
        return Answer::Settled(None);
    }
    match fetch(&song) {
        Ok(found) => {
            let stored = match &found {
                Some(url) => CoverLookup::Found(url.clone()),
                None => CoverLookup::Missing,
            };
            let _ = lib.store_cover(key, &stored);
            Answer::Settled(found)
        }
        Err(e) => {
            // Deliberately not cached: a transport failure must stay retryable.
            // Logged once here rather than in the crate — a library returns the
            // error, the app reports it.
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("cover for Discord not found out: {e}"),
            );
            Answer::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwaks_cover::CoverError;
    use std::path::PathBuf;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("iwaks-cover-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }
        fn db(&self) -> PathBuf {
            self.0.join("lib.db")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ART: &str = "https://cdn.example/album/600x600bb.jpg";

    fn track() -> Track {
        Track {
            title: "Surabaya".into(),
            artist: Some("Crayon Case".into()),
            album: Some("Surabaya".into()),
            path: "C:/a.flac".into(),
            format: "flac".into(),
            ..Track::default()
        }
    }

    fn found() -> Answer {
        Answer::Settled(Some(ART.to_string()))
    }

    #[test]
    fn a_failed_lookup_is_tried_again_later() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.publish("a", Answer::Failed);
        assert_eq!(memo.on_track("a"), CoverAction::Known(None), "not at once");
        memo.retry_at = Some(Instant::now());
        assert_eq!(memo.on_track("a"), CoverAction::Start);
        memo.publish("a", found());
        assert_eq!(memo.on_track("a"), CoverAction::Known(Some(ART.into())));
    }

    #[test]
    fn a_downloaded_song_uses_the_cover_it_came_with() {
        let tmp = TempDir::new("downloaded");
        let db = tmp.db();
        let mut lib = Library::open(&db.to_string_lossy()).unwrap();
        let mut track = track();
        track.id = lib.upsert_track(&track).unwrap();
        let song = iwaks_library::downloads::NewDownload {
            cover_url: Some("https://i.scdn.co/image/abc".into()),
            ..Default::default()
        };
        let id = lib.add_download(&song).unwrap();
        lib.download_saved(id, track.id).unwrap();
        // Remembered as missing before: the download still knows better.
        lib.store_cover("key", &CoverLookup::Missing).unwrap();
        let answer = resolve(&db, "key", &track, |_| panic!("no need to ask"));
        let expected = Answer::Settled(Some("https://i.scdn.co/image/abc".into()));
        assert_eq!(answer, expected);

        // Also when its tags are too few to look for one.
        track.artist = None;
        let key = key_of(&track);
        assert!(!key.is_empty());
        let answer = resolve(&db, &key, &track, |_| panic!("nothing to ask"));
        assert_eq!(answer, expected);
        track.id += 1;
        let answer = resolve(&db, &key_of(&track), &track, |_| panic!("nothing to ask"));
        assert_eq!(answer, Answer::Settled(None));
    }

    // ---------- CoverMemo ----------

    #[test]
    fn first_sight_of_a_track_starts_a_lookup() {
        let mut memo = CoverMemo::new();
        assert_eq!(memo.on_track("a"), CoverAction::Start);
    }

    #[test]
    fn a_repeat_tick_does_not_start_a_second_lookup() {
        let mut memo = CoverMemo::new();
        assert_eq!(memo.on_track("a"), CoverAction::Start);
        assert_eq!(memo.on_track("a"), CoverAction::Waiting);
    }

    #[test]
    fn a_published_answer_is_reused_without_another_lookup() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.publish("a", found());
        assert_eq!(
            memo.on_track("a"),
            CoverAction::Known(Some(ART.to_string()))
        );
        assert_eq!(
            memo.on_track("a"),
            CoverAction::Known(Some(ART.to_string()))
        );
    }

    #[test]
    fn an_album_without_a_cover_is_a_settled_answer() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.publish("a", Answer::Settled(None));
        assert_eq!(memo.on_track("a"), CoverAction::Known(None));
    }

    #[test]
    fn changing_track_starts_a_new_lookup_and_hides_the_old_cover() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.publish("a", found());
        assert_eq!(memo.on_track("b"), CoverAction::Start);
        // "Waiting" is what keeps album A's sleeve off album B while B resolves.
        assert_eq!(memo.on_track("b"), CoverAction::Waiting);
    }

    /// The slow-lookup race: a lookup for the previous track finishes after the
    /// user skipped to the next one. Its answer must be discarded.
    #[test]
    fn a_late_answer_for_an_abandoned_track_is_dropped() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.on_track("b");
        memo.publish("a", found());
        assert_eq!(
            memo.on_track("b"),
            CoverAction::Waiting,
            "album A's cover must not attach to album B"
        );
    }

    #[test]
    fn an_untagged_track_is_never_looked_up() {
        let mut memo = CoverMemo::new();
        assert_eq!(memo.on_track(""), CoverAction::Known(None));
        assert_eq!(memo.on_track(""), CoverAction::Known(None));
    }

    #[test]
    fn clearing_forgets_the_previous_cover() {
        let mut memo = CoverMemo::new();
        memo.on_track("a");
        memo.publish("a", found());
        memo.clear();
        assert_eq!(memo.on_track("a"), CoverAction::Start);
    }

    // ---------- resolve ----------

    #[test]
    fn a_cached_hit_is_returned_without_asking_the_provider() {
        let tmp = TempDir::new("hit");
        let db = tmp.db();
        let lib = Library::open(&db.to_string_lossy()).unwrap();
        lib.store_cover("key", &CoverLookup::Found(ART.to_string()))
            .unwrap();

        let asked = std::cell::Cell::new(false);
        let answer = resolve(&db, "key", &track(), |_| {
            asked.set(true);
            Ok(Some("https://other/".into()))
        });
        assert_eq!(answer, found());
        assert!(!asked.get(), "a cached album must not hit the network");
    }

    #[test]
    fn a_provider_hit_is_returned_and_remembered() {
        let tmp = TempDir::new("store");
        let db = tmp.db();
        let answer = resolve(&db, "key", &track(), |song| {
            assert_eq!((song.artist, song.title), ("Crayon Case", "Surabaya"));
            Ok(Some(ART.to_string()))
        });
        assert_eq!(answer, found());

        // Second call must be served from the cache.
        let asked = std::cell::Cell::new(false);
        let again = resolve(&db, "key", &track(), |_| {
            asked.set(true);
            Ok(None)
        });
        assert_eq!(again, found());
        assert!(!asked.get());
    }

    #[test]
    fn a_provider_miss_is_remembered_as_no_cover() {
        let tmp = TempDir::new("missing");
        let db = tmp.db();
        assert_eq!(
            resolve(&db, "key", &track(), |_| Ok(None)),
            Answer::Settled(None)
        );

        let asked = std::cell::Cell::new(false);
        assert_eq!(
            resolve(&db, "key", &track(), |_| {
                asked.set(true);
                Ok(Some(ART.to_string()))
            }),
            Answer::Settled(None)
        );
        assert!(!asked.get(), "an album the provider lacks stays un-asked");
    }

    /// The regression that motivates the `Result` split in `iwaks-cover`.
    #[test]
    fn a_transport_failure_is_not_remembered() {
        let tmp = TempDir::new("offline");
        let db = tmp.db();
        assert_eq!(
            resolve(&db, "key", &track(), |_| Err(CoverError::Request(
                "offline".into()
            ))),
            Answer::Failed
        );

        let asked = std::cell::Cell::new(false);
        let retry = resolve(&db, "key", &track(), |_| {
            asked.set(true);
            Ok(Some(ART.to_string()))
        });
        assert_eq!(retry, found(), "the retry must reach the provider");
        assert!(asked.get());
    }

    #[test]
    fn an_untagged_track_never_reaches_the_provider() {
        let tmp = TempDir::new("blank");
        let asked = std::cell::Cell::new(false);
        let answer = resolve(&tmp.db(), "", &Track::default(), |_| {
            asked.set(true);
            Ok(Some(ART.to_string()))
        });
        assert_eq!(answer, Answer::Settled(None));
        assert!(!asked.get());
    }

    #[test]
    fn an_unusable_database_degrades_to_no_cover() {
        // A path that cannot be a database file: no panic, no cover.
        let path = Path::new("C:\\nul\\missing\\lib.db");
        let answer = resolve(path, "key", &track(), |_| Ok(Some(ART.to_string())));
        assert_eq!(answer, Answer::Failed);
    }
}
