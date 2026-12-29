//! Original or Adjusted, remembered for each output device (1.5.0).
//!
//! Original goes past the volume, equalizer and ReplayGain of Iwaks, so the
//! same song would suddenly be much louder. Where the device has a volume of
//! its own, that one is lowered by as much before the switch and put back
//! afterwards. Where it has none, the page tells the user how much louder it
//! can get. Either way playback is paused, see [`Player::set_output`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use iwaks_library::db::Library;
use iwaks_player::shape::{Format, Loudness};
use iwaks_player::{volume_db, OutputError, Player, PlayerState, ReplayGainMode, SoundMode};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::devices::{self, Bus, Facts, Volume};
use crate::shapes;
use crate::{open_lib, player, read_setting, AppState, PLAYER_UNAVAILABLE, SETTING_AUDIO_DEVICE};

const SETTING_SOUND_DEVICES: &str = "sound.devices.v1";

/// 10 on the volume slider. Below that it is as good as silent.
const QUIETEST_DB: f64 = -60.0;
/// What ReplayGain takes off a very loud song. Always counted when it is on:
/// the loaded song may have no tag, and the next one may be loud.
const LOUD_SONG_DB: f64 = 15.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct DeviceSound {
    #[serde(default)]
    mode: SoundMode,
    /// The device volume last used in Original, in percent.
    #[serde(default)]
    level: Option<i64>,
    /// The Windows volume from before Original, until it is put back. Stored,
    /// because the device can be unplugged and Iwaks can crash.
    #[serde(default)]
    before: Option<i64>,
    /// [`own_level`] from back then.
    #[serde(default)]
    own_db: Option<f64>,
}

impl DeviceSound {
    /// The volume to put back, if nobody changed it since Iwaks did, and if
    /// Iwaks was not turned up meanwhile to make up for it.
    fn left_behind(&self, now: i64, own_db: f64) -> Option<i64> {
        let untouched = self.level.is_some_and(|level| (level - now).abs() <= 1);
        let not_louder = self.own_db.is_some_and(|then| own_db <= then + 0.5);
        self.before.filter(|_| untouched && not_louder)
    }
}

type DeviceSounds = BTreeMap<String, DeviceSound>;

/// Damaged or missing means that no device was set to Original.
fn parse(raw: Option<&str>) -> DeviceSounds {
    raw.and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

fn stored(db_path: &Path, device: &str) -> DeviceSound {
    parse(read_setting(db_path, SETTING_SOUND_DEVICES).as_deref())
        .remove(device)
        .unwrap_or_default()
}

fn store(
    db_path: &Path,
    device: &str,
    change: impl FnOnce(&mut DeviceSound),
) -> Result<(), String> {
    let lib = Library::open(&db_path.to_string_lossy()).map_err(|e| e.to_string())?;
    let raw = lib
        .setting(SETTING_SOUND_DEVICES)
        .map_err(|e| e.to_string())?;
    let mut all = parse(raw.as_deref());
    change(all.entry(device.to_string()).or_default());
    let raw = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    lib.set_setting(SETTING_SOUND_DEVICES, &raw)
        .map_err(|e| e.to_string())
}

/// Why a device can't play Original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    /// "System default" can become any device at any time.
    NoDevice,
    Bluetooth,
    NotConnected,
    /// Original would be heard all the same.
    Muted,
}

fn refusal(device: &str, facts: Option<&Facts>) -> Option<Refusal> {
    if device.is_empty() {
        return Some(Refusal::NoDevice);
    }
    match facts {
        None => Some(Refusal::NotConnected),
        Some(facts) if facts.bus == Bus::Bluetooth => Some(Refusal::Bluetooth),
        Some(facts) if facts.level.muted => Some(Refusal::Muted),
        Some(_) => None,
    }
}

/// The equalizer, tone, balance and dynamics of the user, for the loaded song.
fn shaped(state: &PlayerState) -> Loudness {
    let other = Format::default();
    let rate = state.current.as_ref().and_then(|t| t.sample_rate);
    let format = Format {
        rate: rate.filter(|r| *r > 0).unwrap_or(other.rate),
        ..other
    };
    state.shape.filters(format).loudness(format.rate)
}

/// What volume and ReplayGain take off a song, in dB.
fn turned_down(state: &PlayerState, replaygain_db: f64) -> f64 {
    let volume = -volume_db(state.volume).max(QUIETEST_DB);
    match state.replaygain {
        ReplayGainMode::Off => volume,
        _ => volume + (-replaygain_db).max(LOUD_SONG_DB),
    }
}

/// How many dB Adjusted takes off a song. What makes it louder is left out.
fn taken_away(state: &PlayerState) -> f64 {
    turned_down(state, state.replaygain_db) + (-shaped(state).lowest).max(0.0)
}

/// How loud the choices of the user are in Adjusted, whatever song is loaded.
fn own_level(state: &PlayerState) -> f64 {
    shaped(state).highest - turned_down(state, 0.0)
}

/// The device volume for Original, and how much louder it still gets.
#[derive(Debug, PartialEq)]
struct Match {
    /// `None` when the device can't do it.
    db: Option<f64>,
    louder_db: f64,
}

fn match_level(taken_away: f64, facts: &Facts) -> Match {
    let level = facts.level;
    let taken_away = taken_away + (-level.mixer_db).clamp(0.0, -QUIETEST_DB);
    if !level.hardware {
        // Exclusive output goes past the Windows volume too.
        return Match {
            db: None,
            louder_db: taken_away + (-level.db).max(0.0),
        };
    }
    let wanted = level.db - taken_away;
    let db = wanted.max(level.min_db);
    Match {
        db: Some(db),
        louder_db: db - wanted,
    }
}

/// The device whose own volume Original changed.
struct Lowered {
    device: String,
    /// The Windows volume from before.
    before: i64,
    /// The level last seen, which is also stored.
    level: i64,
}

/// Holds the device that is lowered for Original. Locked during every change
/// of device or mode, from the first look at the state to the last step.
#[derive(Default)]
pub struct SoundOutput(Mutex<Option<Lowered>>);

/// Where the device volume starts in Original.
enum Start {
    /// As loud as it is now.
    Matched,
    /// As the user left it on this device, but never louder than it is.
    Remembered,
}

/// Everything a switch needs, while no other one can happen.
struct Session<'a> {
    lowered: MutexGuard<'a, Option<Lowered>>,
    player: &'a Player,
    db_path: &'a Path,
    /// At launch nothing was heard yet, and what is stored counts.
    starting: bool,
}

impl SoundOutput {
    fn session<'a>(&'a self, player: &'a Player, db_path: &'a Path) -> Session<'a> {
        Session {
            lowered: self.0.lock().expect("sound output"),
            player,
            db_path,
            starting: false,
        }
    }

    /// Iwaks closes: put back what Windows had. Playback must have ended.
    pub fn close(&self, db_path: &Path) {
        let mut lowered = self.0.lock().expect("sound output");
        if let Some(l) = lowered.as_mut() {
            remember_level(l, db_path);
        }
        put_back(lowered.take(), db_path);
    }
}

impl Session<'_> {
    /// Play on `device`, in the mode the user chose for it.
    fn use_device(&mut self, device: &str) -> Result<(), OutputError> {
        let now = self.player.snapshot();
        // At launch the player has no sound of its own to keep yet.
        if !self.starting && self.is_another(device) {
            shapes::save_before_leaving(self.db_path, &now.audio_device, &now.shape);
        }
        if stored(self.db_path, device).mode == SoundMode::Original {
            match self.original(device, Start::Remembered) {
                Err(OutputError::Refused(e)) => {
                    warn("Original not available, using Adjusted", &e);
                }
                done => return done,
            }
        }
        self.adjusted(device)
    }

    /// Whether `device` brings its own sound. On the one in use, what is stored
    /// may be older than what is heard.
    fn is_another(&self, device: &str) -> bool {
        let now = self.player.snapshot().audio_device;
        self.starting || shapes::key(&now) != shapes::key(device)
    }

    fn adjusted(&mut self, device: &str) -> Result<(), OutputError> {
        if let Some(l) = self.lowered.as_mut() {
            remember_level(l, self.db_path);
        }
        let shape = shapes::load(self.db_path, device).filter(|_| self.is_another(device));
        let done = self
            .player
            .set_output_with(device, SoundMode::Adjusted, shape.as_ref());
        // Not before Iwaks is surely back at the user's own volume.
        if done != Err(OutputError::Unknown)
            && self.player.snapshot().sound_mode == SoundMode::Adjusted
        {
            put_back(self.lowered.take(), self.db_path);
            if done.is_ok() {
                self.heal(device);
            }
        } else if done == Err(OutputError::Unknown) {
            // Nobody knows what is heard now. What to put back is stored.
            *self.lowered = None;
        }
        done
    }

    /// The device was unplugged, or Iwaks crashed, while it was lowered.
    fn heal(&self, device: &str) {
        let sound = stored(self.db_path, device);
        if sound.before.is_none() {
            return;
        }
        let Ok(facts) = devices::facts(device) else {
            return;
        };
        let own_db = own_level(&self.player.snapshot());
        match sound.left_behind(facts.level.percent, own_db) {
            Some(before) => put_back(
                Some(Lowered {
                    device: device.to_string(),
                    before,
                    level: facts.level.percent,
                }),
                self.db_path,
            ),
            None => forget_before(device, self.db_path),
        }
    }

    fn original(&mut self, device: &str, start: Start) -> Result<(), OutputError> {
        let refused = |why: String| Err(OutputError::Refused(why));
        let now = self.player.snapshot();
        if now.sound_mode == SoundMode::Original && now.audio_device == device {
            return Ok(());
        }
        let facts = match devices::facts(device) {
            Ok(facts) => facts,
            Err(e) => return refused(e),
        };
        if let Some(why) = refusal(device, Some(&facts)) {
            return refused(format!("Original is not possible here ({why:?})"));
        }
        if let Some(l) = self.lowered.as_mut() {
            remember_level(l, self.db_path);
        }

        // Quieter first. From here on every way out either puts the volume
        // back with Iwaks at the user's own volume, or leaves it low.
        let mut next = None;
        if facts.level.hardware {
            let sound = stored(self.db_path, device);
            let percent = facts.level.percent;
            let own_db = own_level(&now);
            let left = sound.left_behind(percent, own_db);
            let mut lowered = Lowered {
                device: device.to_string(),
                before: left.unwrap_or(percent),
                level: percent,
            };
            let before = lowered.before;
            if let Err(e) = store(self.db_path, device, |d| {
                d.before = Some(before);
                if left.is_none() {
                    d.own_db = Some(own_db);
                }
            }) {
                return refused(e);
            }
            let to = match start {
                Start::Matched => match_level(taken_away(&now), &facts).db,
                Start::Remembered => None,
            }
            .map_or_else(
                || Volume::Percent(sound.level.unwrap_or(0).min(percent)),
                Volume::Db,
            );
            if let Err(e) = devices::set_volume(device, to) {
                forget_before(device, self.db_path);
                return refused(e);
            }
            // Known from now on, even if Iwaks does not close properly.
            remember_level(&mut lowered, self.db_path);
            next = Some(lowered);
        }

        let shape = shapes::load(self.db_path, device).filter(|_| self.is_another(device));
        let done = self
            .player
            .set_output_with(device, SoundMode::Original, shape.as_ref());
        match done {
            Ok(()) => {
                let other = self.lowered.take().filter(|l| l.device != device);
                put_back(other, self.db_path);
                *self.lowered = next;
                Ok(())
            }
            Err(OutputError::Unknown) => {
                // It may still happen, so the device stays low. What to put
                // back is stored.
                *self.lowered = None;
                Err(OutputError::Unknown)
            }
            Err(e) => {
                put_back(next, self.db_path);
                if self.player.snapshot().sound_mode == SoundMode::Adjusted {
                    put_back(self.lowered.take(), self.db_path);
                }
                Err(e)
            }
        }
    }
}

fn warn(what: &str, e: &str) {
    iwaks_log::line(iwaks_log::Level::Warn, &format!("{what}: {e}"));
}

fn remember_level(lowered: &mut Lowered, db_path: &Path) {
    // Gone with its device, if that was unplugged: the last one seen stays.
    if let Ok(facts) = devices::facts(&lowered.device) {
        save_level(lowered, facts.level.percent, db_path);
    }
}

fn save_level(lowered: &mut Lowered, percent: i64, db_path: &Path) {
    match store(db_path, &lowered.device, |d| d.level = Some(percent)) {
        Ok(()) => lowered.level = percent,
        Err(e) => warn("device volume not saved", &e),
    }
}

/// Stays stored when the device is not there, for when it comes back.
fn put_back(lowered: Option<Lowered>, db_path: &Path) {
    let Some(lowered) = lowered else { return };
    let volume = Volume::Percent(lowered.before);
    match devices::set_volume(&lowered.device, volume) {
        Ok(()) => forget_before(&lowered.device, db_path),
        Err(e) => warn("Windows volume not put back yet", &e),
    }
}

fn forget_before(device: &str, db_path: &Path) {
    if let Err(e) = store(db_path, device, |d| d.before = None) {
        warn("device volume not saved", &e);
    }
}

/// Bring back device and mode at launch, after the settings of the player and
/// before the last queue.
pub fn restore(output: &SoundOutput, player: &Player, db_path: &Path) {
    let device = read_setting(db_path, SETTING_AUDIO_DEVICE).unwrap_or_default();
    player.sync();
    let mut session = output.session(player, db_path);
    session.starting = true;
    if let Err(e) = session.use_device(&device) {
        warn("output device not restored", &e.to_string());
    }
}

fn live(state: &AppState) -> Result<std::sync::Arc<Player>, String> {
    player(state).ok_or_else(|| PLAYER_UNAVAILABLE.to_string())
}

fn chosen_device(state: &AppState) -> String {
    read_setting(&state.db_path, SETTING_AUDIO_DEVICE).unwrap_or_default()
}

/// Pick the output device; an empty `name` means "system default".
///
/// Stored first, applied second, like every audio setting: if saving fails,
/// the page and the session still agree.
#[tauri::command(async)]
pub fn set_audio_device(name: String, state: State<'_, AppState>) -> Result<(), String> {
    let save = || {
        open_lib(&state)?
            .set_setting(SETTING_AUDIO_DEVICE, &name)
            .map_err(|e| e.to_string())
    };
    let Some(p) = player(&state) else {
        return save();
    };
    let mut session = state.sound.session(&p, &state.db_path);
    save()?;
    let done = session.use_device(&name).map_err(|e| e.to_string());
    // A device seen for the first time takes over the sound in use.
    state.persist.touch();
    done
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginalPreview {
    /// What this is about; sent back when the user agrees.
    device: String,
    refusal: Option<Refusal>,
    bus: Bus,
    hardware_volume: bool,
    /// Rounded up; 0 when the device volume can make up for it.
    louder_db: i64,
}

/// What turning on Original would mean for the chosen device.
#[tauri::command(async)]
pub fn preview_original(state: State<'_, AppState>) -> Result<OriginalPreview, String> {
    let p = live(&state)?;
    let device = chosen_device(&state);
    let facts = devices::facts(&device).ok();
    Ok(OriginalPreview {
        refusal: refusal(&device, facts.as_ref()),
        bus: facts.map_or(Bus::Unknown, |f| f.bus),
        hardware_volume: facts.is_some_and(|f| f.level.hardware),
        louder_db: facts.map_or(0, |f| {
            let louder = match_level(taken_away(&p.snapshot()), &f).louder_db;
            louder.max(0.0).ceil() as i64
        }),
        device,
    })
}

/// Original or Adjusted for `device`, from now on. For Original it has to be the
/// chosen one still: the user agreed to a level on that device and no other.
#[tauri::command(async)]
pub fn set_sound_mode(
    mode: SoundMode,
    device: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let p = live(&state)?;
    let mut session = state.sound.session(&p, &state.db_path);
    if mode == SoundMode::Original && chosen_device(&state) != device {
        return Err("the output device was changed meanwhile".into());
    }
    let before = stored(&state.db_path, &device).mode;
    store(&state.db_path, &device, |d| d.mode = mode)?;
    let done = match mode {
        SoundMode::Original => session.original(&device, Start::Matched),
        SoundMode::Adjusted => session.adjusted(&device),
    };
    if done.is_err() && mode == SoundMode::Original {
        let _ = store(&state.db_path, &device, |d| d.mode = before);
    }
    done.map_err(|e| e.to_string())
}

/// The player, for a command that makes it play. When the output was lost, its
/// Windows volume may still be low from Original: put that back now, and not
/// after the user turned everything else up to make up for it.
pub fn ready_to_play(state: &AppState) -> Result<std::sync::Arc<Player>, String> {
    let p = live(state)?;
    let now = p.snapshot();
    if now.sound_mode == SoundMode::Adjusted && now.failure.is_some_and(|f| f.output) {
        state
            .sound
            .session(&p, &state.db_path)
            .heal(&now.audio_device);
    }
    Ok(p)
}

/// After the output was lost: use the device again. If that brings back
/// Original it waits for the user, otherwise the song goes on.
#[tauri::command(async)]
pub fn retry_output(state: State<'_, AppState>) -> Result<(), String> {
    let p = live(&state)?;
    let mut session = state.sound.session(&p, &state.db_path);
    let device = chosen_device(&state);
    if stored(&state.db_path, &device).mode != p.snapshot().sound_mode {
        session.use_device(&device).map_err(|e| e.to_string())?;
        if p.snapshot().sound_mode == SoundMode::Original {
            return Ok(());
        }
    } else if p.snapshot().sound_mode == SoundMode::Adjusted {
        // Now that it is back, and before the user turns it up.
        session.heal(&device);
    }
    if p.snapshot().stopped {
        p.toggle_play();
    }
    Ok(())
}

/// The device's own volume in percent, while Original is on. `null` when the
/// device has none.
#[tauri::command(async)]
pub fn get_device_volume(state: State<'_, AppState>) -> Result<Option<i64>, String> {
    let device = live(&state)?.snapshot().audio_device;
    let level = devices::facts(&device)?.level;
    // Remembered as it changes, also from outside: after unplugging the device
    // or a crash there is no other chance.
    if let Ok(mut lowered) = state.sound.0.try_lock() {
        if let Some(l) = lowered.as_mut() {
            if l.device == device && l.level != level.percent {
                save_level(l, level.percent, &state.db_path);
            }
        }
    }
    Ok(level.hardware.then_some(level.percent))
}

#[tauri::command(async)]
pub fn set_device_volume(
    percent: i64,
    device: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    // Only what Original lowered: anything else is not for Iwaks to change.
    let mut lowered = state.sound.0.lock().expect("sound output");
    let Some(l) = lowered.as_mut().filter(|l| l.device == device) else {
        return Err("only in Original".into());
    };
    devices::set_volume(&device, Volume::Percent(percent))?;
    save_level(l, percent, &state.db_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Level;
    use iwaks_player::shape::Compressor;
    use iwaks_player::Shape;

    fn facts(bus: Bus, hardware: bool, db: f64, min_db: f64) -> Facts {
        Facts {
            bus,
            level: Level {
                percent: 50,
                db,
                min_db,
                hardware,
                mixer_db: 0.0,
                muted: false,
            },
        }
    }

    fn state() -> PlayerState {
        PlayerState {
            volume: 50,
            replaygain: ReplayGainMode::Off,
            shape: Shape::default(),
            ..crate::persist::tests::state()
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn original_needs_a_named_wired_device() {
        let dac = facts(Bus::Usb, true, 0.0, -60.0);
        assert_eq!(refusal("", Some(&dac)), Some(Refusal::NoDevice));
        assert_eq!(refusal("x", None), Some(Refusal::NotConnected));
        let wireless = facts(Bus::Bluetooth, true, 0.0, -60.0);
        assert_eq!(refusal("x", Some(&wireless)), Some(Refusal::Bluetooth));
        let mut muted = dac;
        muted.level.muted = true;
        assert_eq!(refusal("x", Some(&muted)), Some(Refusal::Muted));
        for bus in [Bus::Usb, Bus::Other, Bus::Unknown] {
            assert_eq!(refusal("x", Some(&facts(bus, false, 0.0, -60.0))), None);
        }
    }

    #[test]
    fn the_device_is_lowered_by_what_iwaks_took_away() {
        let away = taken_away(&state());
        assert!(close(away, 18.06));
        let fits = match_level(away, &facts(Bus::Usb, true, -5.0, -65.0));
        assert!(close(fits.db.unwrap(), -23.06) && close(fits.louder_db, 0.0));
        let short = match_level(away, &facts(Bus::Usb, true, -5.0, -20.0));
        assert!(close(short.db.unwrap(), -20.0) && close(short.louder_db, 3.06));
    }

    #[test]
    fn without_hardware_volume_the_windows_volume_counts_too() {
        let m = match_level(taken_away(&state()), &facts(Bus::Usb, false, -10.0, -96.0));
        assert_eq!(m.db, None);
        assert!(close(m.louder_db, 28.06));
    }

    #[test]
    fn the_volume_mixer_counts() {
        for hardware in [true, false] {
            let mut quiet = facts(Bus::Usb, hardware, 0.0, -10.0);
            quiet.level.mixer_db = -20.0;
            let m = match_level(0.0, &quiet);
            let expected = if hardware { 10.0 } else { 20.0 };
            assert!(close(m.louder_db, expected), "{hardware}");
        }
        let mut silent = facts(Bus::Usb, false, 0.0, -10.0);
        silent.level.mixer_db = f64::NEG_INFINITY;
        assert_eq!(match_level(0.0, &silent).louder_db, 60.0);
    }

    #[test]
    fn the_volume_from_before_is_put_back_only_if_nobody_touched_it() {
        let left = DeviceSound {
            level: Some(15),
            before: Some(54),
            own_db: Some(-18.0),
            ..DeviceSound::default()
        };
        assert_eq!(left.left_behind(15, -18.0), Some(54));
        assert_eq!(left.left_behind(16, -30.0), Some(54), "rounding");
        assert_eq!(left.left_behind(30, -18.0), None, "changed by hand");
        assert_eq!(left.left_behind(15, 0.0), None, "Iwaks was turned up");
        assert_eq!(DeviceSound::default().left_behind(15, -18.0), None);
    }

    #[test]
    fn replaygain_preamp_and_lowered_bands_count() {
        let full = PlayerState {
            volume: 100,
            ..state()
        };
        assert_eq!(taken_away(&full), 0.0);
        let mut one_down = [0.0; 10];
        one_down[3] = -4.0;
        let shaped = PlayerState {
            replaygain: ReplayGainMode::Track,
            replaygain_db: -16.5,
            shape: Shape::from_ten_bands(-3.0, &one_down),
            ..full.clone()
        };
        assert!(close(taken_away(&shaped), 23.5));
        // What makes it louder in Adjusted does not count against that.
        let boosted = PlayerState {
            shape: Shape::from_ten_bands(5.0, &[]),
            ..full.clone()
        };
        assert_eq!(taken_away(&boosted), 0.0);
        assert_eq!(own_level(&boosted), 5.0);
        // A boost with headroom leaves the bands around it quieter.
        let roomy = PlayerState {
            shape: Shape {
                bass: 6.0,
                ..Shape::default()
            },
            ..full.clone()
        };
        assert!(close(own_level(&roomy), 0.0));
        assert!((taken_away(&roomy) - 6.0).abs() < 0.1);
        let squeezed = PlayerState {
            shape: Shape {
                compressor: Compressor {
                    on: true,
                    threshold: -20.0,
                    ratio: 2.0,
                    ..Compressor::default()
                },
                ..Shape::default()
            },
            ..full.clone()
        };
        assert!(close(taken_away(&squeezed), 10.0));
        // This song has no tag; the next one may be loud.
        let untagged = PlayerState {
            replaygain: ReplayGainMode::Track,
            ..full
        };
        assert_eq!(taken_away(&untagged), LOUD_SONG_DB);
        let silent = PlayerState {
            volume: 0,
            ..state()
        };
        assert_eq!(taken_away(&silent), 60.0, "a number, not infinity");
    }

    /// Every launch, whatever libmpv calls the system default.
    #[test]
    fn the_sound_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("iwaks-restart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("settings.db");
        let _ = std::fs::remove_file(&db);
        let start = || {
            let options = iwaks_player::Options {
                ao_null: true,
                audio_exclusive: false,
                audio_device: String::new(),
            };
            // Without libmpv there is nothing to test.
            let player = Player::start(&options, Box::new(|_| {})).ok()?;
            let unread = crate::persist::restore_settings(&player, &db);
            assert!(unread.is_none());
            restore(&SoundOutput::default(), &player, &db);
            player.sync();
            Some(player)
        };
        let lib = Library::open(&db.to_string_lossy()).unwrap();
        let old = crate::persist::settings_from(&PlayerState {
            shape: Shape::from_ten_bands(0.0, &[4.0; 10]),
            ..state()
        });
        lib.save_player_settings(&old).unwrap();
        let Some(player) = start() else { return };
        assert_eq!(
            player.snapshot().shape,
            Shape::from_ten_bands(0.0, &[4.0; 10]),
            "after the update from 1.5.0, as loud as it was"
        );
        player.shutdown();

        let mine = Shape {
            bass: 4.0,
            headroom: true,
            limiter: true,
            ..Shape::from_ten_bands(0.0, &[8.0; 10])
        };
        shapes::save(&lib, "auto", &mine, true).unwrap();
        for _ in 0..2 {
            let player = start().unwrap();
            assert_eq!(player.snapshot().shape, mine);
            player.shutdown();
        }

        // A device whose sound was never stored must not be louder.
        lib.set_setting(SETTING_AUDIO_DEVICE, "wasapi/{new}")
            .unwrap();
        let player = start().unwrap();
        assert!(player.snapshot().shape.headroom);
        player.shutdown();
    }

    #[test]
    fn a_device_is_adjusted_unless_the_user_said_otherwise() {
        let dir = std::env::temp_dir().join(format!("iwaks-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("settings.db");
        let _ = std::fs::remove_file(&db);
        let lib = Library::open(&db.to_string_lossy()).unwrap();
        lib.set_setting(crate::SETTING_AUDIO_EXCLUSIVE, "true")
            .unwrap();
        assert_eq!(stored(&db, "dac").mode, SoundMode::Adjusted, "exclusive");

        store(&db, "dac", |d| d.mode = SoundMode::Original).unwrap();
        store(&db, "dac", |d| d.level = Some(34)).unwrap();
        store(&db, "headset", |d| d.level = Some(5)).unwrap();
        assert_eq!(
            stored(&db, "dac"),
            DeviceSound {
                mode: SoundMode::Original,
                level: Some(34),
                before: None,
                own_db: None
            }
        );
        assert_eq!(stored(&db, "headset").mode, SoundMode::Adjusted);
        assert_eq!(stored(&db, "other"), DeviceSound::default());

        lib.set_setting(SETTING_SOUND_DEVICES, "{").unwrap();
        assert_eq!(stored(&db, "dac"), DeviceSound::default(), "damaged");
        store(&db, "dac", |d| d.mode = SoundMode::Original).unwrap();
        assert_eq!(stored(&db, "dac").mode, SoundMode::Original, "usable again");
    }
}
