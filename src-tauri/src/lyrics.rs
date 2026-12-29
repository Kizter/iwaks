//! Where a song's lyrics come from: its own files first, then what was saved
//! before, and only then the internet, if the user allowed that.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use iwaks_core::track::AudioMetadata;
use iwaks_cover::lyrics::{LyricsError, LyricsHit, LyricsQuery, SAME_LENGTH};
use iwaks_library::lyrics_cache::{LyricsCache, Saved, SavedLyrics};
use iwaks_tags::lyrics::{from_text, Lyrics};
use iwaks_tags::TagError;
use serde::Serialize;
use tauri::State;

use crate::{open_lib, read_setting, AppState};

/// Setting that allows online lookups; anything but `"true"` is off.
pub const SETTING_ONLINE_LYRICS: &str = "lyrics.online";
/// LRCLIB takes no longer songs.
const MAX_SECONDS: i64 = 3600;
const MAX_SEARCH: usize = 200;
const MAX_PICK: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    File,
    Saved,
    Online,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LyricsAnswer {
    Found {
        lyrics: Lyrics,
        source: Source,
    },
    Instrumental,
    NotFound,
    /// The files have none, and looking online is not allowed.
    Off,
    /// Without title and artist only the file name is left, which is private.
    NeedsTags,
    TooLong,
    FileError,
    Offline,
    Busy {
        seconds: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LyricsReply {
    online: bool,
    /// The title is a tag. Otherwise it is the file name, which the page must not
    /// suggest as a search.
    tagged: bool,
    #[serde(flatten)]
    answer: LyricsAnswer,
}

/// What the lookups share.
pub struct LyricsState {
    pub online: AtomicBool,
    /// The file whose lyrics are on screen; lookups for others are pointless.
    wanted: Mutex<String>,
    /// The files being looked up right now.
    busy: Mutex<HashSet<String>>,
    done: Condvar,
    cache: PathBuf,
}

/// Until this is dropped, others wait who want the lyrics of the same file.
struct Turn<'a>(&'a LyricsState, &'a str);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap().remove(self.1);
        self.0.done.notify_all();
    }
}

impl LyricsState {
    pub fn new(db_path: &Path) -> Arc<Self> {
        let online = read_setting(db_path, SETTING_ONLINE_LYRICS).is_some_and(|v| v == "true");
        Arc::new(Self {
            online: AtomicBool::new(online),
            wanted: Mutex::default(),
            busy: Mutex::default(),
            done: Condvar::new(),
            cache: db_path.with_file_name("lyrics.db"),
        })
    }

    /// Two windows can show the same song. The second one then finds what the
    /// first one saved, instead of asking LRCLIB again.
    fn turn<'a>(&'a self, path: &'a str) -> Turn<'a> {
        let busy = self.busy.lock().unwrap();
        let mut busy = self
            .done
            .wait_while(busy, |busy| busy.contains(path))
            .unwrap();
        busy.insert(path.to_owned());
        Turn(self, path)
    }

    fn is_online(&self) -> bool {
        self.online.load(Ordering::SeqCst)
    }

    /// `None` when the file is unusable: lyrics still work, only unsaved.
    fn open_cache(&self) -> Option<LyricsCache> {
        logged("open the saved lyrics", LyricsCache::open(&self.cache))
    }

    fn reply(&self, song: Option<&AudioMetadata>, answer: LyricsAnswer) -> LyricsReply {
        LyricsReply {
            online: self.is_online(),
            tagged: has_title(song),
            answer,
        }
    }
}

fn logged<T, E: std::fmt::Display>(what: &str, result: Result<T, E>) -> Option<T> {
    result
        .map_err(|e| {
            iwaks_log::line(iwaks_log::Level::Warn, &format!("could not {what} ({e})"));
        })
        .ok()
}

/// Same song, same row, whichever file it is in. Blank without title or artist.
fn cache_key(song: Option<&AudioMetadata>) -> String {
    match song.map(|s| (tag(&s.title), tag(&s.artist), seconds(s))) {
        Some((Some(title), Some(artist), seconds)) => {
            format!("{title}\u{1f}{artist}\u{1f}{seconds}").to_lowercase()
        }
        _ => String::new(),
    }
}

fn tag(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

fn has_title(song: Option<&AudioMetadata>) -> bool {
    song.is_some_and(|s| tag(&s.title).is_some())
}

fn seconds(song: &AudioMetadata) -> i64 {
    (song.duration_ms + 500) / 1000
}

fn resolve(
    path: &str,
    local: Result<Option<Lyrics>, TagError>,
    song: Option<&AudioMetadata>,
    cache: Option<&LyricsCache>,
    online: &dyn Fn() -> bool,
    find: &dyn Fn(&LyricsQuery<'_>) -> Result<Option<LyricsHit>, LyricsError>,
) -> LyricsAnswer {
    if let Ok(Some(lyrics)) = local {
        return LyricsAnswer::Found {
            lyrics,
            source: Source::File,
        };
    }
    let key = cache_key(song);
    let saved = cache.and_then(|c| logged("read the saved lyrics", c.get(path, &key)).flatten());
    if let Some(Saved::Lyrics(text)) = &saved {
        return shown(text, Source::Saved);
    }
    let (Ok(_), Some(song)) = (local, song) else {
        return LyricsAnswer::FileError;
    };
    if !online() {
        return LyricsAnswer::Off;
    }
    let (Some(title), Some(artist)) = (tag(&song.title), tag(&song.artist)) else {
        return LyricsAnswer::NeedsTags;
    };
    let duration_secs = match seconds(song) {
        ..=0 => return LyricsAnswer::FileError,
        s if s > MAX_SECONDS => return LyricsAnswer::TooLong,
        s => s as u32,
    };
    if saved == Some(Saved::Missing) {
        return LyricsAnswer::NotFound;
    }

    let found = find(&LyricsQuery {
        title,
        artist,
        duration_secs,
    });
    // Turned off while the request was under way.
    if !online() {
        return LyricsAnswer::Off;
    }
    let outcome = match found {
        Ok(Some(hit)) => Saved::Lyrics(text_of(&hit)),
        Ok(None) => Saved::Missing,
        Err(LyricsError::Busy { seconds }) => return LyricsAnswer::Busy { seconds },
        Err(e) => {
            iwaks_log::line(iwaks_log::Level::Warn, &format!("lyrics lookup: {e}"));
            return LyricsAnswer::Offline;
        }
    };
    if let Some(cache) = cache {
        logged("save lyrics", cache.store(&key, &outcome));
    }
    match &outcome {
        Saved::Lyrics(text) => shown(text, Source::Online),
        Saved::Missing => LyricsAnswer::NotFound,
    }
}

fn text_of(hit: &LyricsHit) -> SavedLyrics {
    SavedLyrics {
        synced: hit.synced.clone(),
        plain: hit.plain.clone(),
        instrumental: hit.instrumental,
    }
}

fn shown(text: &SavedLyrics, source: Source) -> LyricsAnswer {
    match from_text(text.synced.as_deref(), text.plain.as_deref()) {
        Some(lyrics) => LyricsAnswer::Found { lyrics, source },
        None if text.instrumental => LyricsAnswer::Instrumental,
        None => LyricsAnswer::NotFound,
    }
}

/// The user's choice as it is kept. Another recording has the same words at
/// other times, so only the words are taken from it.
fn picked(hit: &LyricsHit, song_seconds: f64) -> SavedLyrics {
    let mut text = text_of(hit);
    if (hit.duration - song_seconds).abs() > SAME_LENGTH {
        if text.plain.is_none() {
            text.plain = from_text(text.synced.as_deref(), None).map(|lyrics| {
                let lines: Vec<_> = lyrics.timed.into_iter().map(|line| line.text).collect();
                lines.join("\n")
            });
        }
        text.synced = None;
    }
    text
}

/// What a failed search tells the user.
fn search_error(e: LyricsError) -> String {
    match e {
        LyricsError::Busy { seconds } => {
            format!("LRCLIB is busy. Try again in {seconds} seconds.")
        }
        e => {
            iwaks_log::line(iwaks_log::Level::Warn, &format!("lyrics search: {e}"));
            "LRCLIB could not be reached.".into()
        }
    }
}

const TURNED_OFF: &str = "Online lyrics are turned off.";

fn search_in(
    text: &str,
    online: impl Fn() -> bool,
    search: impl Fn(&str) -> Result<Vec<LyricsHit>, LyricsError>,
) -> Result<Vec<LyricsHit>, String> {
    if !online() {
        return Err(TURNED_OFF.into());
    }
    let text: String = text.trim().chars().take(MAX_SEARCH).collect();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    search(&text).map_err(|e| {
        if online() {
            search_error(e)
        } else {
            TURNED_OFF.into()
        }
    })
}

/// Off the async threads: this reads files and waits for the network.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_lyrics(path: String, state: State<'_, AppState>) -> Result<LyricsReply, String> {
    let shared = Arc::clone(&state.lyrics);
    *shared.wanted.lock().unwrap() = path.clone();
    blocking(move || {
        let _turn = shared.turn(&path);
        let file = Path::new(&path);
        let wanted = || shared.is_online() && *shared.wanted.lock().unwrap() == path;
        let song = iwaks_tags::read::read_metadata(file).ok();
        let answer = resolve(
            &path,
            iwaks_tags::lyrics::read_lyrics(file),
            song.as_ref(),
            shared.open_cache().as_ref(),
            &|| shared.is_online(),
            &|query| iwaks_cover::lyrics::find(query, wanted),
        );
        shared.reply(song.as_ref(), answer)
    })
    .await
}

/// Search with text the user typed.
#[tauri::command]
pub async fn search_lyrics(
    text: String,
    state: State<'_, AppState>,
) -> Result<Vec<LyricsHit>, String> {
    let shared = Arc::clone(&state.lyrics);
    blocking(move || {
        let online = || shared.is_online();
        search_in(&text, online, |text| {
            iwaks_cover::lyrics::search(text, online)
        })
    })
    .await?
}

/// Use this result for this file from now on.
#[tauri::command]
pub async fn pick_lyrics(
    path: String,
    hit: LyricsHit,
    state: State<'_, AppState>,
) -> Result<LyricsReply, String> {
    let size = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    if size(&hit.synced) + size(&hit.plain) > MAX_PICK {
        return Err("Those lyrics are too long.".into());
    }
    let shared = Arc::clone(&state.lyrics);
    blocking(move || {
        let song = iwaks_tags::read::read_metadata(Path::new(&path)).ok();
        // Without a length the times cannot be trusted either.
        let length = song.as_ref().map_or(0.0, |s| s.duration_ms as f64 / 1000.0);
        let text = picked(&hit, length);
        shared
            .open_cache()
            .and_then(|cache| logged("save the picked lyrics", cache.pick(&path, &text)))
            .ok_or(
                "Iwaks couldn't save your choice. Clearing downloaded lyrics in Settings may help.",
            )?;
        Ok(shared.reply(song.as_ref(), shown(&text, Source::Saved)))
    })
    .await?
}

#[tauri::command]
pub fn get_online_lyrics(state: State<'_, AppState>) -> bool {
    state.lyrics.is_online()
}

#[tauri::command]
pub fn set_online_lyrics(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    // Off takes effect at once, even if it cannot be saved.
    if !enabled {
        state.lyrics.online.store(false, Ordering::SeqCst);
    }
    open_lib(&state)?
        .set_setting(
            SETTING_ONLINE_LYRICS,
            if enabled { "true" } else { "false" },
        )
        .map_err(|e| e.to_string())?;
    state.lyrics.online.store(enabled, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn clear_saved_lyrics(state: State<'_, AppState>) -> Result<(), String> {
    let shared = Arc::clone(&state.lyrics);
    blocking(move || clear(&shared.cache)).await?
}

/// A file that cannot be emptied is damaged, and holds nothing worth keeping.
fn clear(path: &Path) -> Result<(), String> {
    match LyricsCache::open(path).and_then(|cache| cache.clear()) {
        Ok(()) => Ok(()),
        Err(e) if e.is_busy() => Err(e.to_string()),
        Err(_) => std::fs::remove_file(path).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn song() -> AudioMetadata {
        AudioMetadata {
            title: Some("Hello".into()),
            artist: Some("Adele".into()),
            duration_ms: 295_500,
            ..AudioMetadata::new("flac")
        }
    }

    fn hit(duration: f64) -> LyricsHit {
        LyricsHit {
            id: 1,
            title: "Hello".into(),
            artist: "Adele".into(),
            album: String::new(),
            duration,
            instrumental: false,
            synced: Some("[00:01.00]One\n[00:02.00]Two".into()),
            plain: None,
        }
    }

    fn memory() -> LyricsCache {
        LyricsCache::open(Path::new(":memory:")).unwrap()
    }

    fn lyrics(text: &str) -> Lyrics {
        from_text(None, Some(text)).unwrap()
    }

    fn unreadable() -> Result<Option<Lyrics>, TagError> {
        Err(TagError::NoProperties)
    }

    fn never(_: &LyricsQuery<'_>) -> Result<Option<LyricsHit>, LyricsError> {
        panic!("asked online")
    }

    fn source(answer: LyricsAnswer) -> Source {
        match answer {
            LyricsAnswer::Found { source, .. } => source,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn one_song_is_looked_up_by_one_window_at_a_time() {
        use std::sync::atomic::AtomicUsize;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = LyricsState::new(&dir.join("iwaks.db"));
        let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let _turn = state.turn("a.flac");
                    most.fetch_max(inside.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(20));
                    inside.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(most.into_inner(), 1);

        // Another song does not wait.
        let _a = state.turn("a.flac");
        drop(state.turn("b.flac"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn the_users_own_lyrics_come_first() {
        let cache = memory();
        cache.pick("a", &text_of(&hit(295.0))).unwrap();
        let own = Ok(Some(lyrics("mine")));
        let answer = resolve("a", own, Some(&song()), Some(&cache), &|| true, &never);
        assert_eq!(source(answer), Source::File);
    }

    #[test]
    fn saved_lyrics_show_while_the_setting_is_off() {
        let cache = memory();
        let key = cache_key(Some(&song()));
        cache
            .store(&key, &Saved::Lyrics(text_of(&hit(295.0))))
            .unwrap();
        let answer = resolve(
            "a",
            Ok(None),
            Some(&song()),
            Some(&cache),
            &|| false,
            &never,
        );
        assert_eq!(source(answer), Source::Saved);
    }

    #[test]
    fn off_never_asks() {
        let answer = resolve("a", Ok(None), Some(&song()), None, &|| false, &never);
        assert_eq!(answer, LyricsAnswer::Off);
    }

    #[test]
    fn a_file_name_is_never_sent() {
        for (title, artist) in [
            (None, Some("A")),
            (Some("  "), Some("A")),
            (Some("T"), None),
        ] {
            let untagged = AudioMetadata {
                title: title.map(str::to_string),
                artist: artist.map(str::to_string),
                ..song()
            };
            let answer = resolve("a", Ok(None), Some(&untagged), None, &|| true, &never);
            assert_eq!(answer, LyricsAnswer::NeedsTags);
        }
    }

    #[test]
    fn an_unreadable_file_is_not_looked_up() {
        let answer = resolve("a", unreadable(), Some(&song()), None, &|| true, &never);
        assert_eq!(answer, LyricsAnswer::FileError);
        let answer = resolve("a", Ok(None), None, None, &|| true, &never);
        assert_eq!(answer, LyricsAnswer::FileError);
    }

    #[test]
    fn a_pick_helps_a_file_whose_lyrics_are_unreadable() {
        let cache = memory();
        cache.pick("a", &text_of(&hit(295.0))).unwrap();
        let answer = resolve("a", unreadable(), None, Some(&cache), &|| false, &never);
        assert_eq!(source(answer), Source::Saved);
    }

    #[test]
    fn songs_over_an_hour_are_not_looked_up() {
        let long = AudioMetadata {
            duration_ms: 3_601_000,
            ..song()
        };
        let answer = resolve("a", Ok(None), Some(&long), None, &|| true, &never);
        assert_eq!(answer, LyricsAnswer::TooLong);
    }

    #[test]
    fn a_file_without_a_readable_length_is_not_looked_up() {
        let unknown = AudioMetadata {
            duration_ms: 0,
            ..song()
        };
        let answer = resolve("a", Ok(None), Some(&unknown), None, &|| true, &never);
        assert_eq!(answer, LyricsAnswer::FileError);
    }

    #[test]
    fn a_found_song_is_saved_for_next_time() {
        let cache = memory();
        let find = |query: &LyricsQuery<'_>| {
            assert_eq!(
                (query.title, query.artist, query.duration_secs),
                ("Hello", "Adele", 296)
            );
            Ok(Some(hit(295.0)))
        };
        let answer = resolve("a", Ok(None), Some(&song()), Some(&cache), &|| true, &find);
        assert_eq!(source(answer), Source::Online);
        let again = resolve("b", Ok(None), Some(&song()), Some(&cache), &|| true, &never);
        assert_eq!(
            source(again),
            Source::Saved,
            "the same song in another file"
        );
    }

    #[test]
    fn turning_it_off_during_a_lookup_discards_the_answer() {
        let cache = memory();
        let on = Cell::new(true);
        let find = |_: &LyricsQuery<'_>| {
            on.set(false);
            Ok(Some(hit(295.0)))
        };
        let answer = resolve(
            "a",
            Ok(None),
            Some(&song()),
            Some(&cache),
            &|| on.get(),
            &find,
        );
        assert_eq!(answer, LyricsAnswer::Off);
        assert_eq!(cache.get("a", &cache_key(Some(&song()))).unwrap(), None);
    }

    #[test]
    fn failures_are_not_remembered() {
        let cache = memory();
        let ask = |outcome: Result<Option<LyricsHit>, LyricsError>| {
            let find = |_: &LyricsQuery<'_>| outcome.clone();
            resolve("a", Ok(None), Some(&song()), Some(&cache), &|| true, &find)
        };
        let saved = || cache.get("a", &cache_key(Some(&song()))).unwrap();
        for e in [
            LyricsError::Unavailable("x".into()),
            LyricsError::Malformed,
            LyricsError::Cancelled,
        ] {
            assert_eq!(ask(Err(e)), LyricsAnswer::Offline);
            assert_eq!(saved(), None);
        }
        let busy = ask(Err(LyricsError::Busy { seconds: 7 }));
        assert_eq!(busy, LyricsAnswer::Busy { seconds: 7 });
        assert_eq!(saved(), None);
        assert_eq!(ask(Ok(None)), LyricsAnswer::NotFound);
        assert_eq!(saved(), Some(Saved::Missing));
    }

    #[test]
    fn a_broken_cache_does_not_stop_lyrics() {
        let find = |_: &LyricsQuery<'_>| Ok(Some(hit(295.0)));
        let answer = resolve("a", Ok(None), Some(&song()), None, &|| true, &find);
        assert_eq!(source(answer), Source::Online);
    }

    #[test]
    fn search_is_refused_while_off() {
        let refused = search_in("x", || false, |_| panic!("asked"));
        assert_eq!(refused, Err(TURNED_OFF.to_string()));
        assert_eq!(search_in("  ", || true, |_| panic!("asked")), Ok(vec![]));
    }

    #[test]
    fn a_long_search_is_cut_off() {
        let result = search_in(
            &"あ".repeat(500),
            || true,
            |text| {
                assert_eq!(text.chars().count(), MAX_SEARCH);
                Ok(vec![])
            },
        );
        assert_eq!(result, Ok(vec![]));
    }

    #[test]
    fn a_pick_of_another_length_is_saved_without_timing() {
        let same = picked(&hit(296.0), 295.5);
        assert!(same.synced.is_some());
        let other = picked(&hit(275.0), 295.5);
        assert_eq!(other.synced, None);
        assert_eq!(other.plain.as_deref(), Some("One\nTwo"));
    }

    #[test]
    fn clearing_also_gets_rid_of_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-clear-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lyrics.db");
        std::fs::write(&path, b"garbage, not a database".repeat(50)).unwrap();
        assert_eq!(clear(&path), Ok(()));
        assert!(LyricsCache::open(&path).is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_song_counts_as_tagged_only_with_its_own_title() {
        assert!(has_title(Some(&song())));
        for title in [None, Some("  ".to_string())] {
            let untagged = AudioMetadata { title, ..song() };
            assert!(!has_title(Some(&untagged)));
        }
        assert!(!has_title(None), "unreadable");
    }

    #[test]
    fn a_cache_that_fails_later_does_not_stop_lyrics() {
        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lyrics.db");
        let cache = LyricsCache::open(&path).unwrap();
        std::fs::write(&path, b"garbage, not a database".repeat(1000)).unwrap();
        assert!(cache.get("a", "k").is_err());
        let find = |_: &LyricsQuery<'_>| Ok(Some(hit(295.0)));
        let answer = resolve("a", Ok(None), Some(&song()), Some(&cache), &|| true, &find);
        assert_eq!(source(answer), Source::Online);
        drop(cache);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_page_gets_one_flat_object() {
        let reply = LyricsReply {
            online: true,
            tagged: false,
            answer: LyricsAnswer::Busy { seconds: 7 },
        };
        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::json!({"online": true, "tagged": false, "kind": "busy", "seconds": 7})
        );
    }
}
