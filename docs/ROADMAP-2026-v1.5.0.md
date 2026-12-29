---
title: "Roadmap v1.5.0: Original and Adjusted sound modes"
labels: ["roadmap", "enhancement", "priority:P1"]
milestone: "v1.5.0"
status: "planned"
---

# Iwaks 1.5.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** For each output device the user chooses once between the untouched file (Original) and their own sound (Adjusted). Switching never makes the music jump in loudness, and "Bit-perfect" shows only when it is true.

**Architecture:** The player keeps what the user chose apart from what is applied. One pure function, `output_plan`, turns the choices and the mode into mpv settings, and one pump command applies them to every core. Device facts that mpv does not expose (bus, hardware volume) come from a new Windows module in `src-tauri`. The mode per device is stored under a new key.

**Tech Stack:** Rust, Tauri 2, libmpv 0.41, React, TypeScript, Vitest. New direct dependency of `src-tauri`: `windows` 0.61, already in `Cargo.lock` through Tauri.

**Spec:** `docs/brief-2026-v1.4-v1.7.md`, row 1.5.0.

## Global Constraints

- Original is offered only for a device chosen by name. Never for "System default" or Bluetooth.
- A device without a stored choice is Adjusted. An existing `audio.exclusive=true` is never turned into Original.
- Entering Original, starting Iwaks in Original, and changing to a device remembered as Original all leave playback paused.
- Iwaks never moves to another device by itself when a chosen device disappears.
- Speed, ReplayGain, equalizer and volume chosen in Adjusted are not changed or overwritten by Original.
- Volume is lowered before anything that can make the sound louder, and raised last.
- "Bit-perfect" appears only under the rules in Task 4. Otherwise the reason is shown.
- Settings of 1.4.0 keep their keys and formats. The library schema stays at v8.
- No network use. UI text is English and dialogs use `Dialog.tsx`. Layout is checked at 1072x715 CSS px, both themes.
- Tests that open a real device run only with `IWAKS_LIVE_AUDIO=1`, use a silent file, and need the user's agreement first.
- Work only in `C:\project-2\iwaks`. Do not touch `C:\project-2\iwaks-extensions`.

## Changed while building

- The device volume is read and set through Windows in `sound_mode.rs`, not through mpv's `ao-volume`. It also works before a song is loaded, so the player does not need to know about it.
- The output is opened again before a song of another format, not with `ao-reload` after it started: nothing is cut or interrupted.
- The order of the steps in Task 2 is fixed in the code of `apply_device_and_mode` and `SoundOutput::switch`, without a separate `transition` function.
- Found on the way: Iwaks always started the last song from its beginning, and a song chosen while paused stayed paused. Both are fixed.

- Only one Iwaks runs at a time. A second one used to put the Windows volume back while the first was in Original.
- The Windows volume from before Original is stored, and put back later if the device was unplugged or Iwaks crashed. Not if Iwaks was turned up meanwhile.
- When ReplayGain is on, at least 15 dB is counted for it, because the next song may be a loud one.

## Facts this plan rests on

| Fact | Source |
|---|---|
| In exclusive mode `ao-volume` sets the Windows volume of the device, and only when the device has hardware volume | `ao_wasapi.c`, `thread_control_exclusive` |
| Without hardware volume, exclusive mode also bypasses the Windows volume, so the jump is larger than Iwaks' own volume | same |
| A device chosen by ID that is gone gives an error; mpv does not fall back to another one | `wasapi_find_deviceID` |
| `gapless-audio=weak` keeps the old output when only the sample format changes, so a 24-bit song after a 16-bit one could be cut to 16 bit | mpv manual, `--gapless-audio` |
| mpv volume is cubic: `60 * log10(v / 100)` dB, so 50 is -18.1 dB | reviewer's test |
| The user's wireless headphones (dbE Kumo GS1X Pro, USB dongle or cable) accept only 16 bit/48 kHz in exclusive mode and have hardware volume | device probe, 2026-12-28 |
| The user's DAC has not been examined; it was not at hand | user, 2026-12-29 |

## Volume in Original

| Device | Slider | Entering Original |
|---|---|---|
| Hardware volume | Controls the device's own Windows volume | Iwaks lowers the device volume first, so loudness stays about the same. If the device cannot go low enough, the dialog shows the dB that remain. |
| No hardware volume | Locked at full, with "Set the volume on your DAC or amplifier" | The dialog shows about how many dB louder it can get. |

- The level used in Original is remembered per device. The Windows volume from before is put back on leaving Original, on changing device, and on exit.
- After a crash the Windows volume stays where Original left it. In Adjusted, Iwaks' own volume then applies on top, so the sound is never louder than it was in Original.
- A USB dongle cannot be told apart from a wired DAC. The dialog says so: "If this is a wireless dongle, the headphones may still compress the sound."

## Review Focus

1. Every path that can raise the level: mode switch, device change, launch, resume after unplugging, a failed exclusive open, exit (Tasks 2, 5, 6).
2. Closing Iwaks in Original must not store speed 1, ReplayGain off or volume 100 as the user's choice (Task 1).
3. A 24-bit song directly after a 16-bit one, and the reverse (Task 3).
4. The device disappears between the dialog and the confirmation (Task 6).
5. Iwaks is closed or crashes while the device volume is lowered (Task 6).

## Files

| File | Responsibility |
|---|---|
| `crates/player/src/output.rs` (new) | Modes, `output_plan`, loudness arithmetic, the bit-perfect verdict. Pure. |
| `crates/player/src/engine.rs`, `player/mod.rs` | Applying the plan, pausing, device volume, recovery |
| `src-tauri/src/devices.rs` (new) | Windows facts about a device |
| `src-tauri/src/sound_mode.rs` (new) | Stored mode per device, commands |
| `src-tauri/src/persist.rs` | Starting paused, restoring the device volume on exit |
| `src/SoundMode.tsx` (new), `SoundPanel.tsx`, `PlayerBar.tsx`, `NowPlaying.tsx`, `Settings.tsx` | UI |

---

### Task 1: Choices are kept apart from what is applied

**Files:** Create `crates/player/src/output.rs`. Modify `crates/player/src/lib.rs`, `player/mod.rs` (`SetSpeed`, `SetEq`, `SetReplayGain`, `SetAudioExclusive`, `maybe_prefetch`, `read_state`), `engine.rs`.

**Interfaces:** Produces:

```rust
pub enum SoundMode { Adjusted, Original }               // serde lowercase, default Adjusted
pub struct Choices { pub volume: i64, pub speed: f64, pub replaygain: ReplayGainMode,
    pub eq_chain: Option<String>, pub exclusive: bool }
pub struct OutputPlan { pub volume: i64, pub speed: f64, pub replaygain: ReplayGainMode,
    pub af: String, pub exclusive: bool, pub gapless: &'static str }
pub fn output_plan(choices: &Choices, mode: SoundMode) -> OutputPlan;
```

- [ ] **Step 1:** Create branch `feat/v1.5.0` from `main` and commit this plan: `docs: plan v1.5.0`.
- [ ] **Step 2: Failing tests.** In `output.rs`: `adjusted_applies_every_choice` (gapless stays `yes`); `original_applies_none_of_them` gives volume 100, speed 1.0, ReplayGain off, empty `af`, exclusive, gapless `weak`. In `player/tests.rs`: `original_does_not_change_the_users_choices`: with speed 1.25, album ReplayGain, an EQ curve and volume 40, switching to Original leaves all four in `snapshot()` unchanged, while mpv reports `speed=1` and `replaygain=no`; switching back applies them again.
- [ ] **Step 3:** Run `cargo test -p iwaks-player output`. Expected: compile error, module missing.
- [ ] **Step 4:** Implement. `read_state` takes speed and ReplayGain from the stored choices instead of from mpv. All setters store the choice, then call one `apply_output()`, which writes the plan to every live core. In Original, a changed choice is stored and has no audible effect.
- [ ] **Step 5:** Run `cargo test -p iwaks-player`. Expected: PASS, including the existing EQ and crossfade tests. Commit: `refactor(player): one place decides what is applied to the output`.

### Task 2: Switching modes, paused and in a safe order

**Files:** Modify `player/mod.rs`, `player/tests.rs`.

**Interfaces:** Produces `Cmd::SetOutput { device, mode, device_volume: Option<i64> }` and `Player::set_output(&self, device: &str, mode: SoundMode, device_volume: Option<i64>)`. `PlayerState` gains `sound_mode: SoundMode` and `device_volume: Option<i64>`; `None` means the level cannot be changed from Iwaks.

- [ ] **Step 1: Failing tests:**
  - `switching_modes_pauses_first`: a playing song is paused after `set_output(.., Original, ..)` and after switching back, at the same position.
  - `original_ends_a_running_crossfade`: one core remains and nothing is prefetched afterwards.
  - `the_steps_that_make_it_louder_come_last`: `transition(from, to)` in `output.rs` returns the ordered steps. Into Original: pause, lower the device volume, exclusive on, filters off, Iwaks volume to 100. Out of it: pause, Iwaks volume down, filters on, exclusive off, and only then the previous device volume.
  - `a_refused_switch_stays_paused`: an mpv error leaves playback paused, reports the failure, and leaves the reported mode at what is applied.
  - `play_after_a_pause_and_a_new_song_works`: choosing a song while paused in Original starts it, because that is the user pressing play.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. In Original, `SetVolume` writes `ao-volume` when hardware volume exists and is otherwise ignored; `user_volume` stays the Adjusted level. Mute stays mpv's own.
- [ ] **Step 4:** Tests PASS. Commit: `feat(player): Original and Adjusted output modes`.

### Task 3: Every song is sent in its own format

**Files:** Modify `player/mod.rs` (`FileLoaded`), `player/tests.rs`.

- [ ] **Step 1: Failing tests** with generated WAV files and `ao=null`: `the_output_follows_the_sample_rate` (44.1 kHz then 96 kHz in Original); `the_output_follows_the_bit_depth` (16 then 24 bit gives an `s32` output, and back); `the_same_format_keeps_the_output_open` (no reload between equal songs, so albums stay gapless); `adjusted_keeps_the_output_open` as in 1.4.0.
- [ ] **Step 2:** Run them. Expected: the bit depth test FAILS even with `weak`.
- [ ] **Step 3:** Implement: when a song starts in Original and `audio-params/format` needs more or fewer bits than `audio-out-params/format`, send `ao-reload` once for that song. If the device still gives fewer bits, keep it; Task 4 reports it.
- [ ] **Step 4:** Tests PASS. Commit: `fix(player): Original follows sample rate and bit depth`.

### Task 4: An honest verdict

**Files:** Modify `output.rs`, `player/mod.rs`.

**Interfaces:** Produces `PlayerState::signal: Option<Signal>`:

```rust
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Signal {
    BitPerfect { rate: u32, bits: u32 },
    Converted { rate: u32, bits: u32, channels: u32 }, // what the device gets
    Lossy,        // sent without effects, but the file itself is compressed
    Unconfirmed,  // mpv did not report enough to be sure
}
pub fn verdict(file: &FileFormat, input: &AudioParams, output: &AudioParams) -> Signal;
```

- [ ] **Step 1: Failing tests:** `cd_quality_to_a_matching_device_is_bit_perfect`; `twenty_four_bits_in_a_32_bit_output_is_bit_perfect`; `another_rate_is_converted` (44.1 kHz to 16 bit/48 kHz); `fewer_bits_is_converted`; `mono_played_as_stereo_is_converted`; `mp3_and_aac_are_never_bit_perfect`; `float_files_and_32_bit_integers_are_unconfirmed`, because the device may use only 24 of the 32 bits; `missing_values_are_unconfirmed`; `m4a_counts_as_lossless_only_as_alac`, using mpv's codec name and not the file extension.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. `signal` is `None` in Adjusted, while muted, and when nothing is loaded.
- [ ] **Step 4:** Tests PASS. Commit: `feat(player): say whether the file reaches the device unchanged`.

### Task 5: A lost or busy device

**Files:** Modify `player/mod.rs` (`on_failure`, `TogglePlay`), `player/tests.rs`.

**Interfaces:** `PlayFailure` gains `position: f64`.

- [ ] **Step 1: Failing tests:** `an_output_failure_keeps_the_place`: after `ERROR_AUDIO_OUTPUT` at 42 s, playback is stopped, the queue has not advanced, and pressing play loads the same song at 42 s; `an_output_failure_never_changes_the_device`; `a_song_that_cannot_be_read_still_moves_on`, as before.
- [ ] **Step 2:** Run them. Expected: the first FAILS, because play starts from the beginning.
- [ ] **Step 3:** Implement. This applies to both modes.
- [ ] **Step 4:** Tests PASS. Commit: `fix(player): keep the place when the output device disappears`.

### Task 6: Device facts, stored modes and commands

**Files:** Create `src-tauri/src/devices.rs`, `src-tauri/src/sound_mode.rs`. Modify `src-tauri/Cargo.toml`, `lib.rs` (`startup_options`, `set_audio_device`, exit), `persist.rs` (`restore_session`).

**Interfaces:**

```rust
pub enum Bus { Usb, Bluetooth, Other, Unknown }
pub struct DeviceFacts { pub bus: Bus, pub hardware_volume: Option<VolumeRange>, pub level: Option<VolumeLevel> }
pub struct VolumeRange { pub min_db: f32, pub max_db: f32 }
pub struct VolumeLevel { pub percent: i64, pub db: f32 }
pub fn facts(mpv_name: &str) -> Result<DeviceFacts, String>;   // read only, own COM thread

// Setting "sound.devices.v1": { "<mpv device name>": { "mode": "original", "level": 34 } }
```

Commands: `preview_original() -> OriginalPreview { available, reason, bus, hardware_volume, louder_db }`, `set_sound_mode(mode)`, `player_set_device_volume(percent)`. TypeScript: `previewOriginal`, `setSoundMode`, `setDeviceVolume`.

- [ ] **Step 1: Failing tests:**
  - `original_needs_a_named_device`: "System default" and Bluetooth are refused with their reason; an unknown bus is allowed and says so.
  - `the_bus_comes_from_the_enumerator`: `USB` is Usb; `BTHENUM`, `BTHHFENUM` and `BTHLEDEVICE` are Bluetooth; anything else is Other.
  - `matching_lowers_the_device_by_what_iwaks_took_away`: Iwaks at 50 (-18.1 dB) and the device at -5 dB gives -23.1 dB and `louder_db` 0; with a minimum of -20 dB it gives -20 dB and 3.1.
  - `without_hardware_volume_the_windows_volume_counts_too`: Iwaks -18.1 dB and Windows -10 dB gives 28.1.
  - `replaygain_preamp_and_lowered_bands_count`: these are added as the worst case, so the number is never too small.
  - `an_unknown_device_is_adjusted`; `an_old_exclusive_setting_is_not_original`; `a_damaged_setting_is_adjusted_everywhere`.
  - `a_restored_session_in_original_starts_paused`, at the stored position; in Adjusted it plays as before.
  - `the_level_is_not_stored_as_the_users_volume`.
- [ ] **Step 2:** Run `cargo test -p iwaks sound_mode devices`. Expected: FAIL.
- [ ] **Step 3:** Implement. `set_sound_mode` reads the facts again right before switching and refuses if the device changed since the preview. `set_audio_device` looks up the stored mode and uses `set_output`. The previous Windows volume is kept in memory and put back on leaving, device change and exit. A choice is stored first and applied second, as the other audio settings do.
- [ ] **Step 4:** Run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS. Commit: `feat: remember Original or Adjusted for each device`.

### Task 7: Interface

**Files:** Create `src/SoundMode.tsx`, `src/SoundMode.test.tsx`. Modify `SoundPanel.tsx`, `PlayerBar.tsx`, `NowPlaying.tsx`, `Settings.tsx`, `api.ts`, `types.ts`, `App.css`, test mocks.

- [ ] **Step 1: Failing tests:**
  - The Sound panel starts with "Original" and "Adjusted" as a segmented control and one line under it: "Sends the file to your device unchanged." or "Volume and effects work."
  - For "System default": "Choose your DAC in Settings to use Original." For Bluetooth: "Bluetooth always changes the sound, so Original is not available."
  - Choosing Original opens "Play the original sound?" with the estimate, "Other apps are silent while Iwaks uses this device.", and for USB the wireless note. Buttons: "Cancel" and "Switch, paused". Cancel changes nothing.
  - In Original, speed, equalizer and ReplayGain are disabled with "Not used in Original. Your settings are kept." The sleep timer keeps working. `soundSummary` does not list them.
  - The volume slider in both `PlayerBar` and `NowPlaying` controls the device level, or is disabled with its explanation.
  - The verdict reads "Bit-perfect · 24-bit/96 kHz", "Converted to 16-bit/48 kHz", "Compressed file, sent without effects" or "Could not confirm the output format".
  - A failed output shows "Your device is not available. Playback is paused." with "Try again" and, in Original, "Use Adjusted".
  - Settings hides nothing: "Exclusive mode" is disabled in Original with "Original always uses exclusive mode." The crossfade note says it waits while Original is on.
- [ ] **Step 2:** Run `npx vitest run src/SoundMode.test.tsx`. Expected: FAIL.
- [ ] **Step 3:** Implement. Controls work with the keyboard; the verdict is not announced on every song.
- [ ] **Step 4:** Run `npm test`, `npx tsc --noEmit` and `npm run build`. Expected: PASS. Commit: `feat: choose between Original and Adjusted sound`.

### Task 8: Real-app check, documents and installer

- [ ] **Step 1:** Update `README.md` and `docs/design.md` (§4.2). Set the version to 1.5.0.
- [ ] **Step 2:** Full checks: `cargo fmt --all -- --check`, clippy, `cargo test --workspace`, `npm test`, `npx tsc --noEmit`.
- [ ] **Step 3:** Real-app check with the test profile at 1072x715 in both themes: disabled controls, the dialog, both explanations, and settings unchanged after closing in Original.
- [ ] **Step 4:** With the user's agreement, silent files on Realtek (44.1/48/96/192 kHz, 16 and 24 bit) and on the Kumo (expected: "Converted to 16-bit/48 kHz"). Check that the Windows volume is back afterwards, also after closing Iwaks in Original.
- [ ] **Step 5:** Fresh whole-branch review. Fix what it finds and repeat Step 2.
- [ ] **Step 6:** Build the installer and give the user its path and SHA256.
- [ ] **Step 7: User test, required before release.**
  - Kumo by dongle and by cable: Adjusted works as before, and the mode is remembered.
  - DAC with IEMs, once it is at hand: start with the IEMs out of the ears, then check the estimate, the slider, the verdict for 44.1 kHz and 24-bit songs, unplugging during a song, and restarting Iwaks.
  - If the DAC is still away, the user decides whether to wait. A release without this test says so in its notes.
- [ ] **Step 8:** After the user confirms: PR, green CI, merge commit, tag `v1.5.0`, release notes, check SHA256.
