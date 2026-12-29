//! Deciding when a track counts as played, and logging it (issue #35).

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iwaks_library::db::Library;
use iwaks_player::PlayerState;

/// How long a track has to be heard before it counts, so skipping through a
/// queue does not fill the history. Short tracks count at half their length.
const HEARD: Duration = Duration::from_secs(10);

/// Longest gap between two player updates that still counts as listening. They
/// normally arrive every 100 ms; a longer gap means the computer slept.
const MAX_GAP: Duration = Duration::from_secs(1);

/// Follows the player updates and reports each track once it has been heard.
///
/// It measures elapsed time, not the playback position: a restored session
/// jumps straight to where it stopped, and that is not listening.
#[derive(Default)]
pub struct PlayTracker {
    track_id: Option<i64>,
    heard: Duration,
    last_tick: Option<Instant>,
    reported: bool,
}

impl PlayTracker {
    /// Feed one update; returns the track id the moment it counts as played.
    pub fn on_state(&mut self, state: &PlayerState, now: Instant) -> Option<i64> {
        let current = state.current.as_ref().filter(|_| !state.stopped);
        let id = current.map(|t| t.id);
        if id != self.track_id {
            *self = Self {
                track_id: id,
                ..Self::default()
            };
        }
        let id = id?;
        if state.paused {
            self.last_tick = None;
            return None;
        }
        if let Some(last) = self.last_tick.replace(now) {
            let gap = now.saturating_duration_since(last);
            if gap <= MAX_GAP {
                self.heard += gap;
            }
        }
        if self.reported || self.heard < needed(state.duration) {
            return None;
        }
        self.reported = true;
        Some(id)
    }
}

fn needed(duration_secs: f64) -> Duration {
    if duration_secs.is_finite() && duration_secs > 0.0 {
        HEARD.min(Duration::from_secs_f64(
            (duration_secs / 2.0).min(HEARD.as_secs_f64()),
        ))
    } else {
        HEARD
    }
}

/// Start the thread that writes plays to the library, so the playback thread
/// never waits for the database. It ends when the sender is dropped.
/// `on_saved` runs after each play that was stored.
pub fn spawn_writer(db_path: PathBuf, on_saved: impl Fn() + Send + 'static) -> mpsc::Sender<i64> {
    let (tx, rx) = mpsc::channel::<i64>();
    std::thread::spawn(move || {
        for track_id in rx {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let result = Library::open(&db_path.to_string_lossy())
                .and_then(|lib| lib.record_play(track_id, now));
            match result {
                Ok(true) => on_saved(),
                Ok(false) => {} // no longer in the library
                Err(e) => iwaks_log::line(
                    iwaks_log::Level::Warn,
                    &format!("could not save play history: {e}"),
                ),
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwaks_core::track::{AudioMetadata, Track};
    use iwaks_player::{RepeatMode, ReplayGainMode};

    fn playing(id: i64, duration: f64) -> PlayerState {
        let mut track = Track::from_metadata("/m/a.flac", &AudioMetadata::new("flac"), 1, 1);
        track.id = id;
        PlayerState {
            current: Some(track),
            index: Some(0),
            list_len: 1,
            position: 0.0,
            duration,
            paused: false,
            stopped: false,
            volume: 100,
            mute: false,
            repeat: RepeatMode::Off,
            shuffle: false,
            queue_version: 1,
            speed: 1.0,
            sleep_remaining: None,
            shape: Default::default(),
            headroom_db: 0.0,
            shape_failed: false,
            replaygain: ReplayGainMode::Off,
            audio_device: String::new(),
            prefetched: false,
            failure: None,
            sound_mode: Default::default(),
            replaygain_db: 0.0,
            signal: None,
        }
    }

    /// Feed `ms` of updates every 100 ms, moving `clock` along.
    fn feed(
        tracker: &mut PlayTracker,
        clock: &mut Instant,
        state: &PlayerState,
        ms: u64,
    ) -> Vec<i64> {
        (0..ms / 100)
            .filter_map(|_| {
                *clock += Duration::from_millis(100);
                tracker.on_state(state, *clock)
            })
            .collect()
    }

    #[test]
    fn a_track_counts_once_after_ten_seconds() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let state = playing(7, 200.0);
        assert!(feed(&mut t, &mut clock, &state, 9_900).is_empty());
        assert_eq!(feed(&mut t, &mut clock, &state, 60_000), [7]);
    }

    #[test]
    fn skipping_through_a_queue_records_nothing() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        for id in 1..=5 {
            assert!(feed(&mut t, &mut clock, &playing(id, 200.0), 5_000).is_empty());
        }
    }

    #[test]
    fn a_restored_position_is_not_listening() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let mut state = playing(7, 200.0);
        state.position = 150.0;
        assert!(feed(&mut t, &mut clock, &state, 1_000).is_empty());
    }

    #[test]
    fn paused_time_does_not_count_but_heard_time_is_kept() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let state = playing(7, 200.0);
        let mut paused = state.clone();
        paused.paused = true;
        assert!(feed(&mut t, &mut clock, &state, 6_000).is_empty());
        assert!(feed(&mut t, &mut clock, &paused, 60_000).is_empty());
        assert_eq!(feed(&mut t, &mut clock, &state, 6_000), [7]);
    }

    #[test]
    fn a_sleeping_computer_does_not_count() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let state = playing(7, 200.0);
        feed(&mut t, &mut clock, &state, 1_000);
        clock += Duration::from_secs(3_600);
        assert_eq!(t.on_state(&state, clock), None);
    }

    #[test]
    fn a_short_track_counts_at_half_its_length() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let state = playing(7, 8.0);
        assert!(feed(&mut t, &mut clock, &state, 3_900).is_empty());
        assert_eq!(feed(&mut t, &mut clock, &state, 500), [7]);
    }

    #[test]
    fn the_writer_stores_a_play_and_then_says_so() {
        let dir = std::env::temp_dir().join(format!("iwaks-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("iwaks.db");
        let mut lib = Library::open(&db.to_string_lossy()).unwrap();
        let track = Track::from_metadata("/m/a.flac", &AudioMetadata::new("flac"), 1, 1);
        let id = lib.upsert_track(&track).unwrap();

        let (saved_tx, saved_rx) = mpsc::channel();
        let plays = spawn_writer(db, move || saved_tx.send(()).unwrap());
        plays.send(id + 1).unwrap(); // not in the library: skipped, no signal
        plays.send(id).unwrap();
        saved_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(lib.recently_played(5).unwrap().len(), 1);
        drop(plays);
        // The channel closes once the writer has ended, without a second signal.
        assert!(saved_rx.recv_timeout(Duration::from_secs(10)).is_err());

        drop(lib);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playing_it_again_after_another_track_counts_again() {
        let (mut t, mut clock) = (PlayTracker::default(), Instant::now());
        let (a, b) = (playing(1, 200.0), playing(2, 200.0));
        let mut plays = feed(&mut t, &mut clock, &a, 11_000);
        plays.extend(feed(&mut t, &mut clock, &b, 11_000));
        plays.extend(feed(&mut t, &mut clock, &a, 11_000));
        assert_eq!(plays, [1, 2, 1]);
    }
}
