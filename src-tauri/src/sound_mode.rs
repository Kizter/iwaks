//! Original or Adjusted, remembered for each output device (1.5.0).
//!
//! Original goes past the volume, equalizer and ReplayGain of Iwaks, so the
//! same song would suddenly be much louder. Where the device has a volume of
//! its own, that one is lowered by as much before the switch and put back
//! afterwards. Where it has none, the page tells the user how much louder it
//! can get. Either way playback is paused, see [`Player::set_output`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use iwaks_library::db::Library;
use iwaks_player::{volume_db, Player, PlayerState, ReplayGainMode, SoundMode};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::devices::{self, Bus, Facts, Volume};
use crate::{open_lib, player, read_setting, AppState, PLAYER_UNAVAILABLE, SETTING_AUDIO_DEVICE};

const SETTING_SOUND_DEVICES: &str = "sound.devices.v1";

/// 10 on the volume slider. Below that it is as good as silent.
const QUIETEST_DB: f64 = -60.0;
/// What ReplayGain commonly takes off a loud song, for when none is loaded.
const TYPICAL_REPLAYGAIN_DB: f64 = 10.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct DeviceSound {
    #[serde(default)]
    mode: SoundMode,
    /// The device volume last used in Original, in percent.
    #[serde(default)]
    level: Option<i64>,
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
}

fn refusal(device: &str, facts: Option<&Facts>) -> Option<Refusal> {
    if device.is_empty() {
        return Some(Refusal::NoDevice);
    }
    match facts {
        None => Some(Refusal::NotConnected),
        Some(facts) if facts.bus == Bus::Bluetooth => Some(Refusal::Bluetooth),
        Some(_) => None,
    }
}

/// How many dB Adjusted takes off the song at most. Everything that only makes
/// it louder is left out, so this is never too small.
fn taken_away(state: &PlayerState) -> f64 {
    let volume = -volume_db(state.volume).max(QUIETEST_DB);
    let replaygain = match state.replaygain {
        ReplayGainMode::Off => 0.0,
        _ if state.current.is_none() || state.stopped => TYPICAL_REPLAYGAIN_DB,
        _ => (-state.replaygain_db).max(0.0),
    };
    let preamp = (-state.eq_preamp).max(0.0);
    let bands = state.eq.iter().fold(0.0, |most: f64, g| most.max(-g));
    volume + replaygain + preamp + bands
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

/// What has to be put back when Original ends.
struct Lowered {
    device: String,
    percent: i64,
}

/// Only one switch at a time; holds the Windows volume from before Original.
#[derive(Default)]
pub struct SoundOutput(Mutex<Option<Lowered>>);

/// Where the device volume starts in Original.
enum Start {
    /// As loud as it is now.
    Matched,
    /// As the user left it on this device, or matched the first time.
    Remembered,
}

impl SoundOutput {
    fn switch(
        &self,
        player: &Player,
        db_path: &Path,
        device: &str,
        mode: SoundMode,
        start: Start,
    ) -> Result<(), String> {
        let mut lowered = self.0.lock().expect("sound output");
        remember_level(lowered.as_ref(), db_path);
        if mode == SoundMode::Adjusted {
            let done = player.set_output(device, mode);
            // Not before Iwaks is back at the user's own volume.
            if player.snapshot().sound_mode == SoundMode::Adjusted {
                put_back(lowered.take());
            }
            return done;
        }

        let facts = devices::facts(device)?;
        if let Some(why) = refusal(device, Some(&facts)) {
            return Err(format!("Original is not possible here ({why:?})"));
        }
        // Coming from Original on this same device, the volume from before is
        // the one that is already kept.
        let kept = lowered
            .as_ref()
            .filter(|l| l.device == device)
            .map(|l| l.percent);
        let remembered = match start {
            Start::Matched => None,
            Start::Remembered => stored(db_path, device).level,
        };
        let matched = match_level(taken_away(&player.snapshot()), &facts).db;
        let target = facts
            .level
            .hardware
            .then(|| match (remembered, kept) {
                (Some(percent), _) => Volume::Percent(percent),
                (None, Some(_)) => Volume::Percent(facts.level.percent),
                (None, None) => Volume::Db(matched.unwrap_or(facts.level.min_db)),
            });
        let louder = match target {
            Some(Volume::Percent(percent)) => percent > facts.level.percent,
            _ => false,
        };
        let set = |target: Option<Volume>| match target {
            Some(volume) => devices::set_volume(device, volume),
            None => Ok(()),
        };
        // Quieter before the switch, louder only once it is paused.
        if !louder {
            set(target)?;
        }
        let done = player.set_output(device, mode);
        if player.snapshot().sound_mode != SoundMode::Original {
            if facts.level.hardware {
                put_back(Some(Lowered {
                    device: device.to_string(),
                    percent: kept.unwrap_or(facts.level.percent),
                }));
            }
            if kept.is_none() {
                put_back(lowered.take());
            }
            *lowered = None;
            return done.and(Err("Original could not be turned on".into()));
        }
        if louder {
            set(target)?;
        }
        if kept.is_none() {
            // Left Original on another device.
            put_back(lowered.take());
            if facts.level.hardware {
                *lowered = Some(Lowered {
                    device: device.to_string(),
                    percent: facts.level.percent,
                });
            }
        }
        done
    }

    /// Iwaks closes: keep the level for next time, then put back what Windows
    /// had. Playback must have ended.
    pub fn close(&self, db_path: &Path) {
        let mut lowered = self.0.lock().expect("sound output");
        remember_level(lowered.as_ref(), db_path);
        put_back(lowered.take());
    }
}

fn warn(what: &str, e: &str) {
    iwaks_log::line(iwaks_log::Level::Warn, &format!("{what}: {e}"));
}

fn remember_level(lowered: Option<&Lowered>, db_path: &Path) {
    let Some(lowered) = lowered else { return };
    // Gone with its device, if that was unplugged: the old one stays.
    let Ok(facts) = devices::facts(&lowered.device) else {
        return;
    };
    let level = Some(facts.level.percent);
    if let Err(e) = store(db_path, &lowered.device, |d| d.level = level) {
        warn("device volume not saved", &e);
    }
}

fn put_back(lowered: Option<Lowered>) {
    let Some(lowered) = lowered else { return };
    let volume = Volume::Percent(lowered.percent);
    if let Err(e) = devices::set_volume(&lowered.device, volume) {
        warn("Windows volume not put back", &e);
    }
}

/// Bring back device and mode at launch, before the last queue is loaded.
pub fn restore(output: &SoundOutput, player: &Player, db_path: &Path) {
    let device = read_setting(db_path, SETTING_AUDIO_DEVICE).unwrap_or_default();
    let _ = use_device(output, player, db_path, &device);
}

/// Play on `device`, in the mode the user chose for it.
fn use_device(
    output: &SoundOutput,
    player: &Player,
    db_path: &Path,
    device: &str,
) -> Result<(), String> {
    let now = player.snapshot().sound_mode;
    if stored(db_path, device).mode == SoundMode::Original {
        let mode = SoundMode::Original;
        match output.switch(player, db_path, device, mode, Start::Remembered) {
            Ok(()) => return Ok(()),
            // Adjusted is never louder, so it is safe to go on with.
            Err(e) => warn("Original not available, using Adjusted", &e),
        }
        return output.switch(
            player,
            db_path,
            device,
            SoundMode::Adjusted,
            Start::Matched,
        );
    }
    if now == SoundMode::Original {
        let mode = SoundMode::Adjusted;
        return output.switch(player, db_path, device, mode, Start::Matched);
    }
    // Between two devices in Adjusted the music just goes on.
    player.set_audio_device(device);
    Ok(())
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
    open_lib(&state)?
        .set_setting(SETTING_AUDIO_DEVICE, &name)
        .map_err(|e| e.to_string())?;
    match player(&state) {
        Some(p) => use_device(&state.sound, &p, &state.db_path, &name),
        None => Ok(()),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginalPreview {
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
    })
}

/// Original or Adjusted for the chosen device, from now on.
#[tauri::command(async)]
pub fn set_sound_mode(mode: SoundMode, state: State<'_, AppState>) -> Result<(), String> {
    let p = live(&state)?;
    let device = chosen_device(&state);
    let before = stored(&state.db_path, &device).mode;
    store(&state.db_path, &device, |d| d.mode = mode)?;
    let done = state
        .sound
        .switch(&p, &state.db_path, &device, mode, Start::Matched);
    if done.is_err() && mode == SoundMode::Original {
        let _ = store(&state.db_path, &device, |d| d.mode = before);
    }
    done
}

/// After the output was lost: use the device again. If that brings back
/// Original it waits for the user, otherwise the song goes on.
#[tauri::command(async)]
pub fn retry_output(state: State<'_, AppState>) -> Result<(), String> {
    let p = live(&state)?;
    let device = chosen_device(&state);
    if stored(&state.db_path, &device).mode != p.snapshot().sound_mode {
        use_device(&state.sound, &p, &state.db_path, &device)?;
        if p.snapshot().sound_mode == SoundMode::Original {
            return Ok(());
        }
    }
    p.toggle_play();
    Ok(())
}

/// The device's own volume in percent, while Original is on. `null` when the
/// device has none.
#[tauri::command(async)]
pub fn get_device_volume(state: State<'_, AppState>) -> Result<Option<i64>, String> {
    let device = live(&state)?.snapshot().audio_device;
    let level = devices::facts(&device)?.level;
    Ok(level.hardware.then_some(level.percent))
}

#[tauri::command(async)]
pub fn set_device_volume(percent: i64, state: State<'_, AppState>) -> Result<(), String> {
    let now = live(&state)?.snapshot();
    // In Adjusted this would change the Windows volume of everything else.
    if now.sound_mode != SoundMode::Original {
        return Err("only in Original".into());
    }
    devices::set_volume(&now.audio_device, Volume::Percent(percent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Level;

    fn facts(bus: Bus, hardware: bool, db: f64, min_db: f64) -> Facts {
        Facts {
            bus,
            level: Level {
                percent: 50,
                db,
                min_db,
                hardware,
            },
        }
    }

    fn state() -> PlayerState {
        PlayerState {
            volume: 50,
            replaygain: ReplayGainMode::Off,
            eq_preamp: 0.0,
            eq: vec![0.0; 10],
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
    fn replaygain_preamp_and_lowered_bands_count() {
        let full = PlayerState {
            volume: 100,
            ..state()
        };
        assert_eq!(taken_away(&full), 0.0);
        let mut eq = vec![6.0; 10];
        eq[3] = -4.0;
        let shaped = PlayerState {
            replaygain: ReplayGainMode::Track,
            replaygain_db: -8.5,
            eq_preamp: -3.0,
            eq,
            ..full.clone()
        };
        assert!(close(taken_away(&shaped), 15.5));
        // What makes it louder in Adjusted does not count against that.
        let boosted = PlayerState {
            replaygain: ReplayGainMode::Track,
            replaygain_db: 4.0,
            eq_preamp: 5.0,
            ..full.clone()
        };
        assert_eq!(taken_away(&boosted), 0.0);
        let nothing_loaded = PlayerState {
            replaygain: ReplayGainMode::Track,
            current: None,
            ..full
        };
        assert_eq!(taken_away(&nothing_loaded), TYPICAL_REPLAYGAIN_DB);
        let silent = PlayerState {
            volume: 0,
            ..state()
        };
        assert_eq!(taken_away(&silent), 60.0, "a number, not infinity");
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
                level: Some(34)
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
