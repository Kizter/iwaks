//! Persisting player state across restarts (issue #01).
//!
//! Writes are coalesced: a burst of slider events marks the state dirty and a
//! single database write happens `DEBOUNCE` after the last one, so dragging the
//! volume never writes once per pixel. The mapping between the player's
//! [`PlayerState`] and the storage structs lives here, since this is the only
//! layer that knows both crates.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use iwaks_core::track::Track;
use iwaks_library::db::{Library, LibraryError};
use iwaks_library::persist::{PlayerSettings, SessionSnapshot};
use iwaks_player::shape::Format;
use iwaks_player::{Player, PlayerState, RepeatMode, ReplayGainMode, Shape, SoundMode};

use crate::shapes;

/// How long the writer waits for the event burst to settle before writing.
const DEBOUNCE: Duration = Duration::from_millis(700);

/// Handle that tells the debounce thread player state changed. Cheap and
/// non-blocking; the write happens later and is skipped when nothing plays.
pub struct Persist {
    tx: mpsc::Sender<()>,
    writer: Arc<Writer>,
}

struct Writer {
    db_path: PathBuf,
    player: Arc<Mutex<Option<Arc<Player>>>>,
    /// Set when the stored settings could not be read at startup: what the
    /// player had at the last write. Only what differs from it was changed by
    /// the user; the rest must not replace what is stored.
    unread: Mutex<Option<PlayerSettings>>,
    /// The sound settings and their device at the last write, so that only a
    /// change is stored.
    shape: Mutex<Option<(String, Shape)>>,
    /// The device whose sound the user changed since the last write.
    edited: Mutex<Option<String>>,
}

impl Persist {
    /// Spawn the debounce writer over a shared player handle. The thread ends
    /// when this handle (the only sender) is dropped. `unread` is what
    /// [`restore`] returned.
    pub fn spawn(
        db_path: PathBuf,
        player: Arc<Mutex<Option<Arc<Player>>>>,
        unread: Option<PlayerSettings>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<()>();
        let shape = player.lock().unwrap().as_ref().map(|p| {
            let now = p.snapshot();
            (now.audio_device, now.shape)
        });
        let writer = Arc::new(Writer {
            db_path,
            player,
            unread: Mutex::new(unread),
            shape: Mutex::new(shape),
            edited: Mutex::new(None),
        });
        let this = Arc::clone(&writer);
        std::thread::spawn(move || {
            // Each `recv` opens a burst; drain until it goes quiet, then write.
            while rx.recv().is_ok() {
                while rx.recv_timeout(DEBOUNCE).is_ok() {}
                this.write();
            }
        });
        Self { tx, writer }
    }

    /// Mark the player state dirty (coalesced into the next write).
    pub fn touch(&self) {
        let _ = self.tx.send(());
    }

    /// The user changed the sound of `device`.
    pub fn touch_shape(&self, device: String) {
        *self.writer.edited.lock().unwrap() = Some(device);
        self.touch();
    }

    /// Write right now, for the final flush on exit.
    pub fn flush(&self) {
        self.writer.write();
    }
}

impl Writer {
    fn write(&self) {
        let handle = self.player.lock().unwrap().clone();
        let Some(p) = handle else { return };
        let state = p.snapshot();
        let session = session_from(&state, p.queue_tracks());
        let lib = match Library::open(&self.db_path.to_string_lossy()) {
            Ok(lib) => lib,
            Err(e) => return warn("player settings not saved", &e),
        };
        // One failing must not cost the other.
        if let Err(e) = session.map_or(Ok(()), |s| lib.save_session(&s)) {
            warn("last queue not saved", &e);
        }
        let now = (state.audio_device.clone(), state.shape.clone());
        let mut shape = self.shape.lock().unwrap();
        if shape.as_ref() != Some(&now) {
            let by_user = self.edited.lock().unwrap().take();
            let edited = by_user.is_some_and(|d| shapes::key(&d) == shapes::key(&now.0));
            match shapes::save(&lib, &now.0, &now.1, edited) {
                Ok(()) => *shape = Some(now),
                Err(e) => iwaks_log::line(
                    iwaks_log::Level::Warn,
                    &format!("sound settings not saved: {e}"),
                ),
            }
        }
        let mut unread = self.unread.lock().unwrap();
        if let Err(e) = save_settings(&lib, settings_from(&state), &mut unread) {
            warn("player settings not saved", &e);
        }
    }
}

fn warn(what: &str, e: &LibraryError) {
    iwaks_log::line(iwaks_log::Level::Warn, &format!("{what}: {e}"));
}

fn save_settings(
    lib: &Library,
    now: PlayerSettings,
    unread: &mut Option<PlayerSettings>,
) -> Result<(), LibraryError> {
    let Some(before) = unread else {
        return lib.save_player_settings(&now);
    };
    if now == *before {
        return Ok(());
    }
    let merged = match lib.load_player_settings() {
        Ok(Some(stored)) => changed_only(stored, before, now.clone()),
        // What is stored can never be read, so there is nothing to keep.
        Ok(None) | Err(LibraryError::Serde(_)) => now.clone(),
        Err(e) => return Err(e),
    };
    lib.save_player_settings(&merged)?;
    *before = now;
    Ok(())
}

/// `stored`, with what changed between `before` and `now`.
fn changed_only(
    stored: PlayerSettings,
    before: &PlayerSettings,
    now: PlayerSettings,
) -> PlayerSettings {
    fn pick<T: PartialEq>(stored: T, before: &T, now: T) -> T {
        if now == *before {
            stored
        } else {
            now
        }
    }
    PlayerSettings {
        volume: pick(stored.volume, &before.volume, now.volume),
        mute: pick(stored.mute, &before.mute, now.mute),
        repeat: pick(stored.repeat, &before.repeat, now.repeat),
        shuffle: pick(stored.shuffle, &before.shuffle, now.shuffle),
        speed: pick(stored.speed, &before.speed, now.speed),
        replaygain: pick(stored.replaygain, &before.replaygain, now.replaygain),
        eq_preamp: pick(stored.eq_preamp, &before.eq_preamp, now.eq_preamp),
        eq: pick(stored.eq, &before.eq, now.eq),
        sleep_seconds: pick(
            stored.sleep_seconds,
            &before.sleep_seconds,
            now.sleep_seconds,
        ),
    }
}

/// Bring back the settings of the last run. Returns the player's own when the
/// stored ones could not be read, for [`Persist::spawn`].
pub fn restore_settings(player: &Player, db_path: &Path) -> Option<PlayerSettings> {
    let defaults = settings_from(&player.snapshot());
    let lib = match Library::open(&db_path.to_string_lossy()) {
        Ok(lib) => lib,
        Err(e) => {
            warn("player settings not restored", &e);
            return Some(defaults);
        }
    };
    match lib.load_player_settings() {
        Ok(settings) => {
            if let Some(settings) = settings {
                apply_settings(player, &settings);
                if shapes::exist(db_path) {
                    // Not an update from 1.5.0. Should the device have no sound
                    // of its own, this one must not be louder than it was.
                    let shape = Shape::from_ten_bands(settings.eq_preamp, &settings.eq);
                    player.set_shape(&Shape {
                        headroom: true,
                        ..shape
                    });
                }
            }
            None
        }
        Err(e) => {
            warn("player settings not restored", &e);
            Some(defaults)
        }
    }
}

/// Bring back the last queue and position, once device and mode are in force.
pub fn restore_queue(player: &Player, db_path: &Path) {
    let session = Library::open(&db_path.to_string_lossy()).and_then(|lib| {
        let session = lib.load_session()?;
        session.map_or(Ok(()), |s| restore_session(player, &lib, &s))
    });
    if let Err(e) = session {
        warn("last queue not restored", &e);
    }
}

/// Preamp and bands for 1.5.0. It has no headroom of its own, and would play
/// boosts louder.
fn for_1_5(shape: &Shape) -> (f64, Vec<f64>) {
    let bands = Shape {
        bands: 10,
        imported: None,
        bass: 0.0,
        treble: 0.0,
        ..shape.clone()
    };
    let wanted = shape.preamp - bands.filters(Format::default()).headroom;
    let preamp = wanted.max(-12.0);
    // The preamp goes no lower, so the bands take the rest.
    let rest = wanted - preamp;
    let tidy = |db: f64| (db * 10.0).round() / 10.0;
    let gains = shape.curve(10).into_iter();
    (
        tidy(preamp),
        gains.map(|g| tidy((g + rest).max(-12.0))).collect(),
    )
}

/// Map a live player snapshot to the persisted settings struct.
pub fn settings_from(state: &PlayerState) -> PlayerSettings {
    let (eq_preamp, eq) = for_1_5(&state.shape);
    PlayerSettings {
        volume: state.volume,
        mute: state.mute,
        repeat: repeat_name(state.repeat).to_string(),
        shuffle: state.shuffle,
        speed: state.speed,
        replaygain: replaygain_name(state.replaygain).to_string(),
        eq_preamp,
        eq,
        sleep_seconds: state.sleep_remaining,
    }
}

/// Build the session snapshot, or `None` when there is nothing to resume.
pub fn session_from(state: &PlayerState, queue: Vec<Track>) -> Option<SessionSnapshot> {
    let current = state.current.as_ref()?;
    if queue.is_empty() {
        return None;
    }
    // The queue is already in play order; find the current file inside it so
    // the shuffle permutation is preserved.
    let index = queue
        .iter()
        .position(|t| t.path == current.path)
        .unwrap_or(0);
    Some(SessionSnapshot {
        paths: queue.into_iter().map(|t| t.path).collect(),
        index,
        // After the output was lost the player itself is at 0.
        position: match &state.failure {
            Some(failure) if failure.output => failure.position,
            _ => state.position,
        },
        shuffle: state.shuffle,
    })
}

/// Apply persisted settings to a freshly started player.
pub fn apply_settings(player: &Player, settings: &PlayerSettings) {
    player.set_volume(settings.volume);
    player.set_mute(settings.mute);
    player.set_speed(settings.speed);
    player.set_repeat(parse_repeat(&settings.repeat));
    player.set_shuffle(settings.shuffle);
    player.set_replaygain(parse_replaygain(&settings.replaygain));
    // Until `sound_mode::restore` finds what 1.6.0 stored for the device.
    player.set_shape(&Shape::from_ten_bands(settings.eq_preamp, &settings.eq));
    player.set_sleep_timer(settings.sleep_seconds);
}

/// Rebuild the queue from `lib` and resume the stored position. Tracks whose
/// files are gone are skipped; the current track follows to its new slot.
fn restore_session(
    player: &Player,
    lib: &Library,
    session: &SessionSnapshot,
) -> Result<(), LibraryError> {
    let all = lib.all_tracks()?;
    let by_path: HashMap<&str, &Track> = all.iter().map(|t| (t.path.as_str(), t)).collect();
    let mut tracks = Vec::new();
    let mut index = 0;
    for (i, path) in session.paths.iter().enumerate() {
        if let Some(track) = by_path.get(path.as_str()) {
            if i == session.index {
                index = tracks.len();
            }
            tracks.push((*track).clone());
        }
    }
    if tracks.is_empty() {
        return Ok(());
    }
    // Original does not start by itself: its level is not the one Iwaks shows.
    let paused = player.snapshot().sound_mode == SoundMode::Original;
    player.load_tracks(tracks, index, session.position.max(0.0), paused);
    Ok(())
}

fn repeat_name(mode: RepeatMode) -> &'static str {
    match mode {
        RepeatMode::Off => "off",
        RepeatMode::All => "all",
        RepeatMode::One => "one",
    }
}

fn replaygain_name(mode: ReplayGainMode) -> &'static str {
    match mode {
        ReplayGainMode::Track => "track",
        ReplayGainMode::Album => "album",
        ReplayGainMode::Off => "off",
    }
}

fn parse_repeat(value: &str) -> RepeatMode {
    match value {
        "all" => RepeatMode::All,
        "one" => RepeatMode::One,
        _ => RepeatMode::Off,
    }
}

fn parse_replaygain(value: &str) -> ReplayGainMode {
    match value {
        "album" => ReplayGainMode::Album,
        "off" | "no" => ReplayGainMode::Off,
        _ => ReplayGainMode::Track,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use iwaks_core::track::AudioMetadata;

    fn track(path: &str, title: &str) -> Track {
        let mut t = Track::from_metadata(path, &AudioMetadata::new("flac"), 1, 1);
        t.title = title.to_string();
        t
    }

    pub(crate) fn state() -> PlayerState {
        PlayerState {
            current: Some(track(r"C:\music\b.flac", "B")),
            index: Some(1),
            list_len: 3,
            position: 42.0,
            duration: 200.0,
            paused: false,
            stopped: false,
            volume: 63,
            mute: true,
            repeat: RepeatMode::All,
            shuffle: true,
            queue_version: 7,
            speed: 1.25,
            sleep_remaining: Some(300.0),
            shape: Shape::from_ten_bands(-2.0, &[1.0; 10]),
            headroom_db: 0.0,
            shape_failed: false,
            replaygain: ReplayGainMode::Album,
            audio_device: String::new(),
            prefetched: false,
            failure: None,
            sound_mode: Default::default(),
            replaygain_db: 0.0,
            signal: None,
        }
    }

    #[test]
    fn settings_map_every_persisted_field() {
        let s = settings_from(&state());
        assert_eq!(s.volume, 63);
        assert!(s.mute);
        assert_eq!(s.repeat, "all");
        assert!(s.shuffle);
        assert_eq!(s.speed, 1.25);
        assert_eq!(s.replaygain, "album");
        assert_eq!(s.eq_preamp, -2.0);
        assert_eq!(s.eq, vec![1.0; 10]);
        assert_eq!(s.sleep_seconds, Some(300.0));

        let roomy = Shape {
            headroom: true,
            ..Shape::from_ten_bands(0.0, &[6.0; 10])
        };
        assert_eq!(for_1_5(&roomy), (-9.6, vec![6.0; 10]), "not louder");
        let most = Shape {
            headroom: true,
            ..Shape::from_ten_bands(0.0, &[12.0; 10])
        };
        let (preamp, gains) = for_1_5(&most);
        let there = Shape::from_ten_bands(preamp, &gains).filters(Format::default());
        assert!(there.loudness(44_100).highest <= 0.0);
    }

    #[test]
    fn settings_that_could_not_be_read_are_not_replaced_by_defaults() {
        let lib = Library::open(":memory:").unwrap();
        let stored = settings_from(&state());
        lib.save_player_settings(&stored).unwrap();
        let read = || lib.load_player_settings().unwrap().unwrap();

        let mut live = PlayerSettings {
            volume: 80,
            eq: vec![0.0; 10],
            speed: 1.0,
            ..stored.clone()
        };
        let mut unread = Some(live.clone());
        save_settings(&lib, live.clone(), &mut unread).unwrap();
        assert_eq!(read(), stored, "nothing was changed");

        // Also when it is changed back to what the player started with.
        for volume in [30, 80] {
            live.volume = volume;
            save_settings(&lib, live.clone(), &mut unread).unwrap();
            let expected = PlayerSettings {
                volume,
                ..stored.clone()
            };
            assert_eq!(read(), expected, "only the volume");
        }
    }

    #[test]
    fn damaged_settings_are_replaced_once_the_user_changes_something() {
        let lib = Library::open(":memory:").unwrap();
        let key = iwaks_library::persist::SETTING_PLAYER;
        lib.set_setting(key, "{").unwrap();
        let mut live = settings_from(&state());
        let mut unread = Some(live.clone());
        save_settings(&lib, live.clone(), &mut unread).unwrap();
        assert_eq!(lib.setting(key).unwrap().as_deref(), Some("{"));

        live.volume = 5;
        save_settings(&lib, live.clone(), &mut unread).unwrap();
        assert_eq!(lib.load_player_settings().unwrap(), Some(live));
    }

    #[test]
    fn enum_names_roundtrip() {
        for mode in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
            assert_eq!(parse_repeat(repeat_name(mode)), mode);
        }
        for mode in [
            ReplayGainMode::Track,
            ReplayGainMode::Album,
            ReplayGainMode::Off,
        ] {
            assert_eq!(parse_replaygain(replaygain_name(mode)), mode);
        }
    }

    #[test]
    fn session_follows_play_order_and_current_slot() {
        let queue = vec![
            track(r"C:\music\a.flac", "A"),
            track(r"C:\music\b.flac", "B"),
            track(r"C:\music\c.flac", "C"),
        ];
        let s = session_from(&state(), queue).expect("session");
        assert_eq!(
            s.paths,
            vec![r"C:\music\a.flac", r"C:\music\b.flac", r"C:\music\c.flac"]
        );
        assert_eq!(s.index, 1, "index into the play-order list");
        assert_eq!(s.position, 42.0);
        assert!(s.shuffle);

        let mut lost = state();
        lost.position = 0.0;
        lost.failure = Some(iwaks_player::PlayFailure {
            title: "B".into(),
            count: 1,
            output: true,
            position: 42.0,
        });
        let s = session_from(&lost, vec![track(r"C:\music\b.flac", "B")]).unwrap();
        assert_eq!(s.position, 42.0, "the device was unplugged");
    }

    #[test]
    fn session_is_none_without_something_to_resume() {
        let mut idle = state();
        idle.current = None;
        assert!(session_from(&idle, vec![track(r"C:\music\a.flac", "A")]).is_none());
        assert!(session_from(&state(), Vec::new()).is_none());
    }
}
