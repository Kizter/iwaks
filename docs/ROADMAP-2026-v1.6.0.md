---
title: "Roadmap v1.6.0: equalizer, tone, dynamics and preset import"
labels: ["roadmap", "enhancement", "priority:P1"]
milestone: "v1.6.0"
status: "implemented, not released yet"
---

# Iwaks 1.6.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In Adjusted the user shapes the sound with 5, 10, 15 or 31 bands, bass, treble, balance, a limiter and a compressor, or imports a headphone preset. Nothing gets louder by surprise, and an equalizer set in 1.5.0 sounds the same.

**Architecture:** One value, `Shape`, holds everything the user chose. Pure functions in `crates/player/src/shape.rs` turn it into the filter chain, the live commands and the frequency response. The response gives the automatic headroom and the volume match for Original. The chain is rebuilt only when its structure changes; moving a slider sends commands to the running filters.

**Tech Stack:** Rust, Tauri 2, libmpv 0.41 with its FFmpeg filters, React, TypeScript, Vitest. No new dependency.

**Spec:** `docs/brief-2026-v1.4-v1.7.md`, row 1.6.0.

## Global Constraints

- Original stays untouched: no filter, and every control here is disabled there.
- A 10-band equalizer, preamp and saved presets from 1.5.0 give the same curve within 0.1 dB.
- Limiter, compressor, bass, treble and balance are off or at 0 until the user changes them.
- `player.settings` and `player.eq_presets` keep their format, so 1.5.0 can still open the library. New data goes under new keys. The library schema stays at v8.
- A preset file is run as written or refused with a line number and a reason. It is never applied in part.
- No network use. Presets for headphones are not downloaded; the user picks a file.
- UI text is English, dialogs use `Dialog.tsx`, layout is checked at 1072x715 CSS px in both themes, and every control works with the keyboard.
- Tests render to a file or `ao=null`. Real devices only with the user's agreement.
- Work only in `C:\project-2\iwaks`.

## Facts this plan rests on

Measured on 2026-12-29 with the libmpv that Iwaks ships, rendered to a file.

| Fact | Consequence |
|---|---|
| `equalizer`, `lowshelf`, `highshelf`, `volume`, `stereotools`, `acompressor` and `alimiter` all exist and take commands while playing | No other filter library is needed |
| A command reaches a filter only through its full name, for example `equalizer@b1` | Every filter gets a name |
| Changing a band by up to 6 dB at once leaves no click. Changing preamp or balance at once does | Preamp and balance move in small steps |
| Noise a change makes above a 200 Hz tone: steady -85 dB, 12 dB on a band or the bass in steps -84 dB, on the treble -70 dB, on the preamp -39 dB in steps and -23 dB at once | Preamp steps are as small as those of the volume slider |
| A seek or a new song builds the chain from its text again, and what commands changed is lost | The text is renewed before a seek and a song, and values are sent again on every tick |
| A command to a chain that FFmpeg refused gives an error | Iwaks notices it and says so |
| On a 16-bit song the present chain strays up to 1.4 dB from its curve in a very quiet test signal. With `aformat=sample_fmts=dblp` first, 0.005 dB | The chain starts with `aformat` |
| All bands at 0 change the sound by less than 1e-11 | Unused bands may stay in the chain |
| All bands at +6 dB add up to +8.8 dB (5 bands) and +10.3 dB (31 bands) | Headroom comes from the whole curve, not from the highest slider |
| **Bug in 1.5.0:** a 32 kHz song is silent when the 16 kHz band is used. At 22.05 kHz the whole equalizer is dropped without a word | Filters at or above 0.49 of the sample rate are left out |
| `alimiter` with `level=false` leaves quiet sound alone and holds a loud one at its limit | Used that way |
| `acompressor` with threshold -18 dB and ratio 4 turns -6 dB into -14.5 dB and leaves -30 dB alone | No makeup gain: it only makes things quieter |
| 31 bands with compressor and limiter process 60 s of 192 kHz in about 1.3 s | Speed is no concern |

## Decisions

| Topic | Decision |
|---|---|
| Bands | 5: 60, 230, 910, 3600, 14000 Hz. 10: as in 1.5.0. 15 and 31: ISO, 2/3 and 1/3 octave. Range ±12 dB in steps of 0.5. Each count keeps its own curve. |
| Tone | Bass: low shelf at 105 Hz. Treble: high shelf at 8 kHz. Both Q 0.7, ±12 dB. |
| Balance | Lowers the other side, never raises one. Only for stereo songs, because the filter would fold surround into stereo. |
| Order | bands or imported filters, bass, treble, preamp and headroom, compressor, balance, limiter |
| Automatic headroom | Lowers the sound by what the whole curve, preamp included, would go above 0 dB. A preset that already leaves room is not lowered. |
| Headroom after updating | Off when an equalizer from 1.5.0 is in use, so it sounds the same. On otherwise. |
| Compressor | Threshold -60 to 0 dB, ratio 1 to 20, attack 1 to 200 ms, release 20 to 2000 ms. Starts at -18 dB, 3, 20 ms, 250 ms. |
| Limiter | One switch, limit at -0.2 dB |
| Built-in presets | One table for 10 bands, as today. Other counts read it along the frequency axis. |
| Imported preset | Replaces the bands while it is chosen. Bass, treble and the rest still work. The bands are kept. |
| Per device | Each output device remembers its own sound, like the mode in 1.5.0. A device seen for the first time starts with the sound in use. |

### What an import accepts

| Accepted | Refused, with the reason |
|---|---|
| `Preamp:` (several are added up) | `GraphicEQ`, `Convolution`, `Include`, `Channel`, `Device`, `Stage`, `Copy`, `Delay`, `If`, `Eval` |
| `Filter: ON PK`, `PEQ`, `Modal` with Q or `BW Oct` | Shelves without Q, or with a slope in dB |
| `LSC` and `HSC` with Q | `NO`, `BP`, `AP`, `LP`, `HP`, `IIR` |
| `OFF` filters, comments and empty lines (skipped) | Any other line; more than 64 filters; files above 64 KB; values outside ±30 dB, 10 to 24000 Hz, Q 0.1 to 20 |

AutoEq's "Parametric EQ" files use only what is accepted here; Task 4 checks this with real ones.

## Review Focus

1. Every path where the sound gets louder: headroom turned off, a preset or import chosen, a device change, limiter or compressor turned off, a filter left out for a low sample rate (Tasks 1, 3, 5).
2. The volume match and `own_level` of Original after the equalizer moved to `Shape` (Task 3).
3. Settings that can't be read or were written by a newer Iwaks must not be replaced by defaults (Task 5).
4. A chain that libmpv refuses without an error (Task 2).
5. Crossfade: the song that fades in has the same sound, also when a slider moves during the fade (Task 2).

## Task 1: `Shape` and its response

**Files:** create `crates/player/src/shape.rs`; modify `crates/player/src/lib.rs`

- [ ] Failing tests: the 10-band chain of 1.5.0 gives the same curve; each band count; shelves; filters at or above 0.49 of the rate are left out; NaN and out-of-range values are clamped; headroom for all bands at +6, for a curve with only cuts, and for an import that already leaves room
- [ ] `Shape`, `Compressor`, `Curve` (`Bands` or `Imported`), with serde defaults
- [ ] `response_db(&Shape, rate) -> (lowest, highest)` from the filter formulas, sampled from 20 Hz to 20 kHz and at every filter frequency
- [ ] `chain(&Shape, rate, channels) -> Option<String>` and `commands(&old, &new) -> Option<Vec<Command>>`, `None` when the structure differs
- [ ] A test that renders noise through libmpv and compares it with `response_db`, within 0.1 dB
- [ ] Commit

## Task 2: Apply it while playing

**Files:** modify `crates/player/src/output.rs`, `player/mod.rs`, `engine.rs`, `player/tests.rs`

- [ ] Failing tests: a slider sends commands and does not rebuild; another band count rebuilds; both cores of a crossfade follow; Original clears everything and Adjusted brings it back; a 32 kHz song plays with every preset
- [ ] `Cmd::SetShape` replaces `Cmd::SetEq`; the chain is made for the rate and channels of each song before it loads
- [ ] Preamp, headroom and balance move in steps of at most 0.5 dB
- [ ] A rebuild while music plays happens behind a short fade out and in
- [ ] After a rebuild, read the chain back and look for errors in libmpv's log; if it was refused, play without it and tell the user
- [ ] Measure clicks for slider, preamp, balance and rebuild against steady playback; write the numbers down here
- [ ] Commit

## Task 3: Volume protection knows the new sound

**Files:** modify `src-tauri/src/sound_mode.rs`

- [ ] Failing tests: `taken_away` and `own_level` for cuts, boosts, headroom, imports and compressor
- [ ] Use `response_db` in both; count the strongest reduction the compressor can make
- [ ] Repeat the 1.5.0 device tests that compare the level before and after Original
- [ ] Commit

## Task 4: Preset import

**Files:** create `crates/player/src/eq_import.rs`; modify `src-tauri/src/lib.rs`

- [ ] Failing tests: AutoEq files, every accepted and refused line above, UTF-8 with BOM, UTF-16, CRLF, decimal comma, an empty file, a file of 1 MB
- [ ] `parse(&[u8]) -> Result<Imported, ImportError>` with the line number and reason
- [ ] Command `import_eq_preset`: opens the file dialog from Rust, so the page never names a path; the preset is named after the file and saved
- [ ] Commit

## Task 5: Storage

**Files:** modify `crates/library/src/persist.rs`, `src-tauri/src/persist.rs`, `src-tauri/src/sound_mode.rs`

- [ ] Failing tests: first start after 1.5.0 with a flat and with a used equalizer; old presets appear; unreadable data is kept; the 10-band curve is still written for 1.5.0
- [ ] `sound.shapes.v1` (per device) and `sound.presets.v1`
- [ ] Choosing a device applies its shape before anything plays on it
- [ ] Commit

## Task 6: Interface

**Files:** create `src/Equalizer.tsx`, `src/Dynamics.tsx` with tests; modify `src/SoundPanel.tsx`, `src/eq.ts`, `src/api.ts`, `src/types.ts`, `src/App.css`

- [ ] Failing tests for each point below
- [ ] In the panel: preset, 5 or 10 bands, bass, treble, balance. 15 and 31 bands open in a wide dialog.
- [ ] Under "More": preamp, automatic headroom with the dB it takes, limiter, compressor
- [ ] An imported preset shows its name, its filters as a list and its preamp, with "Back to bands"
- [ ] Turning headroom off says how many dB louder it gets
- [ ] Save, rename and delete presets of every kind; double-click or Delete puts a slider back to 0
- [ ] Screenshots at 1072x715 in both themes, keyboard only, and with an empty library
- [ ] Commit

## Task 7: Release preparation

- [ ] Version 1.6.0 everywhere; README and `docs/design.md`
- [ ] Clippy, all Rust and UI tests, `tsc`
- [ ] The real app: update from a 1.5.0 profile, and open that profile with 1.5.0 again
- [ ] Independent review of the whole branch with the Review Focus above; fix what it finds
- [ ] Local installer for the user. Release only after the user agrees.

## Not in this release

Convolution and `GraphicEQ` files, separate curves for left and right, a headphone preset catalogue, and a button to compare with and without effects: that one would jump in loudness.
