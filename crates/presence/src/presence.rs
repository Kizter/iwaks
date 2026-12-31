//! Presence facade — ties what's playing to the RPC client.
//!
//! [`start`] spawns a single driver thread that owns a [`Client`] state
//! machine and a [`Transport`] (the Windows named pipe). It consumes
//! [`NowPlaying`] events from a channel, dedupes them (position ticks do not
//! re-send, a jump in the song does), and reconnects with backoff — all behaviours that
//! are unit-tested at the [`Client`] level and end-to-end below with a
//! scripted transport.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client::{Client, Effect, Event, Phase, Transport};
use crate::pipe::NamedPipe;
use crate::protocol::{Activity, Timestamps, OP_CLOSE};

/// What the user is listening to right now (player-agnostic — the Tauri
/// layer converts its own state into this).
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Position in the track, in seconds.
    pub position_secs: f64,
    /// Length of the track in seconds; 0 when it is not known.
    pub duration_secs: f64,
    /// How fast it really plays, 1 is normal.
    pub speed: f64,
    pub playing: bool,
    /// Album art as a URL Discord's servers can fetch, when one was resolved.
    /// `None` keeps the app logo as the card image. This crate never resolves
    /// it — lookup and caching belong to the app layer (`iwaks-cover`).
    pub cover_url: Option<String>,
}

/// Heading of the card: "Listening to Iwaks".
const APP_NAME: &str = "Iwaks";

/// Portal asset key used when `IWAKS_DISCORD_ASSET_KEY` is unset. The portal
/// added the end of the name itself.
const DEFAULT_ASSET_KEY: &str = "iwaks-mark-bqwovey0";

/// The time on the card may be this many seconds off before it is sent again.
const TIME_TOLERANCE: u64 = 2;

/// Discord takes this many activities in 20 seconds, and [`WINDOW`] is a little
/// longer to be sure. What comes sooner waits.
const MOST_SENT: usize = 5;
const WINDOW: Duration = Duration::from_secs(21);

/// Shortest pause between two activities that correct only the time, so that
/// a pause or another song after seeking around waits a few seconds at most.
const TIME_RESEND: Duration = Duration::from_secs(5);

/// Image asset keys, resolved by Discord against the Rich Presence assets
/// uploaded in the Developer Portal.
///
/// Only uploaded keys render, and an unresolved key is dropped from the
/// activity without a word — so a key must match the portal exactly
/// (case-sensitive).
///
/// A portal asset is not the only thing Discord can draw. Its servers fetch
/// `large_image` / `small_image` URLs themselves, so any publicly reachable
/// image works, while `file://` and loopback addresses cannot (they never
/// leave the user's machine). Verified against the live client: artwork from a
/// public CDN displays, `127.0.0.1` shows a broken image. That is what
/// [`NowPlaying::cover_url`] carries — see `iwaks-cover` for the lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetKeys {
    /// Portal asset shown when no album cover was resolved for the track — by
    /// default the Iwaks logo.
    pub large: Option<String>,
    /// Badge drawn over the large image. When a cover is present and this is
    /// unset, `large` moves into the small slot so the app still identifies
    /// itself.
    pub small: Option<String>,
}

impl AssetKeys {
    /// Read the keys from the environment. Overrides exist because the portal
    /// is the only place assets can be registered: renaming an asset there
    /// must not require a rebuild.
    pub fn from_env() -> Self {
        let var = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        Self {
            large: var("IWAKS_DISCORD_ASSET_KEY").or_else(|| Some(DEFAULT_ASSET_KEY.to_string())),
            small: var("IWAKS_DISCORD_SMALL_ASSET_KEY"),
        }
    }
}

impl Default for AssetKeys {
    fn default() -> Self {
        Self {
            large: Some(DEFAULT_ASSET_KEY.to_string()),
            small: None,
        }
    }
}

/// We poll the pipe for frames roughly this often while idle.
const MAX_IDLE: Duration = Duration::from_millis(50);

/// Spawn the presence driver. The thread keeps running until the sender of
/// `rx` is dropped (app shutdown); a dropped [`JoinHandle`] detaches it.
pub fn start(app_id: &str, rx: Receiver<Option<NowPlaying>>) -> JoinHandle<()> {
    let app_id = app_id.to_string();
    std::thread::spawn(move || {
        run_with_transport(
            app_id,
            rx,
            Box::new(NamedPipe::new()),
            AssetKeys::from_env(),
        )
    })
}

/// The driver loop; also the entry point for integration tests with a
/// scripted [`Transport`].
fn run_with_transport(
    app_id: String,
    rx: Receiver<Option<NowPlaying>>,
    mut transport: Box<dyn Transport>,
    assets: AssetKeys,
) {
    if cfg!(debug_assertions) {
        iwaks_log::line(
            iwaks_log::Level::Debug,
            &format!("discord presence: app id = {app_id}"),
        );
    }
    let pid = std::process::id();
    let mut client = Client::new(&app_id, pid);
    // Try to connect right away, before the user even plays anything, so the
    // presence registers as soon as Discord is online.
    let mut effects: VecDeque<Effect> = client.on_event(Event::Timer).into();
    let mut wait_until: Option<Instant> = None;
    let mut last_phase = client.phase();
    // What Discord should show now, and what it was given.
    let mut wanted: Option<Card> = None;
    let mut pace = Pace::default();

    loop {
        // (1) Carry out effects; they may schedule more (connect → handshake
        // write, READY → SET_ACTIVITY, …).
        while let Some(effect) = effects.pop_front() {
            match effect {
                Effect::OpenPipe => {
                    let event = match transport.connect() {
                        Ok(()) => Event::Opened,
                        Err(cause) => {
                            if cfg!(debug_assertions) {
                                iwaks_log::line(
                                    iwaks_log::Level::Debug,
                                    &format!("discord presence: Discord not reachable — {cause}"),
                                );
                            }
                            Event::ConnectFailed
                        }
                    };
                    effects.extend(client.on_event(event));
                }
                Effect::Write(bytes) => {
                    if let Err(cause) = transport.write(&bytes) {
                        if cfg!(debug_assertions) {
                            iwaks_log::line(
                                iwaks_log::Level::Debug,
                                &format!("discord presence: write failed — {cause}"),
                            );
                        }
                        // Broken pipe — let the client schedule a reconnect.
                        effects.extend(client.on_event(Event::Disconnected));
                    }
                }
                Effect::ClosePipe => transport.close(),
                Effect::Wait(delay) => wait_until = Some(Instant::now() + delay),
            }
        }

        // (2) Poll the pipe for frames (never blocks).
        if transport.is_open() {
            match transport.try_read_frame() {
                Ok(Some(frame)) => {
                    if cfg!(debug_assertions) && frame.opcode == OP_CLOSE {
                        iwaks_log::line(
                            iwaks_log::Level::Debug,
                            &format!(
                                "discord presence: Discord closed the connection: {}",
                                frame.payload
                            ),
                        );
                    }
                    if cfg!(debug_assertions) && frame.payload.contains("\"evt\":\"ERROR\"") {
                        iwaks_log::line(
                            iwaks_log::Level::Debug,
                            &format!("discord presence: refused: {}", frame.payload),
                        );
                    }
                    effects.extend(client.on_event(Event::Frame(frame)));
                }
                Ok(None) => {}
                Err(cause) => {
                    if cfg!(debug_assertions) {
                        iwaks_log::line(
                            iwaks_log::Level::Debug,
                            &format!("discord presence: read error — {cause}"),
                        );
                    }
                    effects.extend(client.on_event(Event::Disconnected));
                }
            }
        }

        // (3) Reconnect timer matured?
        if let Some(until) = wait_until {
            if Instant::now() >= until {
                wait_until = None;
                effects.extend(client.on_event(Event::Timer));
            }
        }

        // (4) Wait for the next user event (this doubles as the poll sleep).
        let idle = match wait_until {
            Some(until) => until
                .saturating_duration_since(Instant::now())
                .min(MAX_IDLE),
            None => MAX_IDLE,
        };
        match rx.recv_timeout(idle) {
            Ok(first) => {
                // Only the newest counts: the time of an older one is off.
                let newest = rx.try_iter().last().unwrap_or(first);
                wanted = newest.map(|np| Card::new(&np, unix_now(), &assets));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return, // app shutting down
        }
        // Checked every round, so what had to wait goes out later. Until Discord
        // is there the client only keeps it, which costs nothing.
        let ready = client.phase() == Phase::Ready;
        if pace.take(&wanted, ready, Instant::now()) {
            effects.extend(client.set_activity(wanted.as_ref().map(|card| card.activity.clone())));
        }

        // (5) Diagnostics: log connection-phase transitions once each.
        if cfg!(debug_assertions) && client.phase() != last_phase {
            log_phase_change(last_phase, client.phase());
            last_phase = client.phase();
        }
    }
}

/// Debug-only log of a connection-phase transition (helps diagnose why the
/// presence does not appear: unreachable pipe, rejected handshake, drop).
fn log_phase_change(before: Phase, after: Phase) {
    let message = match (before, after) {
        (Phase::Handshaking, Phase::Ready) => "connected to Discord RPC (READY)".to_string(),
        (Phase::Handshaking, Phase::Disconnected) => {
            "handshake failed — Discord closed the connection (check the Application ID)"
                .to_string()
        }
        (Phase::Ready, Phase::Disconnected) => "RPC connection lost — reconnecting".to_string(),
        _ => return,
    };
    iwaks_log::line(
        iwaks_log::Level::Debug,
        &format!("discord presence: {message}"),
    );
}

/// An activity and what it takes to tell it from the next one.
#[derive(Clone)]
struct Card {
    key: String,
    activity: Activity,
}

impl Card {
    fn new(np: &NowPlaying, now: u64, assets: &AssetKeys) -> Self {
        Self {
            key: content_key(np),
            activity: activity_for(np, timeline(np, now), assets),
        }
    }
}

/// Decides when Discord gets a card.
#[derive(Default)]
struct Pace {
    sent: Option<Card>,
    /// When the last ones went out, oldest first.
    times: VecDeque<Instant>,
    /// When the last one went out, if it only corrected the time.
    corrected: Option<Instant>,
    ready: bool,
}

impl Pace {
    /// Whether to send `wanted` now. It then counts as sent.
    fn take(&mut self, wanted: &Option<Card>, ready: bool, now: Instant) -> bool {
        let recent = |at: &Instant, span| now.duration_since(*at) < span;
        if ready && !self.ready && self.sent.is_some() {
            // The client sends what it kept by itself when Discord is there.
            self.times.push_back(now);
        }
        self.ready = ready;
        let mut only_time = false;
        match (wanted, &self.sent) {
            (None, None) => return false,
            (Some(new), Some(old)) if new.key == old.key => {
                let (new, old) = (&new.activity.timestamps, &old.activity.timestamps);
                if !moved(new.as_ref(), old.as_ref()) {
                    return false;
                }
                // Nothing else is different.
                only_time = true;
            }
            _ => {}
        }
        if ready {
            while self.times.front().is_some_and(|at| !recent(at, WINDOW)) {
                self.times.pop_front();
            }
            let too_soon = only_time && self.corrected.is_some_and(|at| recent(&at, TIME_RESEND));
            if too_soon || self.times.len() >= MOST_SENT {
                return false;
            }
            self.times.push_back(now);
            self.corrected = only_time.then_some(now);
        }
        self.sent = wanted.clone();
        true
    }
}

/// Whether the times are too far apart to leave them (seek, speed, repeat, a
/// stall).
fn moved(a: Option<&Timestamps>, b: Option<&Timestamps>) -> bool {
    let off = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (Some(a), Some(b)) => a.abs_diff(b) >= TIME_TOLERANCE,
        (a, b) => a != b,
    };
    match (a, b) {
        (Some(a), Some(b)) => off(a.start, b.start) || off(a.end, b.end),
        (a, b) => a != b,
    }
}

/// When the song began and when it ends, from which Discord draws the times and
/// the bar. `None` while paused, because Discord would keep counting.
fn timeline(np: &NowPlaying, now: u64) -> Option<Timestamps> {
    if !np.playing {
        return None;
    }
    let speed = if np.speed > 0.0 { np.speed } else { 1.0 };
    let seconds = |song: f64| (song.max(0.0) / speed).round() as u64;
    let start = now.saturating_sub(seconds(np.position_secs));
    let length = seconds(np.duration_secs);
    Some(Timestamps {
        start: Some(start),
        end: (length > 0).then(|| start + length),
    })
}

/// Content identity: without the time, which `moved` compares. The
/// cover *is* included — it arrives after the track started, and without it the
/// enriched activity would be treated as a duplicate and never sent.
fn content_key(np: &NowPlaying) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        np.title,
        np.artist.as_deref().unwrap_or(""),
        np.album.as_deref().unwrap_or(""),
        np.playing,
        np.cover_url.as_deref().unwrap_or("")
    )
}

/// Build the activity for what is playing: "Listening to Iwaks", the title, the
/// artist below it, and the cover with the Iwaks icon on its corner.
///
/// The album is not sent, because Discord prints `large_text` of a Listening
/// card as a third line. The member list shows the title all the same, see
/// `STATUS_DISPLAY_DETAILS`.
fn activity_for(np: &NowPlaying, times: Option<Timestamps>, assets: &AssetKeys) -> Activity {
    let mut activity = Activity::listening().name(APP_NAME).details(&np.title);
    if let Some(artist) = &np.artist {
        activity = activity.state(artist);
    }
    // The cover takes the large slot and the logo becomes its badge. Without a
    // cover the logo is the large image, and a badge only if one was chosen.
    let large = np.cover_url.as_ref().or(assets.large.as_ref());
    let logo = np.cover_url.as_ref().and(assets.large.as_ref());
    if let Some(image) = large {
        activity = activity.large_image(image);
    }
    if let Some(badge) = assets.small.as_ref().or(logo) {
        activity = activity.small_image(badge).small_text(APP_NAME);
    }
    if let Some(times) = times {
        activity = activity.timestamps(times);
    }
    activity
}

/// Current Unix seconds.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{decode_frame, encode_frame, OP_FRAME, OP_HANDSHAKE};
    use std::sync::mpsc;

    fn np(title: &str, position: f64, playing: bool) -> NowPlaying {
        NowPlaying {
            title: title.to_string(),
            artist: Some("Artis".to_string()),
            album: Some("Album".to_string()),
            position_secs: position,
            duration_secs: 310.0,
            speed: 1.0,
            playing,
            cover_url: None,
        }
    }

    /// A track carrying a resolved cover, as the app sends once a lookup lands.
    fn np_with_cover(title: &str, url: &str) -> NowPlaying {
        NowPlaying {
            cover_url: Some(url.to_string()),
            ..np(title, 0.0, true)
        }
    }

    fn assets_of(a: &Activity) -> serde_json::Value {
        let payload = crate::protocol::set_activity_json(1, "x", Some(a));
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        v["args"]["activity"]["assets"].clone()
    }

    #[test]
    fn content_key_ignores_position() {
        assert_eq!(
            content_key(&np("Lagu", 10.0, true)),
            content_key(&np("Lagu", 99.0, true))
        );
        assert_ne!(
            content_key(&np("Lagu", 10.0, true)),
            content_key(&np("Lagu", 99.0, false))
        );
        assert_ne!(
            content_key(&np("Lagu", 10.0, true)),
            content_key(&np("Lain", 10.0, true))
        );
    }

    /// Discord draws `large_image` prominently and `small_image` as a badge on
    /// top of it, so the album sleeve takes the large slot and the app logo
    /// becomes the badge. This is the layout a Discord user expects: the music
    /// they are hearing, plus which player is playing it.
    #[test]
    fn a_cover_takes_the_large_slot_and_the_logo_becomes_the_badge() {
        let url = "https://cdn.example/album/600x600bb.jpg";
        let assets = assets_of(&activity_for(
            &np_with_cover("Lagu", url),
            None,
            &AssetKeys::default(),
        ));
        assert_eq!(assets["large_image"], url);
        assert_eq!(assets["small_image"], DEFAULT_ASSET_KEY);
    }

    /// With no cover (feature off, no match, or offline) the card keeps the
    /// logo alone — no empty large image and no duplicate badge.
    #[test]
    fn without_a_cover_the_logo_stays_the_large_image() {
        let assets = assets_of(&activity_for(
            &np("Lagu", 0.0, true),
            None,
            &AssetKeys::default(),
        ));
        assert_eq!(assets["large_image"], DEFAULT_ASSET_KEY);
        assert!(assets.get("small_image").is_none(), "{assets}");
    }

    /// An explicitly configured badge key still wins over the logo fallback.
    #[test]
    fn a_configured_small_asset_key_overrides_the_logo_badge() {
        let keys = AssetKeys {
            large: Some(DEFAULT_ASSET_KEY.to_string()),
            small: Some("note".to_string()),
        };
        let url = "https://cdn.example/album/600x600bb.jpg";
        let assets = assets_of(&activity_for(&np_with_cover("Lagu", url), None, &keys));
        assert_eq!(assets["small_image"], "note");
    }

    /// A cover is resolved asynchronously, after the activity for that track
    /// was already sent. The content key decides whether a resend happens, so
    /// an arriving cover must change it — otherwise the sleeve would never
    /// appear.
    #[test]
    fn an_arriving_cover_changes_the_content_key() {
        let before = np("Lagu", 5.0, true);
        let after = np_with_cover("Lagu", "https://cdn.example/album/600x600bb.jpg");
        assert_ne!(content_key(&before), content_key(&after));
    }

    /// The reverse also holds: leaving a track must not be blocked by a stale
    /// cover lingering on the cleared state.
    #[test]
    fn content_key_still_separates_different_tracks() {
        let a = np_with_cover("Lagu A", "https://cdn.example/a.jpg");
        let b = np_with_cover("Lagu B", "https://cdn.example/a.jpg");
        assert_ne!(content_key(&a), content_key(&b));
    }

    #[test]
    fn the_card_says_iwaks_title_artist_and_time() {
        let n = np_with_cover("Lagu A", "https://cdn.example/a.jpg");
        let times = timeline(&np("Lagu A", 141.0, true), 1_000_000);
        let a = activity_for(&n, times, &AssetKeys::default());
        let payload = crate::protocol::set_activity_json(1, "x", Some(&a));
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            v["args"]["activity"],
            serde_json::json!({
                "type": 2,
                "name": "Iwaks",
                "details": "Lagu A",
                "state": "Artis",
                "status_display_type": 2,
                "assets": {
                    "large_image": "https://cdn.example/a.jpg",
                    "small_image": DEFAULT_ASSET_KEY,
                    "small_text": "Iwaks",
                },
                "timestamps": { "start": 1_000_000 - 141, "end": 1_000_000 - 141 + 310 },
            })
        );
    }

    #[test]
    fn the_time_follows_speed_and_an_unknown_length() {
        let fast = NowPlaying {
            speed: 2.0,
            ..np("Lagu", 100.0, true)
        };
        let t = timeline(&fast, 1000).unwrap();
        assert_eq!((t.start, t.end), (Some(950), Some(1105)));
        let unknown = NowPlaying {
            duration_secs: 0.0,
            ..np("Lagu", 100.0, true)
        };
        let t = timeline(&unknown, 1000).unwrap();
        assert_eq!((t.start, t.end), (Some(900), None));
    }

    /// Whether `np` goes out `after` seconds from `start`.
    fn goes(pace: &mut Pace, start: Instant, after: u64, np: Option<&NowPlaying>) -> bool {
        let card = np.map(|np| Card::new(np, 1000 + after, &AssetKeys::default()));
        pace.take(&card, true, start + Duration::from_secs(after))
    }

    #[test]
    fn a_jump_goes_out_but_a_tick_does_not() {
        let start = Instant::now();
        let mut pace = Pace::default();
        let mut go = |after, np: &NowPlaying| goes(&mut pace, start, after, Some(np));
        assert!(go(0, &np("Lagu", 10.0, true)));
        for t in 1..=60 {
            assert!(!go(t, &np("Lagu", 10.0 + t as f64, true)), "tick");
        }
        assert!(go(61, &np("Lagu", 200.0, true)), "seek");
        assert!(go(81, &np("Lagu", 0.0, true)), "repeat");
        let fast = NowPlaying {
            speed: 2.0,
            ..np("Lagu", 20.0, true)
        };
        assert!(go(101, &fast), "speed");
        assert!(go(121, &np("Lagu", 60.0, false)), "pause");
        assert!(!go(141, &np("Lagu", 90.0, false)), "no time while paused");
        assert!(go(142, &np("Lagu", 90.0, true)), "resume");
    }

    /// Right after a skip the length can still be that of the song before.
    #[test]
    fn the_first_correction_of_a_song_does_not_wait() {
        let start = Instant::now();
        let mut pace = Pace::default();
        let stale = NowPlaying {
            duration_secs: 600.0,
            ..np("Lagu", 0.0, true)
        };
        assert!(goes(&mut pace, start, 0, Some(&stale)));
        assert!(goes(&mut pace, start, 0, Some(&np("Lagu", 0.0, true))));
        // Also right after a seek in the song before.
        let next = NowPlaying {
            title: "Lain".to_string(),
            ..stale
        };
        assert!(goes(&mut pace, start, 1, Some(&next)));
        assert!(goes(&mut pace, start, 1, Some(&np("Lain", 0.0, true))));
    }

    #[test]
    fn seeking_around_leaves_room_and_ends_with_the_right_time() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert!(goes(&mut pace, start, 0, Some(&np("Lagu", 0.0, true))));
        // Ten seconds further every second.
        let sent = (1..=16)
            .filter(|t| {
                goes(
                    &mut pace,
                    start,
                    *t,
                    Some(&np("Lagu", *t as f64 * 10.0, true)),
                )
            })
            .count();
        assert_eq!(sent, 4);
        // The last seek was held back and goes out once there is room.
        let after = |t: u64| np("Lagu", 170.0 + (t - 17) as f64, true);
        let first = (17..60).find(|t| goes(&mut pace, start, *t, Some(&after(*t))));
        assert_eq!(first, Some(21));
        assert!((22..60).all(|t| !goes(&mut pace, start, t, Some(&after(t)))));
    }

    #[test]
    fn many_songs_at_once_end_with_the_last_one() {
        let start = Instant::now();
        let mut pace = Pace::default();
        for n in 0..5 {
            assert!(goes(
                &mut pace,
                start,
                n,
                Some(&np(&n.to_string(), 0.0, true))
            ));
        }
        let last = np("Terakhir", 0.0, false);
        assert!(!goes(&mut pace, start, 5, Some(&last)));
        assert!(!goes(&mut pace, start, 20, Some(&last)));
        assert!(goes(&mut pace, start, 21, Some(&last)));
        assert!(!goes(&mut pace, start, 40, Some(&last)), "only once");
        assert!(goes(&mut pace, start, 41, None), "stop");
        assert!(!goes(&mut pace, start, 42, None));
    }

    #[test]
    fn waiting_for_discord_uses_room_for_one_only() {
        let now = Instant::now();
        let mut pace = Pace::default();
        for n in 0..9 {
            let card = Some(Card::new(
                &np(&n.to_string(), 0.0, true),
                0,
                &AssetKeys::default(),
            ));
            assert!(pace.take(&card, false, now));
        }
        let more = (0..9)
            .filter(|n| {
                goes(
                    &mut pace,
                    now,
                    0,
                    Some(&np(&format!("Lagu {n}"), 0.0, true)),
                )
            })
            .count();
        assert_eq!(more, MOST_SENT - 1);
    }

    #[test]
    fn asset_keys_choose_which_images_are_sent() {
        let keys = AssetKeys {
            large: Some("cover".to_string()),
            small: Some("note".to_string()),
        };
        let a = activity_for(&np("Lagu", 0.0, true), None, &keys);
        let payload = crate::protocol::set_activity_json(1, "x", Some(&a));
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["args"]["activity"]["assets"]["large_image"], "cover");
        assert_eq!(v["args"]["activity"]["assets"]["small_image"], "note");
    }

    /// Discord drops unresolved keys, so a misconfigured key must produce no
    /// assets at all rather than a broken image reference.
    #[test]
    fn missing_asset_keys_send_no_images() {
        let a = activity_for(
            &np("Lagu", 0.0, true),
            None,
            &AssetKeys {
                large: None,
                small: None,
            },
        );
        let payload = crate::protocol::set_activity_json(1, "x", Some(&a));
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert!(v["args"]["activity"].get("assets").is_none());
    }

    #[test]
    fn a_paused_song_has_no_time() {
        assert_eq!(timeline(&np("Lagu A", 12.0, false), 1_000_000), None);
    }

    #[test]
    fn a_song_without_an_artist_has_only_its_title() {
        let mut n = np("Lagu", 0.0, true);
        n.artist = None;
        let a = activity_for(&n, None, &AssetKeys::default());
        assert_eq!((a.details.as_deref(), a.state), (Some("Lagu"), None));
    }

    /// A scripted transport: writes go to a channel the test asserts on,
    /// frames arrive from a channel the test feeds (last one wins per poll).
    struct ScriptedTransport {
        writes: mpsc::Sender<Vec<u8>>,
        script: mpsc::Receiver<Script>,
        open: bool,
    }

    enum Script {
        Frame(Vec<u8>),
    }

    impl Transport for ScriptedTransport {
        fn connect(&mut self) -> Result<(), String> {
            self.open = true;
            Ok(())
        }
        fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
            let _ = self.writes.send(bytes.to_vec());
            Ok(())
        }
        fn try_read_frame(&mut self) -> Result<Option<crate::protocol::Frame>, String> {
            match self.script.try_recv() {
                Ok(Script::Frame(bytes)) => {
                    decode_frame(&bytes).map(Some).map_err(|e| e.to_string())
                }
                Err(_) => Ok(None),
            }
        }
        fn close(&mut self) {
            self.open = false;
        }
        fn is_open(&self) -> bool {
            self.open
        }
    }

    #[test]
    fn e2e_pushes_activity_dedupes_and_clears() {
        let (tx_user, rx_user) = mpsc::channel::<Option<NowPlaying>>();
        let (tx_write, rx_write) = mpsc::channel::<Vec<u8>>();
        let (tx_script, rx_script) = mpsc::channel::<Script>();

        let handle = std::thread::spawn(move || {
            run_with_transport(
                "1553".to_string(),
                rx_user,
                Box::new(ScriptedTransport {
                    writes: tx_write,
                    script: rx_script,
                    open: false,
                }),
                AssetKeys::default(),
            )
        });

        // 1) Driver connects and sends the handshake on its own.
        let handshake = rx_write
            .recv_timeout(Duration::from_secs(3))
            .expect("handshake frame");
        let f = decode_frame(&handshake).unwrap();
        assert_eq!(f.opcode, OP_HANDSHAKE);

        // 2) Discord answers READY.
        tx_script
            .send(Script::Frame(encode_frame(OP_FRAME, r#"{"cmd":"READY"}"#)))
            .unwrap();

        // 3) Play a track → SET_ACTIVITY with details + start timestamp.
        tx_user.send(Some(np("Lagu A", 12.0, true))).unwrap();
        let activity = rx_write
            .recv_timeout(Duration::from_secs(3))
            .expect("SET_ACTIVITY frame");
        let f = decode_frame(&activity).unwrap();
        let v: serde_json::Value = serde_json::from_str(&f.payload).unwrap();
        assert_eq!(v["cmd"], "SET_ACTIVITY");
        assert_eq!(v["args"]["activity"]["details"], "Lagu A");
        assert!(v["args"]["activity"]["timestamps"]["start"].is_u64());

        // 4) Position tick with SAME content → no re-send.
        tx_user.send(Some(np("Lagu A", 12.2, true))).unwrap();
        assert!(
            rx_write.recv_timeout(Duration::from_millis(400)).is_err(),
            "position ticks must not re-send the activity"
        );

        // 5) Pause (same track) → clear timestamps via a new activity.
        tx_user.send(Some(np("Lagu A", 42.0, false))).unwrap();
        let paused = rx_write
            .recv_timeout(Duration::from_secs(3))
            .expect("paused activity");
        let f = decode_frame(&paused).unwrap();
        let v: serde_json::Value = serde_json::from_str(&f.payload).unwrap();
        assert!(v["args"]["activity"].get("timestamps").is_none());

        // 6) Stop → clear activity.
        tx_user.send(None).unwrap();
        let clear = rx_write
            .recv_timeout(Duration::from_secs(3))
            .expect("clear activity");
        let f = decode_frame(&clear).unwrap();
        assert!(f.payload.contains("\"activity\":null"));

        // 7) Shutdown: dropping the sender ends the loop cleanly.
        drop(tx_user);
        handle.join().expect("driver exits on channel close");
    }
}
