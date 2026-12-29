//! libmpv-backed player: queue, commands and a background event pump.
//!
//! # Model
//! * **Single-owner mpv access, from birth.** Libmpv 0.39+ runs the playback
//!   core on the thread that created and initialized the `mpv_handle`;
//!   synchronous calls (`command`, property reads) submitted from other
//!   threads are only serviced while that owner thread is inside the client
//!   API — and a cross-thread `mpv_wakeup` racing a synchronous call can
//!   deadlock that call. So the pump thread does *everything*: create →
//!   options → initialize → `wait_event` → commands, and **no other thread
//!   ever touches the handle**. Other threads push a [`Cmd`]; the pump
//!   picks it up at its next loop (≤ the 100 ms `wait_event` timeout).
//! * Queue position + repeat live in [`Queue`] (pure logic, see `queue.rs`).
//!   Values are never mutated; builders return new objects.
//! * Every pump wake (~4 Hz + on each command/event) recomputes the full
//!   [`PlayerState`] and stores it in a shared slot, then pushes it to the
//!   [`StateSink`]. `snapshot()` just clones that slot — no mpv access.
//! * `END_FILE` events drive auto-advance / stop; a file mpv can't play ends
//!   with `EndFileReason::Error` and is skipped, but not forever: see
//!   [`Player::on_failure`].
//!
//! # Shutdown
//! `shutdown()` is deterministic: set `cancelled`; the pump's 100 ms
//! `wait_event` timeout lets it notice and exit, then join. libmpv is
//! released from `Mpv::drop` only after the pump exited.
//!
//! Tests run headless (`ao=null`); when no libmpv DLL is present they skip.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use iwaks_core::track::Track;
use serde::Serialize;

use crate::engine::Engine;
use crate::ffi::{EndFileReason, Mpv, MpvEvent, ERROR_AUDIO_OUTPUT};
use crate::output::{output_plan, verdict, AudioParams, Choices, OutputPlan, Signal, SoundMode};
use crate::queue::{Queue, RepeatMode};
use crate::shape::{Format, Shape};

mod effects;

use effects::Effects;

/// Seconds of core runtime the pump grants libmpv per `wait_event` call.
/// Too-short slices starve the playback core (position then advances far
/// slower than real time); this value balances that against command latency.
const WAIT_SLICE: f64 = 0.1;
/// Minimum interval between state-refresh ticks (the pump's ~10 Hz clock).
const TICK_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// Pump slice while anything ramps: finer than [WAIT_SLICE], so that the steps
/// are not audible as a staircase (issue #27).
const FADE_SLICE: f64 = 0.01;

/// Playback behaviour knobs applied at startup.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Null audio output — headless (tests/CI, no device required).
    pub ao_null: bool,
    /// WASAPI exclusive mode (bit-perfect). **Default off**: exclusive mode
    /// silences every other app on the machine sample-accurately for the
    /// whole session, which surprised users ("Discord/YouTube go quiet while
    /// Iwaks runs"). Shared mode keeps other apps audible and is the default.
    /// Deviation from design §4.2 "bit-perfect".
    pub audio_exclusive: bool,
    /// mpv `audio-device` name; empty means "let the OS pick" (issue #23).
    pub audio_device: String,
}

/// One entry of mpv's `audio-device-list` (issue #23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    /// mpv's identifier — what gets sent back to select it.
    pub name: String,
    /// Human label shown in the picker.
    pub description: String,
}

/// How long a caller waits for the pump to answer a device request. The pump
/// wakes at least every [`WAIT_SLICE`], so this is generous; it only exists so
/// a wedged audio stack cannot hang the UI thread forever.
const DEVICE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Opening an exclusive output can take a while on some drivers.
const OUTPUT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Why [`Player::set_output`] did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputError {
    /// It did not happen. The state says what is in force.
    Refused(String),
    /// It was started and did not end: it may still take effect.
    Unknown,
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => f.write_str(why),
            Self::Unknown => f.write_str("the audio driver does not answer"),
        }
    }
}

/// Crossfade preferences (issue #27). `enabled` is the separate flag the plan
/// settled on: a duration of 0 must be able to mean "very short fade", not
/// "off".
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crossfade {
    pub enabled: bool,
    /// Seconds of overlap requested. Only read when `enabled`.
    pub seconds: f64,
}

impl Default for Crossfade {
    fn default() -> Self {
        Self {
            enabled: false,
            seconds: DEFAULT_CROSSFADE_SECONDS,
        }
    }
}

/// The value the plan's D1 decision settled on.
pub const DEFAULT_CROSSFADE_SECONDS: f64 = 3.0;

/// Never prefetch on a window shorter than this, whatever the user asks for: a
/// fade window has to be long enough to be audible at all.
const MIN_CROSSFADE_SECONDS: f64 = 0.5;

impl Crossfade {
    /// The overlap to actually use, or `None` when crossfade is off or the
    /// request is unusable.
    fn window(&self) -> Option<f64> {
        if !self.enabled || !self.seconds.is_finite() {
            return None;
        }
        Some(self.seconds.max(MIN_CROSSFADE_SECONDS))
    }
}

/// As far as the library knows it. The channels come from libmpv later.
fn song_format(track: &Track) -> Format {
    let other = Format::default();
    Format {
        rate: track.sample_rate.filter(|r| *r > 0).unwrap_or(other.rate),
        ..other
    }
}

/// Set libmpv's pause flag, reporting failure.
fn set_pause(core: &Mpv, paused: bool) -> Result<(), i32> {
    core.command(&["set", "pause", if paused { "yes" } else { "no" }])
}

/// Set libmpv's mute flag.
fn set_mute(core: &Mpv, muted: bool) {
    let _ = core.command(&["set", "mute", if muted { "yes" } else { "no" }]);
}

/// Clamp a computed level to what mpv accepts and hand it over.
fn set_volume(core: &Mpv, level: f64) {
    // Whole numbers would be steps of half a dB in the middle of a ramp.
    let level = format!("{:.2}", level.clamp(0.0, 100.0));
    let _ = core.command(&["set", "volume", &level]);
}

/// A crossfade in progress (issue #27, stage 3).
///
/// The pump owns this: it advances [`Fade::progress`] on every tick, hands the
/// session over at the midpoint, and tears the outgoing core down at the end.
#[derive(Clone)]
struct Fade {
    started: Instant,
    /// Total overlap in seconds — already clamped to what is left of the track.
    window: f64,
    /// Core the incoming track is playing in.
    incoming: usize,
    /// Core still audible at the start of the ramp.
    outgoing: usize,
    /// Track index inside `tracks` that the incoming core holds.
    incoming_track: usize,
    /// The session already moved to `incoming` (the midpoint).
    swapped: bool,
    /// When the ramp was frozen by a pause. `started` is pushed forward on
    /// resume, so a paused player does not run the fade out under the user.
    paused_at: Option<Instant>,
}

impl Fade {
    /// How far along the ramp we are, 0.0 → 1.0.
    fn progress(&self, now: Instant) -> f64 {
        if self.window <= 0.0 {
            return 1.0;
        }
        (now.duration_since(self.started).as_secs_f64() / self.window).clamp(0.0, 1.0)
    }
}

/// Equal-power gain for one side of the ramp.
///
/// A linear fade dips in the middle (two 0.5 signals sum to 0.7); `sin`/`cos`
/// keeps the perceived loudness flat, which is the whole reason a crossfade
/// sounds like one continuous performance instead of a dip.
fn equal_power(t: f64) -> (f64, f64) {
    let angle = t * std::f64::consts::FRAC_PI_2;
    (angle.cos(), angle.sin())
}

/// Songs that may fail one after another before playback stops. When a whole
/// drive is gone, trying thousands of them would only take long.
const MAX_FAILURES: usize = 20;

/// What could not be played since the user last chose something.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayFailure {
    /// The last song that failed.
    pub title: String,
    /// How many failed in a row.
    pub count: usize,
    /// The audio output is the problem, not the song.
    pub output: bool,
    /// Where the song was, so that it can go on from there.
    pub position: f64,
}

/// Full playback state pushed to the frontend on `player-state`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub current: Option<Track>,
    pub index: Option<usize>,
    pub list_len: usize,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    /// True once the list ended naturally (repeat off) and not restarted.
    pub stopped: bool,
    pub volume: i64,
    pub mute: bool,
    pub repeat: RepeatMode,
    /// Shuffle on: the queue walks a permutation of the list.
    pub shuffle: bool,
    /// Bumped whenever the queue order changes (reshuffle, manual reorder,
    /// shuffle toggle, or a fresh list). `index`/`list_len`/`shuffle` can all
    /// stay the same across a reshuffle, so the Queue view keys on this to
    /// refetch; ordinary ticks leave it untouched (no per-tick churn).
    pub queue_version: u64,
    /// Playback-rate multiplier (mpv `speed` property); clamped to 0.25–4.0.
    pub speed: f64,
    /// Seconds left on the sleep timer; `None` when no timer is armed.
    pub sleep_remaining: Option<f64>,
    /// The user's equalizer, tone, balance and dynamics.
    pub shape: Shape,
    /// What the automatic headroom takes from this song, in dB.
    pub headroom_db: f64,
    /// libmpv could not build the filters, so the song plays without them.
    pub shape_failed: bool,
    /// ReplayGain mode applied by libmpv.
    pub replaygain: ReplayGainMode,
    /// Active mpv `audio-device` (empty = the OS default), so Settings can show
    /// which output is in use even after the device is unplugged (issue #23).
    pub audio_device: String,
    /// True while the next track sits loaded and paused in the second core,
    /// waiting for its fade (issue #27). Prefetching never changes what is
    /// audible — only stage 3 turns this into sound.
    pub prefetched: bool,
    /// Set until a song plays to its end or the user chooses another one.
    pub failure: Option<PlayFailure>,
    pub sound_mode: SoundMode,
    /// What ReplayGain asks for in the loaded song, in dB; 0 without a tag.
    /// Original leaves it out, so it says how much louder that gets.
    pub replaygain_db: f64,
    /// Whether the file reaches the device unchanged. Only in Original.
    pub signal: Option<Signal>,
}

/// ReplayGain mode (libmpv `replaygain` option).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplayGainMode {
    #[default]
    Track,
    Album,
    Off,
}

impl ReplayGainMode {
    pub(crate) fn as_mpv(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            // mpv's choice values are `no|track|album` (no `off` alias).
            Self::Off => "no",
        }
    }
}

/// Receives a fresh [`PlayerState`] after every change and each pump tick.
pub type StateSink = Box<dyn Fn(&PlayerState) + Send>;

/// Work items for the pump (the only thread that may call the mpv API).
enum Cmd {
    Load(usize),
    /// Load a song the user chose, playing or paused.
    Start {
        index: usize,
        from: f64,
        paused: bool,
    },
    TogglePlay,
    Next,
    Prev,
    Seek(f64),
    SeekRelative(f64),
    SetVolume(i64),
    ToggleMute,
    SetMute(bool),
    SetSpeed(f64),
    SetShape {
        shape: Box<Shape>,
        /// Only while this is the output device.
        device: Option<String>,
    },
    SetReplayGain(ReplayGainMode),
    SetShuffle(bool),
    Reshuffle,
    Stop,
    SleepElapsed,
    Refresh,
    /// Ask the pump to read `audio-device-list` and answer on the channel.
    ListDevices(mpsc::Sender<Vec<AudioDevice>>),
    /// Apply a device and sound mode on the pump thread, and say how it went.
    /// Answered once everything before it is done.
    Sync(mpsc::Sender<()>),
    SetOutput {
        device: String,
        mode: SoundMode,
        /// For this device, when it is not the one in use.
        shape: Option<Box<Shape>>,
        /// Set by whoever comes first: the pump to run this, or the caller
        /// that gave up on it.
        claimed: Arc<AtomicBool>,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Turn WASAPI exclusive output on/off mid-session (issue #31). Applied on
    /// the pump thread, which is the only place libmpv may be touched.
    SetAudioExclusive(bool),
    /// Drop a prefetched track (queue changed underneath it).
    ClearPrefetch,
    /// Update the crossfade preferences. No libmpv work; the pump reads them.
    SetCrossfade(Crossfade),
}

pub struct Player {
    /// The session's libmpv cores (issue #27 stage 1: one audible core now, a
    /// prefetch slot to come). Created, initialised and driven only on the pump
    /// thread. Stored behind a mutex solely for Arc lifetime sharing with
    /// `shutdown`-adjacent cleanup — no other thread ever issues an mpv call,
    /// so no cross-thread wakeup is needed.
    engine: Mutex<Engine>,
    /// Crossfade preferences; written from any thread, read by the pump.
    crossfade: Mutex<Crossfade>,
    /// The crossfade currently ramping, if any. Pump thread only.
    fade: Mutex<Option<Fade>>,
    /// Whether the "crossfade needs exclusive output" refusal was already logged.
    /// `maybe_prefetch` runs on every pump tick, so an unguarded warning would
    /// fill the log.
    crossfade_refusal_logged: AtomicBool,
    /// What the user asked for, 0–100. Tracked separately from libmpv's
    /// `volume` because during a fade the cores are driven below it, and the
    /// reported volume has to stay the user's choice (issue #27, stage 3).
    user_volume: AtomicI64,
    /// Last state produced by the pump; read by any thread without mpv calls.
    state: Mutex<PlayerState>,
    tracks: Mutex<Vec<Track>>,
    queue: Mutex<Queue>,
    sink: Mutex<Option<StateSink>>,
    commands: Mutex<VecDeque<Cmd>>,
    /// When set, the pump pauses playback once `Instant::now()` passes it.
    sleep_deadline: Mutex<Option<Instant>>,
    /// The user's sound settings, which Original leaves alone too.
    shape: Mutex<Shape>,
    effects: Mutex<Effects>,
    /// The user's ReplayGain mode. Like speed, equalizer and exclusive mode it
    /// is a choice, which Original leaves alone but does not apply.
    replaygain: Mutex<ReplayGainMode>,
    /// The user's speed.
    speed: Mutex<f64>,
    /// The user wants exclusive output in Adjusted.
    exclusive: AtomicBool,
    mode: Mutex<SoundMode>,
    /// What libmpv was last told, so that only changes are sent: setting the
    /// same `af` again is audible.
    applied: Mutex<OutputPlan>,
    /// The song was asked for and is not open yet: libmpv still reports the
    /// formats of the one before.
    opening: AtomicBool,
    /// Last position seen, and how long the song was heard up to there. Only
    /// kept while the output is not settled.
    heard: Mutex<(f64, f64)>,
    /// Second the loaded song started at; not 0 when it was resumed.
    started_at: Mutex<f64>,
    /// Sample rate and bit depth of the song loaded last.
    last_format: Mutex<Option<(i64, i64)>>,
    /// Monotonic seed source for shuffle permutations (SplitMix64 steps so
    /// consecutive seeds are unrelated).
    shuffle_seed: AtomicU64,
    /// Monotonic counter bumped on every queue-order mutation; surfaced as
    /// [`PlayerState::queue_version`].
    queue_version: AtomicU64,
    /// Mirrored in [`PlayerState::failure`].
    failure: Mutex<Option<PlayFailure>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Id of the pump thread, recorded at spawn. `shutdown` compares it against
    /// the caller: a `Drop` that runs *on* the pump thread (the last `Arc`
    /// released there after a failed `start`) must detach, not join itself.
    pump_thread: Mutex<Option<ThreadId>>,
    stopped: AtomicBool,
    shut_down: AtomicBool,
    cancelled: AtomicBool,
}

/// Read mpv's `audio-device-list` into pickable devices.
///
/// The property is a list-of-options, so it must be read as an mpv node tree —
/// asking for it as a string yields an empty string, which is what made the
/// picker show nothing but "System default" (issue #23 follow-up). The node
/// shape has moved around between mpv versions (array of maps vs. map of maps),
/// so [`device_from_entry`] looks for the two keys it cares about anywhere in an
/// entry rather than at a fixed position.
///
/// Pure and therefore unit-tested; `read_device_list` only does the I/O.
fn device_from_entry(entry: &[(String, String)]) -> Option<AudioDevice> {
    // The last string for a key wins: a map-of-maps entry starts with the outer
    // option name, and the real field comes after it.
    let field = |key: &str| {
        entry
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let description = field("description").unwrap_or_default();
    // mpv's own "let the OS choose" entry is dropped: the picker already renders
    // a "System default" row whose value is the empty device name, and keeping
    // both would show the same destination twice with two different values.
    let name = field("name").filter(|n| !n.is_empty() && n != crate::ffi::AUTO_DEVICE)?;
    Some(AudioDevice { name, description })
}

/// Ask libmpv which output devices exist.
///
/// An empty result is not an error the user should see as a failure: it means
/// "mpv reported nothing", which is what happens when no audio output has been
/// opened yet. It is logged so the log says which of the two happened.
fn read_device_list(api: &Mpv) -> Vec<AudioDevice> {
    let entries = match api.get_option_list("audio-device-list") {
        Ok(entries) => entries,
        Err(rc) => {
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("mpv refused audio-device-list ({rc})"),
            );
            return Vec::new();
        }
    };
    let devices: Vec<AudioDevice> = entries
        .iter()
        .filter_map(|e| device_from_entry(e))
        .collect();
    iwaks_log::line(
        iwaks_log::Level::Debug,
        &format!(
            "audio-device-list: {} entries, {} pickable",
            entries.len(),
            devices.len()
        ),
    );
    devices
}

fn read_replaygain(api: &Mpv, mode: ReplayGainMode) -> f64 {
    let gain =
        |which: &str| api.get_double(&format!("current-tracks/audio/replaygain-{which}-gain"));
    match mode {
        ReplayGainMode::Off => Ok(0.0),
        ReplayGainMode::Track => gain("track"),
        ReplayGainMode::Album => gain("album").or_else(|_| gain("track")),
    }
    .unwrap_or(0.0)
}

/// What [`crate::engine`] sets a new core up with.
fn startup_plan(exclusive: bool) -> OutputPlan {
    OutputPlan {
        speed: 1.0,
        replaygain: ReplayGainMode::Track,
        exclusive,
        gapless: "yes",
    }
}

impl Player {
    /// Spawn the pump thread, which owns the whole libmpv lifecycle, and wait
    /// until mpv is initialized (or initialization failed).
    pub fn start(options: &Options, sink: StateSink) -> Result<Arc<Self>, String> {
        let player = Arc::new(Self {
            engine: Mutex::new(Engine::empty()),
            crossfade: Mutex::new(Crossfade::default()),
            crossfade_refusal_logged: AtomicBool::new(false),
            fade: Mutex::new(None),
            user_volume: AtomicI64::new(80),
            state: Mutex::new(PlayerState {
                current: None,
                index: None,
                list_len: 0,
                position: 0.0,
                duration: 0.0,
                paused: true,
                stopped: false,
                volume: 80,
                mute: false,
                repeat: RepeatMode::Off,
                shuffle: false,
                queue_version: 1,
                speed: 1.0,
                sleep_remaining: None,
                shape: Shape::default(),
                headroom_db: 0.0,
                shape_failed: false,
                replaygain: ReplayGainMode::Track,
                audio_device: options.audio_device.clone(),
                prefetched: false,
                failure: None,
                sound_mode: SoundMode::Adjusted,
                replaygain_db: 0.0,
                signal: None,
            }),
            tracks: Mutex::new(Vec::new()),
            queue: Mutex::new(Queue::new(0)),
            sink: Mutex::new(Some(sink)),
            commands: Mutex::new(VecDeque::new()),
            sleep_deadline: Mutex::new(None),
            shape: Mutex::new(Shape::default()),
            effects: Mutex::new(Effects::default()),
            replaygain: Mutex::new(ReplayGainMode::Track),
            speed: Mutex::new(1.0),
            exclusive: AtomicBool::new(options.audio_exclusive),
            mode: Mutex::new(SoundMode::Adjusted),
            applied: Mutex::new(startup_plan(options.audio_exclusive)),
            opening: AtomicBool::new(false),
            heard: Mutex::new((0.0, 0.0)),
            started_at: Mutex::new(0.0),
            last_format: Mutex::new(None),
            shuffle_seed: AtomicU64::new(0xDEADBEEF),
            queue_version: AtomicU64::new(1),
            failure: Mutex::new(None),
            thread: Mutex::new(None),
            pump_thread: Mutex::new(None),
            stopped: AtomicBool::new(false),
            shut_down: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });

        let options = options.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let pump_player = Arc::clone(&player);
        let handle = std::thread::spawn(move || {
            let mut engine = Engine::empty();
            if let Err(err) = engine.init_primary(&options) {
                let _ = ready_tx.send(Err(err));
                return;
            }
            *pump_player.engine.lock().unwrap() = engine;
            let _ = ready_tx.send(Ok(()));
            Self::pump(&pump_player);
        });
        let pump_id = handle.thread().id();
        *player.thread.lock().unwrap() = Some(handle);
        *player.pump_thread.lock().unwrap() = Some(pump_id);

        match ready_rx.recv_timeout(Duration::from_secs(30)) {
            Ok(Ok(())) => Ok(player),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                player.cancelled.store(true, Ordering::SeqCst);
                Err("player init timed out".into())
            }
        }
    }

    /// Replace the queue and start playing `tracks[index]`.
    pub fn play_tracks(&self, tracks: Vec<Track>, index: usize) {
        self.load_tracks(tracks, index, 0.0, false);
    }

    /// Replace the queue with `tracks[index]` at `from` seconds, playing or
    /// waiting for the user. A seek sent after loading would come too early.
    pub fn load_tracks(&self, tracks: Vec<Track>, index: usize, from: f64, paused: bool) {
        if tracks.is_empty() {
            return;
        }
        let index = index.min(tracks.len() - 1);
        let (repeat, shuffle) = {
            let q = self.queue.lock().unwrap();
            (q.repeat, q.shuffle)
        };
        let len = tracks.len();
        let mut queue = Queue::new(len).with_repeat(repeat);
        if shuffle {
            // Keep shuffle on across list swaps; fresh permutation, but the
            // requested track still starts playing.
            queue = queue.with_shuffle(self.next_shuffle_seed());
        }
        *self.tracks.lock().unwrap() = tracks;
        *self.queue.lock().unwrap() = queue.start(index);
        self.clear_failure();
        self.invalidate_queue();
        self.push(Cmd::Start {
            index,
            from,
            paused,
        });
    }

    pub fn toggle_play(&self) {
        self.push(Cmd::TogglePlay);
    }

    pub fn next(&self) {
        self.push(Cmd::Next);
    }

    pub fn prev(&self) {
        self.push(Cmd::Prev);
    }

    /// Play the queue track at play-order `position`; the queue stays as it is.
    pub fn play_queue_at(&self, position: usize) {
        let track = self.queue.lock().unwrap().track_at(position);
        if let Some(index) = track {
            self.clear_failure();
            self.push(Cmd::Start {
                index,
                from: 0.0,
                paused: false,
            });
        }
    }

    /// Absolute seek, in seconds.
    pub fn seek(&self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0.0 {
            self.push(Cmd::Seek(seconds));
        }
    }

    /// Relative seek, in seconds (negative allowed).
    pub fn seek_relative(&self, delta: f64) {
        if delta.is_finite() {
            self.push(Cmd::SeekRelative(delta));
        }
    }

    pub fn set_volume(&self, volume: i64) {
        self.push(Cmd::SetVolume(volume.clamp(0, 100)));
    }

    pub fn toggle_mute(&self) {
        self.push(Cmd::ToggleMute);
    }

    /// Set the mute state explicitly (used when restoring persisted settings).
    pub fn set_mute(&self, mute: bool) {
        self.push(Cmd::SetMute(mute));
    }

    /// Playback-rate multiplier; values outside 0.25–4.0 are clamped
    /// (mirrors how `set_volume` clamps, and matches mpv's own limits).
    pub fn set_speed(&self, speed: f64) {
        self.push(Cmd::SetSpeed(speed.clamp(0.25, 4.0)));
    }

    /// Arm the sleep timer: playback pauses once `seconds` have elapsed.
    /// `None` (or a non-positive value) cancels an armed timer.
    pub fn set_sleep_timer(&self, seconds: Option<f64>) {
        let deadline = seconds
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| Instant::now() + Duration::from_secs_f64(s));
        *self.sleep_deadline.lock().unwrap() = deadline;
        self.push(Cmd::Refresh);
    }

    /// Equalizer, tone, balance and dynamics; out of range is brought back.
    pub fn set_shape(&self, shape: &Shape) {
        self.push(Cmd::SetShape {
            shape: Box::new(shape.tidied()),
            device: None,
        });
    }

    /// The same, unless another device came into use since it was made.
    pub fn set_shape_for(&self, device: &str, shape: &Shape) {
        self.push(Cmd::SetShape {
            shape: Box::new(shape.tidied()),
            device: Some(device.to_string()),
        });
    }

    /// ReplayGain mode; applied by libmpv from the next loaded file onward.
    pub fn set_replaygain(&self, mode: ReplayGainMode) {
        self.push(Cmd::SetReplayGain(mode));
    }

    pub fn set_repeat(&self, repeat: RepeatMode) {
        let next = self.queue.lock().unwrap().with_repeat(repeat);
        *self.queue.lock().unwrap() = next;
        self.push(Cmd::Refresh);
    }

    /// Toggle shuffle on/off (`on`: randomize the remaining order, keep the
    /// current track; `off`: return to the linear list order).
    pub fn set_shuffle(&self, shuffle: bool) {
        self.push(Cmd::SetShuffle(shuffle));
    }

    /// Shuffle the remaining tracks again (keeps the current track).
    pub fn reshuffle(&self) {
        self.push(Cmd::Reshuffle);
    }

    /// Ordered tracks in the current session queue (play order — the shuffle
    /// permutation when enabled). Read for the Queue view; never touches mpv.
    pub fn queue_tracks(&self) -> Vec<Track> {
        let indices = self.queue.lock().unwrap().ordered_indices();
        let tracks = self.tracks.lock().unwrap();
        indices
            .iter()
            .filter_map(|&i| tracks.get(i).cloned())
            .collect()
    }

    /// Take over edited tags for every copy of a file in the queue. Order,
    /// position and playback stay as they are. False when it is not in there.
    pub fn refresh_track(&self, track: &Track) -> bool {
        let mut found = false;
        for queued in self.tracks.lock().unwrap().iter_mut() {
            if queued.path == track.path {
                *queued = track.clone();
                found = true;
            }
        }
        if found {
            self.bump_queue_version();
            self.push(Cmd::Refresh);
        }
        found
    }

    /// Move the track at queue position `from` to `to`. The currently playing
    /// track follows its new slot, so playback is untouched — only the
    /// upcoming order changes (touch-queue only, no mpv calls).
    pub fn reorder_queue(&self, from: usize, to: usize) {
        let next = self.queue.lock().unwrap().reorder(from, to);
        *self.queue.lock().unwrap() = next;
        self.invalidate_queue();
        self.push(Cmd::Refresh);
    }

    /// Audio devices mpv can output to, read on the pump thread.
    ///
    /// Returns an empty list (never blocks) if the audio stack does not answer
    /// within [`DEVICE_TIMEOUT`] — the caller still has "system default".
    pub fn list_devices(&self) -> Vec<AudioDevice> {
        let (tx, rx) = mpsc::channel();
        self.push(Cmd::ListDevices(tx));
        match rx.recv_timeout(DEVICE_TIMEOUT) {
            Ok(devices) => devices,
            Err(_) => {
                iwaks_log::line(
                    iwaks_log::Level::Warn,
                    "audio device list timed out waiting for the playback thread",
                );
                Vec::new()
            }
        }
    }

    /// Switch the output device and the sound mode together, and wait until it
    /// is done. Playback is paused whenever Original is left or entered: the
    /// level is another one on the other side.
    ///
    /// Between two devices in Adjusted the music goes on. An empty `device` is
    /// "let the OS choose".
    pub fn set_output(&self, device: &str, mode: SoundMode) -> Result<(), OutputError> {
        self.set_output_with(device, mode, None)
    }

    /// The same, with the sound settings that belong to the new device.
    pub fn set_output_with(
        &self,
        device: &str,
        mode: SoundMode,
        shape: Option<&Shape>,
    ) -> Result<(), OutputError> {
        let refused = |why: &str| Err(OutputError::Refused(why.into()));
        let (tx, rx) = mpsc::channel();
        let claimed = Arc::new(AtomicBool::new(false));
        self.push(Cmd::SetOutput {
            device: device.to_string(),
            mode,
            shape: shape.map(|s| Box::new(s.tidied())),
            claimed: Arc::clone(&claimed),
            reply: tx,
        });
        {
            match rx.recv_timeout(OUTPUT_TIMEOUT) {
                Ok(done) => done.map_err(OutputError::Refused),
                // Dropped without running: Iwaks is closing.
                Err(mpsc::RecvTimeoutError::Disconnected) => refused("Iwaks is closing"),
                // Nobody took it yet, and now nobody will.
                Err(_) if !claimed.swap(true, Ordering::SeqCst) => {
                    refused("the playback thread did not answer")
                }
                Err(_) => {
                    // Running: it has as long again.
                    match rx.recv_timeout(OUTPUT_TIMEOUT) {
                        Ok(done) => done.map_err(OutputError::Refused),
                        Err(_) => Err(OutputError::Unknown),
                    }
                }
            }
        }
    }

    /// Turn exclusive (bit-perfect) output on/off mid-session (issue #31).
    ///
    /// Queued like every other change: the pump is the only thread allowed to
    /// touch libmpv, and it re-initialises the audio output as it applies this,
    /// so the device changes hands without a restart.
    pub fn set_audio_exclusive(&self, on: bool) {
        self.push(Cmd::SetAudioExclusive(on));
    }

    /// Crossfade on/off and how long the overlap should be (issue #27).
    ///
    /// Off by default (design §4.2). Enabling it makes the pump prefetch the
    /// next track into the second core during the last seconds of the current
    /// one; stage 3 is what makes that prefetch audible.
    pub fn set_crossfade(&self, crossfade: Crossfade) {
        self.push(Cmd::SetCrossfade(crossfade));
    }

    /// The crossfade preferences currently in force.
    pub fn crossfade(&self) -> Crossfade {
        *self.crossfade.lock().unwrap()
    }

    /// Is a track waiting in the second core? Mirrors
    /// [`PlayerState::prefetched`] for callers that want to know before the next
    /// state tick arrives.
    pub fn has_prefetched(&self) -> bool {
        self.engine.lock().unwrap().has_idle()
    }

    /// Record that the queue order changed; the next emitted state carries a
    /// new [`PlayerState::queue_version`] so the Queue view refetches.
    fn bump_queue_version(&self) {
        self.queue_version.fetch_add(1, Ordering::Relaxed);
    }

    /// The queue's contents or order changed: publish a new version so the
    /// Queue view refetches, and drop any prefetched core so a track can never
    /// be handed over against the old order.
    ///
    /// This used to bump on *both* sides of `ClearPrefetch`; nothing reads the
    /// counter between the two (the pump only samples it when it emits, and
    /// that command does not emit), so one bump is the same "version changed"
    /// the UI reacts to (code-review #30).
    fn invalidate_queue(&self) {
        self.bump_queue_version();
        self.push(Cmd::ClearPrefetch);
    }

    /// Remove the queue track at play-order position `position`. Removing
    /// anything else is pure bookkeeping; removing the playing track hands over
    /// to the track that took its slot, or stops when nothing follows.
    pub fn remove_queue_at(&self, position: usize) {
        self.remove_where(|_, _| Some(position));
    }

    /// Remove a file from the queue, wherever it is in there. True when it was.
    pub fn remove_path(&self, path: &str) -> bool {
        let mut removed = false;
        while self.remove_where(|queue, tracks| {
            queue
                .ordered_indices()
                .iter()
                .position(|&i| tracks.get(i).is_some_and(|t| t.path == path))
        }) {
            removed = true;
        }
        removed
    }

    fn remove_where(&self, find: impl Fn(&Queue, &[Track]) -> Option<usize>) -> bool {
        // One critical section (queue → tracks, the order used everywhere else)
        // so no reader can observe a queue and a track list from different edits.
        let (was_current, new_current) = {
            let mut q = self.queue.lock().unwrap();
            let mut tracks = self.tracks.lock().unwrap();
            let Some((position, track)) =
                find(&q, &tracks).and_then(|at| Some((at, q.track_at(at)?)))
            else {
                return false;
            };
            let was_current = q.current() == Some(track);
            let next = q.without_position(position);
            tracks.remove(track);
            *q = next;
            (was_current, q.current())
        };

        match new_current {
            // Nothing was playing, and nothing starts by itself.
            Some(_) if self.stopped.load(Ordering::SeqCst) => {
                if was_current {
                    // The position in there belongs to the song that is gone.
                    self.clear_failure();
                }
                self.push(Cmd::Refresh);
            }
            Some(track) if was_current => self.advance_to(track),
            None if was_current => self.push(Cmd::Stop),
            _ => self.push(Cmd::Refresh),
        }
        self.invalidate_queue();
        true
    }

    /// Empty the session queue and stop playback. Repeat and shuffle survive,
    /// so clearing the list never silently resets those preferences.
    pub fn clear_queue(&self) {
        {
            let mut q = self.queue.lock().unwrap();
            let mut tracks = self.tracks.lock().unwrap();
            tracks.clear();
            *q = q.cleared();
        }
        self.invalidate_queue();
        self.push(Cmd::Stop);
    }

    /// Next unique shuffle seed: monotonic SplitMix64 steps, so consecutive
    /// calls never reuse a permutation.
    fn next_shuffle_seed(&self) -> u64 {
        self.shuffle_seed
            .fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
    }

    /// Stop playback and mark the queue as ended.
    pub fn stop(&self) {
        self.push(Cmd::Stop);
    }

    /// Latest state produced by the pump (never touches libmpv).
    pub fn snapshot(&self) -> PlayerState {
        self.state.lock().unwrap().clone()
    }

    /// Wait until every command so far is done and in [`Self::snapshot`].
    pub fn sync(&self) {
        let (tx, rx) = mpsc::channel();
        self.push(Cmd::Sync(tx));
        let _ = rx.recv_timeout(OUTPUT_TIMEOUT);
    }

    /// Stop the pump and release libmpv. Idempotent and deterministic.
    pub fn shutdown(&self) {
        if self.shut_down.swap(true, Ordering::SeqCst) {
            return;
        }
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(handle) = self.thread.lock().unwrap().take() {
            // If we are *on* the pump thread, the last `Arc` was dropped there
            // (a failed/timed-out `start` racing the caller's drop). Joining
            // would block on ourselves forever; the thread is already exiting,
            // so just detach by dropping the handle.
            let on_pump_thread =
                *self.pump_thread.lock().unwrap() == Some(std::thread::current().id());
            if on_pump_thread {
                drop(handle);
            } else {
                // The pump's wait_event times out ≤100 ms, so join returns fast.
                let _ = handle.join();
                // Silent from here on, also if someone still holds the player:
                // the caller is about to put the Windows volume back.
                self.engine.lock().unwrap().release_all();
            }
        }
        // Whoever waits for an answer gets none.
        self.commands.lock().unwrap().clear();
        self.stopped.store(true, Ordering::SeqCst);
        // The pump is gone, so releasing the cores that are not playing here is
        // safe: `Mpv::drop` calls `mpv_terminate`, and with no pump left there is
        // no other libmpv work it could race. While the pump is alive this must
        // stay on its thread — hence `Cmd::ClearPrefetch` rather than a direct
        // `take_idle` from a command thread.
        //
        // Both roles are drained because a shutdown can land mid-ramp, where the
        // prefetching core is fading in and a third one is fading out.
        let mut engine = self.engine.lock().unwrap();
        drop(engine.take_idle());
        drop(engine.take_outgoing());
    }

    /// Queue a command for the pump. Never touches the mpv handle: a
    /// cross-thread call (even `mpv_wakeup`) racing a synchronous mpv
    /// command can deadlock that command, so the pump learns about new
    /// work at the top of its next loop (≤ the 100 ms wait_event timeout).
    fn push(&self, cmd: Cmd) {
        let mut queue = self.commands.lock().unwrap();
        if self.cancelled.load(Ordering::SeqCst) {
            return; // shutting down — ignore new work
        }
        queue.push_back(cmd);
    }

    /// Enable/disable shuffle without touching playback (pump thread only).
    /// Next/prev/auto-advance all read the new permutation via the queue.
    fn apply_shuffle(&self, on: bool) {
        let seed = self.next_shuffle_seed();
        let next = {
            let q = self.queue.lock().unwrap();
            if on {
                q.with_shuffle(seed)
            } else {
                q.with_shuffle_off()
            }
        };
        *self.queue.lock().unwrap() = next;
        self.bump_queue_version();
        self.emit();
    }

    /// Re-shuffle the remaining tracks, keeping the current one pinned
    /// (pump thread only).
    fn apply_reshuffle(&self) {
        let seed = self.next_shuffle_seed();
        let next = self.queue.lock().unwrap().reshuffle(seed);
        *self.queue.lock().unwrap() = next;
        self.bump_queue_version();
        self.emit();
    }

    // ---- pump side (only the pump thread runs these) ----

    /// Clone the playing core's handle, releasing the lock. Synchronous mpv
    /// calls must run without holding the engine mutex: a pump thread blocked
    /// inside a call must not stall `push`/`snapshot`/`shutdown` on other
    /// threads.
    fn api(&self) -> Arc<Mpv> {
        self.engine.lock().unwrap().active()
    }

    fn run_cmd(&self, cmd: Cmd) {
        match cmd {
            Cmd::Load(index) => self.play_index(index, 0.0),
            Cmd::Start {
                index,
                from,
                paused,
            } => {
                // Playing only once the old song is gone, or it is heard again.
                if paused {
                    let _ = set_pause(&self.api(), true);
                }
                self.play_index(index, from);
                if !paused {
                    let _ = set_pause(&self.api(), false);
                    self.emit();
                }
            }
            Cmd::TogglePlay => {
                if self.stopped.load(Ordering::SeqCst) {
                    // Restart the last selected track from the beginning.
                    // Bind the guard first: `if let` on `lock()...` keeps the
                    // guard alive across the body, so calling play_index
                    // (which locks the queue again) would self-deadlock.
                    let current = self.queue.lock().unwrap().current();
                    if let Some(i) = current {
                        // A device that went away is no reason to start over.
                        let from = self
                            .failure
                            .lock()
                            .unwrap()
                            .as_ref()
                            .filter(|f| f.output)
                            .map_or(0.0, |f| f.position);
                        self.clear_failure();
                        self.stopped.store(false, Ordering::SeqCst);
                        let _ = set_pause(&self.api(), false);
                        self.play_index(i, from);
                    }
                    return;
                }
                let paused = self.api().get_flag("pause").unwrap_or(false);
                // Not just the active core: pausing during a crossfade has to
                // silence the fading one too, or the user keeps hearing a track
                // they believe is paused (issue #27).
                self.set_pause_everywhere(!paused);
                self.emit();
            }
            Cmd::Next => {
                // Bind the lock result: the guard from a `match lock()...`
                // scrutinee stays alive for the whole match, which would
                // self-deadlock when play_index re-locks the queue below.
                self.clear_failure();
                let next = self.queue.lock().unwrap().user_next();
                match next {
                    Some(i) => self.play_index(i, 0.0),
                    None => self.emit(),
                }
            }
            Cmd::Prev => {
                self.clear_failure();
                let prev = self.queue.lock().unwrap().user_prev();
                match prev {
                    Some(i) => self.play_index(i, 0.0),
                    None => self.emit(),
                }
            }
            Cmd::Seek(seconds) => {
                self.renew_chain();
                let api = self.api();
                let _ = api.command(&["seek", &seconds.to_string(), "absolute"]);
                self.emit();
            }
            Cmd::SeekRelative(delta) => {
                self.renew_chain();
                let api = self.api();
                let _ = api.command(&["seek", &delta.to_string(), "relative"]);
                self.emit();
            }
            Cmd::SetVolume(volume) => {
                // Remember the user's choice, then apply it to whatever can be
                // heard. During a fade the cores are driven below it.
                self.user_volume
                    .store(volume.clamp(0, 100), Ordering::Relaxed);
                self.apply_volume_to_audible();
                self.emit();
            }
            Cmd::ToggleMute => {
                let muted = self.api().get_flag("mute").unwrap_or(false);
                self.set_mute_everywhere(!muted);
                self.emit();
            }
            Cmd::SetMute(mute) => {
                self.set_mute_everywhere(mute);
                self.emit();
            }
            // Stored first, so the state matches even if libmpv refuses.
            Cmd::SetSpeed(speed) => {
                *self.speed.lock().unwrap() = speed;
                self.apply_output();
                self.emit();
            }
            Cmd::SetShape { shape, device } => {
                // libmpv calls the system default `auto`.
                let name = |device: &str| {
                    Some(device.to_string()).filter(|d| d != "auto" && !d.is_empty())
                };
                let now = self.engine.lock().unwrap().audio_device().to_string();
                if device.is_some_and(|d| name(&d) != name(&now)) {
                    return self.emit();
                }
                *self.shape.lock().unwrap() = *shape;
                self.update_effects(false);
                self.emit();
            }
            Cmd::SetReplayGain(mode) => {
                *self.replaygain.lock().unwrap() = mode;
                self.apply_output();
                self.emit();
            }
            Cmd::SetShuffle(on) => self.apply_shuffle(on),
            Cmd::Reshuffle => self.apply_reshuffle(),
            Cmd::Stop => {
                // A ramp in flight has to be landed first: stopping only the
                // active core would leave the other one audible.
                self.abandon_fade();
                self.stopped.store(true, Ordering::SeqCst);
                let _ = self.api().command(&["stop"]);
                self.emit();
            }
            Cmd::SleepElapsed => {
                // Pause only — the queue stays loaded so the user resumes
                // with one press. Mirrors the pause branch of TogglePlay.
                let api = self.api();
                let _ = api.command(&["set", "pause", "yes"]);
                self.emit();
            }
            Cmd::Refresh => self.emit(),
            Cmd::SetCrossfade(next) => {
                *self.crossfade.lock().unwrap() = next;
                // Turning crossfade off must not leave a prefetched core lying
                // around: nothing would ever consume it.
                if next.window().is_none() {
                    self.abandon_fade();
                    self.clear_prefetch();
                }
            }
            Cmd::ClearPrefetch => {
                self.abandon_fade();
                self.clear_prefetch();
            }
            // Both device commands run here because they read/set mpv
            // properties, and only the pump may touch libmpv.
            Cmd::ListDevices(reply) => {
                let devices = read_device_list(&self.api());
                let _ = reply.send(devices);
            }
            Cmd::Sync(reply) => {
                self.emit();
                let _ = reply.send(());
            }
            Cmd::SetOutput {
                device,
                mode,
                shape,
                claimed,
                reply,
            } => {
                if claimed.swap(true, Ordering::SeqCst) {
                    return; // the caller gave up and went on without it
                }
                let done = self.apply_device_and_mode(&device, mode, shape);
                if let Err(e) = &done {
                    iwaks_log::line(iwaks_log::Level::Warn, &format!("output not changed: {e}"));
                }
                self.emit();
                let _ = reply.send(done);
            }
            Cmd::SetAudioExclusive(on) => {
                // libmpv opens the output again when this changes, which hands
                // the device back or takes it (issue #31).
                self.exclusive.store(on, Ordering::SeqCst);
                self.apply_output();
                self.emit();
            }
        }
    }

    /// What libmpv should be told right now.
    fn plan(&self) -> OutputPlan {
        let choices = Choices {
            speed: *self.speed.lock().unwrap(),
            replaygain: *self.replaygain.lock().unwrap(),
            exclusive: self.exclusive.load(Ordering::SeqCst),
        };
        output_plan(&choices, *self.mode.lock().unwrap())
    }

    /// Tell every core what changed since the last time (pump thread only).
    /// A core that is waiting to fade in has to follow too, or its song would
    /// start with the old sound.
    fn apply_output(&self) {
        let plan = self.plan();
        let mut applied = self.applied.lock().unwrap().clone();
        let cores: Vec<Arc<Mpv>> = {
            let engine = self.engine.lock().unwrap();
            engine
                .live_slots()
                .into_iter()
                .filter_map(|slot| engine.core(slot))
                .collect()
        };
        let set = |key: &str, value: &str| {
            let mut all = true;
            for core in &cores {
                if let Err(e) = core.command(&["set", key, value]) {
                    all = false;
                    iwaks_log::line(
                        iwaks_log::Level::Warn,
                        &format!("mpv refused {key}={value} ({e})"),
                    );
                }
            }
            all
        };
        if plan.speed != applied.speed && set("speed", &plan.speed.to_string()) {
            applied.speed = plan.speed;
        }
        if plan.replaygain != applied.replaygain && set("replaygain", plan.replaygain.as_mpv()) {
            applied.replaygain = plan.replaygain;
        }
        if plan.gapless != applied.gapless && set("gapless-audio", plan.gapless) {
            applied.gapless = plan.gapless;
        }
        let exclusive = if plan.exclusive { "yes" } else { "no" };
        if plan.exclusive != applied.exclusive && set("audio-exclusive", exclusive) {
            applied.exclusive = plan.exclusive;
            self.engine.lock().unwrap().set_exclusive(plan.exclusive);
        }
        *self.applied.lock().unwrap() = applied;
    }

    /// Change device and mode (pump thread only). Whatever can make the sound
    /// louder happens while it is paused, and full volume comes last.
    fn apply_device_and_mode(
        &self,
        device: &str,
        mode: SoundMode,
        shape: Option<Box<Shape>>,
    ) -> Result<(), String> {
        let before = *self.mode.lock().unwrap();
        if before == SoundMode::Original || mode == SoundMode::Original {
            // One core is left: Original has the device to itself.
            self.abandon_fade();
            self.clear_prefetch();
            set_pause(&self.api(), true).map_err(|e| format!("could not pause ({e})"))?;
        }
        if mode == SoundMode::Adjusted {
            // Down to the user's volume before anything else changes.
            *self.mode.lock().unwrap() = mode;
            self.apply_volume_to_audible();
        }
        // Between two devices in Adjusted the music goes on, so the new one has
        // to start silent and with its own sound.
        let old = self.shape.lock().unwrap().clone();
        let brings =
            shape.is_some() && before == SoundMode::Adjusted && mode == SoundMode::Adjusted;
        if brings {
            self.abandon_fade();
            self.clear_prefetch();
            self.hush();
        }
        if let Some(shape) = shape {
            *self.shape.lock().unwrap() = *shape;
        }
        if brings {
            self.update_effects(true);
        }
        // libmpv reads an empty `audio-device` as "let the OS choose".
        let value = if device.is_empty() { "auto" } else { device };
        if let Err(e) = self.api().command(&["set", "audio-device", value]) {
            // The mode may be Adjusted by now; its effects belong to it.
            *self.shape.lock().unwrap() = old;
            self.apply_output();
            self.update_effects(true);
            return Err(format!("mpv refused the device '{value}' ({e})"));
        }
        {
            // A song waiting to fade in, and every later one, belongs there too.
            let mut engine = self.engine.lock().unwrap();
            if let Some(idle) = engine.idle() {
                let _ = idle.command(&["set", "audio-device", value]);
            }
            engine.set_audio_device(device);
        }
        if brings {
            // From when it opened, however long that took.
            self.hush();
        }
        *self.mode.lock().unwrap() = mode;
        self.apply_output();
        let effects_right = self.update_effects(true);
        if !effects_right || *self.applied.lock().unwrap() != self.plan() {
            // Half of Original is neither one: go back to Adjusted, paused.
            *self.mode.lock().unwrap() = SoundMode::Adjusted;
            self.apply_output();
            self.update_effects(true);
            self.apply_volume_to_audible();
            return Err("mpv refused a setting".into());
        }
        self.apply_volume_to_audible();
        Ok(())
    }

    fn play_index(&self, index: usize, from: f64) {
        // Loading a different track supersedes any ramp: the other core is
        // stopped here, so a fade can never leave two cores audible.
        self.abandon_fade();
        self.clear_prefetch();
        let track = {
            let mut q = self.queue.lock().unwrap();
            *q = q.start(index);
            let tracks = self.tracks.lock().unwrap();
            tracks.get(index).map(|t| {
                (
                    t.path.clone(),
                    t.sample_rate.zip(t.bit_depth),
                    song_format(t),
                )
            })
        };
        self.stopped.store(false, Ordering::SeqCst);
        *self.started_at.lock().unwrap() = from;
        if let Some((path, format, song)) = track {
            let slot = self.engine.lock().unwrap().active_slot();
            self.prepare_effects(slot, song, false);
            self.opening.store(true, Ordering::SeqCst);
            *self.heard.lock().unwrap() = (from, 0.0);
            self.open_output_for(format);
            let api = self.api();
            let start = format!("start={from}");
            let args = ["loadfile", path.as_str(), "replace", "-1", &start];
            let args = if from > 0.0 { &args[..] } else { &args[..2] };
            if let Err(e) = api.command(args) {
                self.on_failure(e);
            }
        }
        self.emit();
    }

    /// `weak` keeps the output when only the bit depth changes, which would cut
    /// a 24-bit song after a 16-bit one. `no` opens it again; the pump goes
    /// back to `weak` once the song is playing ([`Self::settle_gapless`]).
    fn open_output_for(&self, format: Option<(i64, i64)>) {
        let last = std::mem::replace(&mut *self.last_format.lock().unwrap(), format);
        if *self.mode.lock().unwrap() == SoundMode::Original && (format.is_none() || format != last)
        {
            self.set_gapless("no");
        }
    }

    fn settle_gapless(&self) {
        if self.output_settled() || self.opening.load(Ordering::SeqCst) {
            return;
        }
        // Only a song that is heard has surely opened its own output; until
        // then the one of the song before may still be there.
        let Ok(now) = self.api().get_double("playback-time") else {
            return;
        };
        let long_enough = {
            let mut heard = self.heard.lock().unwrap();
            let step = now - heard.0;
            // Anything else is a seek.
            let played = if (0.0..1.0).contains(&step) {
                heard.1 + step
            } else {
                0.0
            };
            *heard = (now, played);
            played > 0.2
        };
        if long_enough {
            self.set_gapless(self.plan().gapless);
        }
    }

    fn output_settled(&self) -> bool {
        self.applied.lock().unwrap().gapless != "no"
    }

    fn set_gapless(&self, value: &'static str) {
        if self.api().command(&["set", "gapless-audio", value]).is_ok() {
            self.applied.lock().unwrap().gapless = value;
        }
    }

    /// See [`verdict`]. Runs ten times a second, but only in Original.
    fn read_signal(&self, api: &Mpv, current: Option<&Track>, mute: bool) -> Option<Signal> {
        if *self.mode.lock().unwrap() != SoundMode::Original
            || mute
            || self.opening.load(Ordering::SeqCst)
            || !self.output_settled()
            || self.stopped.load(Ordering::SeqCst)
        {
            return None;
        }
        let params = |side: &str| AudioParams {
            format: api
                .get_string(&format!("{side}/format"))
                .unwrap_or_default(),
            rate: api.get_i64(&format!("{side}/samplerate")).unwrap_or(0),
            channels: api.get_i64(&format!("{side}/channel-count")).unwrap_or(0),
        };
        let codec = api.get_string("audio-codec-name").ok()?;
        Some(verdict(
            &codec,
            current?.bit_depth,
            &params("audio-params"),
            &params("audio-out-params"),
        ))
    }

    fn pump(player: &Arc<Player>) {
        let mut last_tick = std::time::Instant::now();
        loop {
            if player.cancelled.load(Ordering::SeqCst) {
                break;
            }
            // Sleep timer: once the deadline passes, clear it and queue the
            // pause. `Cmd::SleepElapsed` runs in the drain below, so the
            // pause lands within the same loop iteration (≤100 ms late).
            let sleep_fired = {
                let mut deadline = player.sleep_deadline.lock().unwrap();
                match *deadline {
                    Some(until) if Instant::now() >= until => {
                        *deadline = None;
                        true
                    }
                    _ => false,
                }
            };
            if sleep_fired {
                player.commands.lock().unwrap().push_back(Cmd::SleepElapsed);
            }
            // Drain commands (lock released before running, so `push` never
            // waits on a command that is executing). A queued command waits
            // at most one `WAIT_SLICE` (100 ms) below.
            loop {
                let cmd = player.commands.lock().unwrap().pop_front();
                match cmd {
                    Some(cmd) => {
                        player.run_cmd(cmd);
                        if player.cancelled.load(Ordering::SeqCst) {
                            return;
                        }
                    }
                    None => break,
                }
            }
            // Grant libmpv's playback core a short slice of runtime.
            // Blocking long in one call (e.g. 250 ms) made libmpv 0.41 hang
            // when the next `loadfile` followed an END_FILE; short slices
            // also keep command latency low. No other thread ever calls
            // into mpv (`mpv_wakeup` included) — a cross-thread wakeup
            // racing a synchronous command deadlocks it.
            //
            // Advance any crossfade before waiting, so the ramp keeps stepping
            // at the rate the fade needs (issue #27).
            let fading = player.advance_fade() | player.advance_effects();

            // Poll every core without blocking first: during a crossfade the
            // prefetching and the fading-out cores produce events too, and the
            // outgoing core's EOF is what ends a ramp early.
            //
            // The slot list is collected first: a temporary guard inside a
            // `for` head would live for the whole loop and the lock inside the
            // body would deadlock against it.
            let mut busy = false;
            let slots = player.engine.lock().unwrap().live_slots();
            for slot in slots {
                let Some(core) = player.engine.lock().unwrap().core(slot) else {
                    continue;
                };
                while let Some(event) = core.wait_event(0.0) {
                    busy = true;
                    player.handle_event(slot, event);
                }
            }

            if !busy {
                // Nothing pending anywhere: block on the audible core. A fade
                // needs finer steps than a state tick, so it shortens the slice.
                let slice = if fading { FADE_SLICE } else { WAIT_SLICE };
                let (slot, core) = {
                    let engine = player.engine.lock().unwrap();
                    (engine.active_slot(), engine.active())
                };
                if let Some(event) = core.wait_event(slice) {
                    player.handle_event(slot, event);
                }
            }

            if last_tick.elapsed() >= TICK_EVERY {
                // Emit, then consider prefetching (issue #27): doing it in the
                // same tick means the state the user sees and the prefetch
                // decision come from the same snapshot.
                player.settle_gapless();
                player.check_effects();
                player.emit();
                player.maybe_prefetch();
                last_tick = std::time::Instant::now();
            }
            if player.cancelled.load(Ordering::SeqCst) {
                break;
            }
        }
    }

    /// Handle one event, knowing which core it came from (pump thread only).
    ///
    /// The core matters: an EOF from the fading-out core ends the ramp early,
    /// and a FileLoaded from a prefetching core is not a track change.
    fn handle_event(&self, slot: usize, event: MpvEvent) {
        match event {
            MpvEvent::LogMessage(text) => {
                // Only produced when IWAKS_MPV_LOG is set at startup.
                iwaks_log::line(iwaks_log::Level::Debug, &format!("mpv: {text}"));
            }
            MpvEvent::EndFile(reason) => {
                // The fading-out core is the one the ramp is draining, and it
                // is asked for first: before the handover it *is* the active
                // slot, but its EOF must land the fade rather than advance the
                // queue, which the handover has already done.
                let fading = self.fade.lock().unwrap().clone();
                if let Some(fade) = fading {
                    if slot == fade.outgoing {
                        // The fading track reached its end before the ramp did
                        // (the window is clamped to what was left of it).
                        self.finish_fade();
                        return;
                    }
                    // The fade-in track ended (or failed to demux) before the
                    // ramp handed over: adopting a finished core would play
                    // silence with no auto-advance (code-review #30). Drop the
                    // ramp — the outgoing track is still playing, and its own
                    // EOF advances the queue normally.
                    if slot == fade.incoming && !fade.swapped {
                        self.abandon_fade();
                        self.emit();
                        return;
                    }
                }
                if slot == self.engine.lock().unwrap().active_slot() {
                    self.on_end_file(reason);
                }
            }
            MpvEvent::FileLoaded => {
                if slot == self.engine.lock().unwrap().active_slot() {
                    self.opening.store(false, Ordering::SeqCst);
                    self.emit();
                }
            }
            // EVENT_NONE never reaches here: the pump treats it as "nothing".
            MpvEvent::Other(_) | MpvEvent::Shutdown => {}
        }
    }
    fn on_end_file(&self, reason: EndFileReason) {
        // `Stop` (manual stop/next) is deliberately ignored: no auto-advance.
        //
        // This handler never touches libmpv: right after an END_FILE the
        // core is unwinding (to the next file or into idle) on this same
        // thread, and a synchronous property read at that moment can
        // self-deadlock it. The advance path queues a `Cmd::Load` for the
        // pump's command drain; the stop path only updates the stored state.
        match reason {
            EndFileReason::Eof => {
                self.clear_failure();
                let next = self.queue.lock().unwrap().after_end();
                self.advance_or_stop(next);
            }
            EndFileReason::Error(code) => self.on_failure(code),
            // Manual `Stop` was already emitted from `run_cmd(Cmd::Stop)`.
            _ => {}
        }
    }

    /// The current song could not be played: go on with the next one, unless
    /// that would only repeat the failure. Does not touch libmpv.
    fn on_failure(&self, code: i32) {
        let (song, next, limit) = {
            // Same order as `play_index` (queue → tracks) to avoid ABBA.
            let queue = self.queue.lock().unwrap();
            let tracks = self.tracks.lock().unwrap();
            let song = queue.current().and_then(|i| tracks.get(i).cloned());
            let limit = match queue.repeat {
                RepeatMode::One => 1,
                _ => tracks.len().min(MAX_FAILURES),
            };
            (song, queue.after_end(), limit)
        };
        let (path, title) = song.map(|t| (t.path, t.title)).unwrap_or_default();
        iwaks_log::line(
            iwaks_log::Level::Warn,
            &format!("could not play {path} (mpv error {code})"),
        );
        let output = code == ERROR_AUDIO_OUTPUT;
        // The last tick, or where it was resumed if it never got to play.
        let reached = self.state.lock().unwrap().position;
        let position = if reached > 0.0 {
            reached
        } else {
            *self.started_at.lock().unwrap()
        };
        let count = {
            let mut failure = self.failure.lock().unwrap();
            let count = failure.as_ref().map_or(0, |f| f.count) + 1;
            *failure = Some(PlayFailure {
                title,
                count,
                output,
                position,
            });
            count
        };
        self.advance_or_stop(next.filter(|_| !output && count < limit));
    }

    fn clear_failure(&self) {
        *self.failure.lock().unwrap() = None;
    }

    fn advance_or_stop(&self, next: Option<usize>) {
        if let Some(index) = next {
            return self.advance_to(index);
        }
        self.stopped.store(true, Ordering::SeqCst);
        let failure = self.failure.lock().unwrap().clone();
        let mut s = self.state.lock().unwrap();
        s.stopped = true;
        s.paused = true;
        s.signal = None;
        s.failure = failure;
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink(&s);
        }
    }

    /// Queue the next track; the pump loads it once back in its command
    /// drain (the only place safe for synchronous mpv calls).
    ///
    /// A prefetched track is dropped here: the track that was loaded into the
    /// second core is no longer the one that plays next, and a stale prefetch
    /// is exactly what stage 3 must never fade into.
    fn advance_to(&self, index: usize) {
        if self.cancelled.load(Ordering::SeqCst) {
            return;
        }
        self.commands.lock().unwrap().push_back(Cmd::Load(index));
    }

    /// Push the user's volume to the cores that can be heard right now.
    ///
    /// Outside a fade that is just the active core at full volume. During one it
    /// is the active core scaled by the incoming side of the ramp — the outgoing
    /// core keeps its own level, written by [`Player::advance_fade`].
    fn apply_volume_to_audible(&self) {
        if *self.mode.lock().unwrap() == SoundMode::Original {
            return set_volume(&self.api(), 100.0);
        }
        let user = self.user_volume.load(Ordering::Relaxed);
        let level = match self.fade.lock().unwrap().clone() {
            Some(fade) if fade.swapped => {
                user as f64 * equal_power(fade.progress(Instant::now())).1
            }
            _ => user as f64,
        };
        let api = self.api();
        set_volume(&api, level * self.dip_level());
    }

    /// Pause or resume every core that can be heard right now.
    ///
    /// Normally that is just the active core, but during a crossfade two are
    /// audible and both have to follow — pausing one leaves the other playing
    /// something the user believes is stopped. The ramp is frozen while paused
    /// and resumes from the same point (issue #27).
    fn set_pause_everywhere(&self, paused: bool) {
        let fade = self.fade.lock().unwrap().clone();
        let audible = {
            let engine = self.engine.lock().unwrap();
            let mut slots = vec![engine.active_slot()];
            if let Some(fade) = fade.as_ref() {
                for slot in [fade.incoming, fade.outgoing] {
                    if !slots.contains(&slot) && engine.core(slot).is_some() {
                        slots.push(slot);
                    }
                }
            }
            slots
        };
        for slot in audible {
            if let Some(core) = self.engine.lock().unwrap().core(slot) {
                let _ = set_pause(&core, paused);
            }
        }
        let mut slot = self.fade.lock().unwrap();
        if let Some(fade) = slot.as_mut() {
            match (paused, fade.paused_at) {
                (true, None) => fade.paused_at = Some(Instant::now()),
                (false, Some(since)) => {
                    fade.started += since.elapsed();
                    fade.paused_at = None;
                }
                _ => {}
            }
        }
    }

    /// Mute (or unmute) every core. During a fade two of them are audible, and
    /// a prefetching one has to be in the same state or it would blast at the
    /// moment the ramp gives it volume.
    fn set_mute_everywhere(&self, mute: bool) {
        let flag = if mute { "yes" } else { "no" };
        let slots = self.engine.lock().unwrap().live_slots();
        for slot in slots {
            let Some(core) = self.engine.lock().unwrap().core(slot) else {
                continue;
            };
            let _ = core.command(&["set", "mute", flag]);
        }
    }

    /// The next track is loaded and ready; cross it with the current one
    /// (pump thread only). A no-op when crossfade is off, which is what makes
    /// the prefetch in stage 2 silent.
    fn start_fade(&self, incoming: &Arc<Mpv>, incoming_slot: usize, track: usize, window: f64) {
        if self.fade.lock().unwrap().is_some() {
            return; // one ramp at a time; the free slot is spoken for
        }
        // The overlap must never outlive the track being faded in: a track
        // shorter than half the window would hit its EOF before the ramp's
        // midpoint, and adopting an ended core plays silence (code-review #30).
        // mpv fills `duration` for a freshly loaded core asynchronously, so an
        // unknown length still fades — the EOF safety net in `handle_event`
        // catches a race there instead of refusing to fade at all.
        let incoming_duration = incoming.get_double("duration").unwrap_or(f64::NAN);
        if incoming_duration.is_finite() && incoming_duration > 0.0 {
            let window = window.min(incoming_duration / 2.0);
            if window < MIN_CROSSFADE_SECONDS {
                return; // too short to crossfade into: the next start is a plain cut
            }
        }
        self.end_dip(); // the ramp drives the volume from here
        let outgoing_slot = self.engine.lock().unwrap().active_slot();

        // The incoming core starts silent, then ramps up; the outgoing one is
        // dragged down from the user's volume. Note that the engine is *not*
        // told about a fading-out slot yet: until the midpoint that core is
        // still the one playing.
        set_volume(incoming, 0.0);
        if set_pause(incoming, false).is_err() {
            return;
        }

        *self.fade.lock().unwrap() = Some(Fade {
            started: Instant::now(),
            window,
            incoming: incoming_slot,
            outgoing: outgoing_slot,
            incoming_track: track,
            swapped: false,
            paused_at: None,
        });

        // Both sides are audible now, so both need the current mute state.
        let muted = self.api().get_flag("mute").unwrap_or(false);
        set_mute(incoming, muted);
        iwaks_log::line(
            iwaks_log::Level::Debug,
            &format!("crossfade started ({window:.1}s)"),
        );
        self.emit();
    }

    /// One step of the ramp. Returns true while a fade is still running, so the
    /// pump can shorten its wait slice and keep the steps smooth.
    fn advance_fade(&self) -> bool {
        let now = Instant::now();
        let Some(fade) = self.fade.lock().unwrap().clone() else {
            return false;
        };
        let t = fade.progress(now);
        if fade.paused_at.is_some() {
            // Nothing to ramp while the player is paused. Report "not fading" so
            // the pump goes back to its normal wait slice instead of spinning.
            return false;
        }
        let (out_gain, in_gain) = equal_power(t);
        let user = self.user_volume.load(Ordering::Relaxed) as f64;

        let outgoing = self.engine.lock().unwrap().core(fade.outgoing);
        let incoming = self.engine.lock().unwrap().core(fade.incoming);
        if let Some(core) = outgoing.as_ref() {
            set_volume(core, user * out_gain);
        }
        if let Some(core) = incoming.as_ref() {
            set_volume(core, user * in_gain);
        }

        // Midpoint: the incoming track is the louder one, so it takes over the
        // transport. The outgoing core keeps fading out — it is no longer active,
        // but it is still audible, which is why the engine has three slots.
        if !fade.swapped && t >= 0.5 && self.hand_over(&fade) {
            self.emit();
        }

        if t >= 1.0 {
            self.finish_fade();
            return false;
        }
        true
    }

    /// Hand the session to the incoming core (pump thread only).
    ///
    /// Idempotent: a fade that already handed over returns `false` and changes
    /// nothing. Reports whether this call was the one that did it, so the caller
    /// knows whether the published state moved.
    fn hand_over(&self, fade: &Fade) -> bool {
        if fade.swapped {
            return false;
        }
        {
            let mut engine = self.engine.lock().unwrap();
            engine.make_active(fade.incoming);
            // Only now: before the midpoint the fading core was the active one.
            engine.set_outgoing(fade.outgoing);
        }
        self.clear_failure();
        let adopted = self.queue.lock().unwrap().adopt_track(fade.incoming_track);
        *self.queue.lock().unwrap() = adopted;
        let mut slot = self.fade.lock().unwrap();
        let Some(current) = slot.as_mut() else {
            return false;
        };
        current.swapped = true;
        iwaks_log::line(iwaks_log::Level::Debug, "crossfade handed over");
        true
    }

    /// Land a ramp: hand over if it has not happened yet, then stop the core
    /// that was fading out and restore the session's volume.
    ///
    /// The handover runs even when the ramp was cut short by the fading track
    /// reaching its end — the incoming track is already audible at that point, so
    /// leaving it without a session would play audio nothing can control.
    fn finish_fade(&self) {
        let Some(fade) = self.fade.lock().unwrap().take() else {
            return;
        };
        self.hand_over(&fade);
        if let Some(core) = self.engine.lock().unwrap().take_outgoing() {
            let _ = core.command(&["stop"]);
        }
        self.apply_volume_to_audible();
        self.emit();
        // The next-next track is prefetched while this ramp is still draining
        // (issue #27's third core), but `start_fade` refuses to run two ramps
        // at once — code-review #30 — and the held core would sit parked,
        // read as "already waiting", killing the next fade. Re-decide now the
        // ramp is over: drop the held core and let the prefetch logic start
        // the next fade fresh against this track's remaining time.
        self.clear_prefetch();
        self.maybe_prefetch();
    }

    /// Abandon a fade without a handover — anything that changes what is playing
    /// while one is in flight. Without this, an interrupted ramp would leave a
    /// second core audible.
    fn abandon_fade(&self) {
        let Some(fade) = self.fade.lock().unwrap().take() else {
            return;
        };
        // After a handover the fading core is the engine's outgoing one; before
        // it, the incoming core is still prefetched and has to be dropped too.
        if let Some(core) = self.engine.lock().unwrap().take_outgoing() {
            let _ = core.command(&["stop"]);
        }
        if !fade.swapped {
            let taken = self.engine.lock().unwrap().take_idle();
            if let Some(core) = taken {
                let _ = core.command(&["stop"]);
            }
        }
        self.apply_volume_to_audible();
    }

    /// Drop the prefetched track and stop its core. Pump thread only (libmpv).
    fn clear_prefetch(&self) {
        let taken = self.engine.lock().unwrap().take_idle();
        if let Some(core) = taken {
            let _ = core.command(&["stop"]);
        }
    }

    /// Load the next track into the second core, paused, when the current one is
    /// close enough to its end for a fade to start (pump thread only).
    ///
    /// Deliberately makes **no sound**: the file is loaded paused, so this stage
    /// is invisible apart from a second core existing. Everything that makes a
    /// prefetch audible is stage 3.
    fn maybe_prefetch(&self) {
        // Preparing the next song would cut the silence of a new output short.
        if self.dips() {
            return;
        }
        let Some(window) = self.crossfade.lock().unwrap().window() else {
            return; // crossfade off
        };
        if self.engine.lock().unwrap().has_idle() {
            return; // already waiting
        }
        // Exclusive output owns the device for the whole session, so a second
        // core cannot open it. Refusing the prefetch degrades crossfade to
        // ordinary gapless playback, which beats failing exclusive mode — and
        // logged once, because it would otherwise repeat on every pump tick
        // (issue #27, risk table).
        if self.engine.lock().unwrap().is_exclusive() {
            if !self.crossfade_refusal_logged.swap(true, Ordering::SeqCst) {
                iwaks_log::line(
                    iwaks_log::Level::Warn,
                    "crossfade is unavailable while exclusive output is on",
                );
            }
            return;
        }
        // Before a handover the "free" slot is the core the ramp is fading *in*,
        // and reloading it would throw the incoming track away. After it, the
        // third core is genuinely free and a short next track can still be
        // prefetched in time (issue #27).
        if let Some(fade) = self.fade.lock().unwrap().clone() {
            if !fade.swapped {
                return;
            }
        }

        // One critical section (queue → tracks, the order used elsewhere) so the
        // decision and the path cannot come from two different queue states.
        let (after, path, format) = {
            let q = self.queue.lock().unwrap();
            let tracks = self.tracks.lock().unwrap();
            let Some(after) = q.after_end() else {
                return; // nothing follows
            };
            if Some(after) == q.current() {
                return; // repeat-one: the same track, nothing to prefetch
            }
            match tracks.get(after) {
                Some(t) => (after, t.path.clone(), song_format(t)),
                None => return,
            }
        };

        // Only prefetch when the current track really is about to end.
        let s = self.snapshot();
        if s.duration <= 0.0 {
            return; // unknown length (a stream): no fade window to aim at
        }
        let remaining = s.duration - s.position;
        if remaining > window {
            return;
        }
        // Never ramp for longer than the track has left: the overlap should end
        // with the track, not run into whatever follows it.
        let window = window.min(remaining.max(MIN_CROSSFADE_SECONDS));

        let Some(incoming_slot) = self.engine.lock().unwrap().idle_slot() else {
            return;
        };
        let Some(core) = self.engine.lock().unwrap().ensure_idle() else {
            return; // no second core available
        };

        // The incoming track must sound like the rest of the album: same sound
        // settings, same ReplayGain mode. Both are applied before the file
        // loads, so the very first frame is already filtered (stage 3 un-pauses
        // it).
        let plan = self.plan();
        self.prepare_effects(incoming_slot, format, true);
        let _ = core.command(&["set", "replaygain", plan.replaygain.as_mpv()]);
        let _ = core.command(&["set", "speed", &plan.speed.to_string()]);

        if core.command(&["loadfile", &path]).is_err() {
            self.clear_prefetch();
            return;
        }
        // Paused first: this is the stage-2 guarantee, and the fade below is the
        // only thing allowed to un-pause it.
        let _ = set_pause(&core, true);

        iwaks_log::line(
            iwaks_log::Level::Debug,
            &format!("prefetched the next track ({window:.1}s window)"),
        );
        self.emit();

        // Stage 3: cross it with what is playing right now.
        self.start_fade(&core, incoming_slot, after, window);
    }

    fn emit(&self) {
        let state = self.read_state();
        *self.state.lock().unwrap() = state.clone();
        if let Some(sink) = self.sink.lock().unwrap().as_ref() {
            sink(&state);
        }
    }

    /// Recompute the full state from libmpv properties (pump thread only).
    fn read_state(&self) -> PlayerState {
        let api = self.api();
        // Until the song is open its position is where it will start. Reporting
        // 0 would save that when Iwaks is closed right then.
        let starts_at = if self.stopped.load(Ordering::SeqCst) {
            0.0
        } else {
            *self.started_at.lock().unwrap()
        };
        let position = if self.opening.load(Ordering::SeqCst) {
            starts_at
        } else {
            api.get_double("playback-time")
                .unwrap_or(starts_at)
                .max(0.0)
        };
        let duration = api.get_double("duration").unwrap_or(0.0).max(0.0);
        let paused = api.get_flag("pause").unwrap_or(true);
        // The user's volume, not libmpv's: during a crossfade the cores are driven
        // below it by the ramp, and the slider must not follow them down
        // (issue #27).
        let volume = self.user_volume.load(Ordering::Relaxed).clamp(0, 100);
        let mute = api.get_flag("mute").unwrap_or(false);
        // Choices, not what libmpv is doing: Original plays at speed 1 without
        // ReplayGain, and that must not be saved as what the user wants.
        let speed = *self.speed.lock().unwrap();
        let replaygain = *self.replaygain.lock().unwrap();
        let sleep_remaining = self
            .sleep_deadline
            .lock()
            .unwrap()
            .map(|until| (until - Instant::now()).as_secs_f64().max(0.0));
        // Runs ten times a second, so nothing here may copy the whole queue.
        let (current, index, list_len, repeat, shuffle) = {
            // Same order as `play_index` (queue → tracks) to avoid ABBA.
            let queue = self.queue.lock().unwrap();
            let tracks = self.tracks.lock().unwrap();
            let index = queue.current();
            let current = index.and_then(|i| tracks.get(i).cloned());
            (current, index, tracks.len(), queue.repeat, queue.shuffle)
        };
        // Not inside the literal below: its locks would last until its end.
        let shape = self.shape.lock().unwrap().clone();
        let headroom_db = self.headroom_db();
        let signal = self.read_signal(&api, current.as_ref(), mute);
        PlayerState {
            current,
            index,
            list_len,
            position,
            duration,
            paused,
            stopped: self.stopped.load(Ordering::SeqCst),
            volume,
            mute,
            repeat,
            shuffle,
            queue_version: self.queue_version.load(Ordering::Relaxed),
            speed,
            sleep_remaining,
            shape,
            headroom_db,
            shape_failed: self.effects_failed(),
            replaygain,
            audio_device: api.get_string("audio-device").unwrap_or_default(),
            prefetched: self.engine.lock().unwrap().has_idle(),
            failure: self.failure.lock().unwrap().clone(),
            sound_mode: *self.mode.lock().unwrap(),
            replaygain_db: read_replaygain(&api, replaygain),
            signal,
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The crossfade/queue integration tests live in their own file (`tests.rs`):
/// this module already carries the production code, and the tests still reach
/// the private fields through `super::*`.
#[cfg(test)]
mod tests;
