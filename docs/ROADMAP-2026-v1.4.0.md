---
title: "Roadmap v1.4.0: online lyrics, song details, output fixes"
labels: ["roadmap", "enhancement", "priority:P1"]
milestone: "v1.4.0"
status: "done"
---

# Iwaks 1.4.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Lyrics show up for songs that carry none, the Now playing panel shows song and file details, and the bugs found in 1.3.4 that do not depend on the new sound modes are gone.

**Architecture:** The LRCLIB client is a module of `iwaks-cover`, so still only two crates use the network. `src-tauri/src/lyrics.rs` decides the order (file, saved, online) and returns one tagged answer that `LyricsPanel` renders. Downloaded lyrics live in their own SQLite file, `lyrics.db`; the library schema stays at v8.

**Tech Stack:** Rust, Tauri 2, libmpv, lofty 0.22, rusqlite, ureq 3, React, TypeScript, Vitest. New dependency: `encoding_rs` in `iwaks-tags`, for Shift-JIS.

**Spec:** `concepts_brief.md`. Task 1 moves it to `docs/brief-2026-v1.4-v1.7.md`. Only its 1.4.0 row is in scope.

## Global Constraints

- "Online lyrics" is off by default. While it is off, no request goes to LRCLIB, not even a manual search.
- Sent to LRCLIB: title, artist and duration, or the text typed into a manual search. Never a path, a file name or an album.
- `User-Agent: Iwaks/<version> (https://github.com/Kizter/iwaks)`. No email address.
- One LRCLIB request at a time, at least 300 ms apart. `Retry-After` is obeyed.
- Only `iwaks-cover` and `iwaks-extensions` touch the network.
- Music files are never changed by lyrics features.
- Iwaks 1.3.4 must still open the library afterwards: no library schema change, no change to stored settings formats.
- A failure is never shown or saved as "not found".
- UI text is English and dialogs use `Dialog.tsx`. Layout is checked at 1072x715 CSS px, both themes.
- Work only in `C:\project-2\iwaks`. Do not touch `C:\project-2\iwaks-extensions`.
- Cargo check, clippy and test need `$env:TAURI_CONFIG='{"bundle":{"resources":null}}'`.

## Review Focus

1. The song changes while a lookup runs: the late answer must not replace the new song's lyrics (Task 9).
2. "Online lyrics" is turned off while a lookup runs: its answer is neither shown nor saved (Task 7).
3. A cover shares its title and length with the original: a different artist is not accepted automatically (Task 5).
4. The song is longer than 60 minutes, which LRCLIB rejects: no request, and manual search is offered (Task 7).
5. `lyrics.db` is damaged or locked: lyrics from files still show, and online lookup works without saving (Task 7).

## Files

| File | Responsibility |
|---|---|
| `crates/player/src/engine.rs`, `player/mod.rs` | Output device for every core; refreshing a queued track |
| `crates/tags/src/lyrics.rs` | Local lyrics, encodings, LRC parsing |
| `crates/tags/src/details.rs` (new) | Composer and release date |
| `crates/cover/src/net.rs`, `lyrics.rs` (new) | LRCLIB requests and matching |
| `crates/library/src/lyrics_cache.rs` (new) | `lyrics.db` |
| `src-tauri/src/lyrics.rs` (new), `mini.rs` (new) | Lookup order and commands; when the mini player opens and closes |
| `src/LyricsPanel.tsx`, `LyricsSearch.tsx` (new), `SongDetails.tsx` (new), `Settings.tsx` | UI |

---

### Task 1: The output device applies to every playback core

**Files:** Modify `crates/player/src/engine.rs`, `crates/player/src/player/mod.rs:1074`. Test: `engine.rs`, `player/tests.rs`.

**Interfaces:** Produces `Engine::set_audio_device(&mut self, name: &str)` and `Engine::audio_device(&self) -> &str`.

- [x] **Step 1:** Create branch `feat/v1.4.0` from `main`. Move the brief with `Move-Item concepts_brief.md docs/brief-2026-v1.4-v1.7.md`. Commit it with this plan: `docs: plan v1.4.0`.
- [x] **Step 2: Failing tests.** In `engine.rs`:

```rust
#[test]
fn a_new_output_device_is_used_by_later_cores() {
    let mut engine = Engine::empty();
    engine.set_audio_device("wasapi/{dac}");
    assert_eq!(engine.audio_device(), "wasapi/{dac}");
    engine.set_audio_device("");
    assert_eq!(engine.audio_device(), "", "empty is the system default");
}
```

In `player/tests.rs`, `a_prefetched_core_follows_a_device_change`: with crossfade on and a track prefetched (setup as in `a_prefetched_core_is_given_the_current_eq`), call `set_audio_device("null/test")` and assert that the idle core's `audio-device` property becomes `null/test`.
- [x] **Step 3:** Run `cargo test -p iwaks-player device`. Expected: compile error, `set_audio_device` not found on `Engine`.
- [x] **Step 4:** Implement. `Cmd::SetAudioDevice` follows `Cmd::SetAudioExclusive`: on success set the idle core too and update the engine options; if mpv refuses, leave the options unchanged and log it.
- [x] **Step 5:** Run `cargo test -p iwaks-player`. Expected: PASS. Commit: `fix(player): crossfade follows a changed output device`.

### Task 2: Resizing the main window leaves a manually opened mini player alone

**Files:** Create `src-tauri/src/mini.rs`. Modify `src-tauri/src/lib.rs` (`sync_mini`, `toggle_mini_player`).

**Interfaces:** Produces `enum MiniAction { Open, Close, Keep }` and `fn next(minimized: bool, open: bool, automatic: bool) -> MiniAction`.

- [x] **Step 1: Failing test:**

```rust
#[test]
fn only_an_automatic_mini_player_closes_by_itself() {
    assert_eq!(next(true, false, false), MiniAction::Open);
    assert_eq!(next(true, true, false), MiniAction::Keep);
    assert_eq!(next(false, true, true), MiniAction::Close);
    assert_eq!(next(false, true, false), MiniAction::Keep, "opened by hand");
    assert_eq!(next(false, false, false), MiniAction::Keep);
}
```

- [x] **Step 2:** Run `cargo test -p iwaks mini` (use the package name in `src-tauri/Cargo.toml` if it differs). Expected: FAIL.
- [x] **Step 3:** Implement. An `AtomicBool` in `AppState`, `mini_automatic`, is set only when `sync_mini` opens the window and cleared by `toggle_mini_player` and on close.
- [x] **Step 4:** Tests PASS. Commit: `fix: resizing the window no longer closes the mini player`.

### Task 3: Local lyrics that exist are read, or reported as unreadable

**Files:** Modify `crates/tags/src/lyrics.rs`, `crates/tags/Cargo.toml`, `Cargo.toml`.

**Interfaces:** Produces `pub fn from_text(synced: Option<&str>, plain: Option<&str>) -> Option<Lyrics>`. `read_lyrics` keeps its signature. `Err` now means "something is there but could not be read, and nothing else was found".

- [x] **Step 1: Failing tests:**
  - `a_shift_jis_sidecar_is_read`: bytes of `[00:01.00]夜に駆ける` in Shift-JIS give one timed line with that text.
  - `utf8_bom_and_utf16_sidecars_are_read`: the same line in UTF-8 with BOM, UTF-16LE and UTF-16BE with BOM.
  - `a_sidecar_is_used_when_the_tags_are_unreadable`: garbage bytes as `a.flac` plus a valid `a.lrc` give `Ok(Some(_))`.
  - `unreadable_tags_alone_are_an_error`: the same garbage without a sidecar gives `Err`.
  - `timestamps_that_are_not_numbers_are_ignored`: `[nan:01]x`, `[inf:01]x` and `[00:inf]x` give no timed lines.
  - Change `parses_timestamps_and_applies_offset` and `offset_can_be_negative_and_clamps_at_zero` to the usual LRC meaning, where a positive offset shows lines **earlier**: `[offset:500]` with `[00:12.00]` gives 11.5; `[offset:-300]` with `[00:10.00]` gives 10.3; `[offset:300]` with `[00:00.20]` clamps to 0.
- [x] **Step 2:** Run `cargo test -p iwaks-tags lyrics`. Expected: the new and changed tests FAIL.
- [x] **Step 3:** Implement. Decode order: BOM, strict UTF-8, strict Shift-JIS through `encoding_rs`, otherwise an error. Read the sidecar and the tags independently. Cap a sidecar at 1 MB and lyrics at 5,000 lines.
- [x] **Step 4:** Tests PASS. Commit: `fix(tags): read Japanese .lrc files and follow the LRC offset rule`.

### Task 4: Edited tags reach the player, and the panel shows song details

**Files:** Create `crates/tags/src/details.rs`, `src/SongDetails.tsx`, `src/SongDetails.test.tsx`. Modify `crates/player/src/player/mod.rs`, `src-tauri/src/lib.rs` (`write_tags`, new command), `src/api.ts`, `src/types.ts`, `src/NowPanel.tsx`, `src/Shell.tsx`, `src/App.tsx`, `src/App.css`.

**Interfaces:**
- `Player::refresh_track(&self, track: &Track) -> bool` replaces every queued track with the same path and pushes `Cmd::Refresh`. Playback, order and position stay as they are.
- `iwaks_tags::details::{SongDetails { composer: Option<String>, release_date: Option<String> }, read_details(path: &Path) -> Result<SongDetails, TagError>}`, serialized camelCase.
- Command `get_song_details(path: String) -> Result<SongDetails, String>`, async. TypeScript: `getSongDetails(path)`.
- `NowPanel` gains `onEdit: (track: Track) => void`. `Shell` gains `onEditTrack` and `edits: number` (App's `refreshKey`), which is added to the `queue` string so upcoming songs reload too.

- [x] **Step 1: Failing Rust tests:**
  - `refreshing_a_track_changes_every_copy_in_the_queue`: a queue `[a, b, a]` with `b` current; refreshing `a` with a new title changes both copies and keeps the current index.
  - `refreshing_an_unknown_path_changes_nothing` returns `false`.
  - `reads_composer_and_full_date` from a FLAC with `COMPOSER=Ayase` and `DATE=2019-12-15`.
  - `a_year_stays_a_year`: `DATE=2019` gives `Some("2019")`.
  - `a_time_after_the_date_is_dropped`: `2019-12-15T07:00:00Z` gives `2019-12-15`.
  - `an_unusable_date_is_none`: `soon` gives `None`.
- [x] **Step 2:** Run `cargo test -p iwaks-player refreshing` and `cargo test -p iwaks-tags details`. Expected: FAIL.
- [x] **Step 3:** Implement. Date order: release date, recording date, year. `write_tags` calls `refresh_track` after the library row is saved.
- [x] **Step 4: Failing UI tests** in `SongDetails.test.tsx`:
  - Title, artist, album, release date, genre, composer, format, bitrate, sample rate, bit depth, size and location show for a full track.
  - Empty fields have no row, and "Unknown" never appears.
  - If `getSongDetails` rejects, the other fields still show together with "Composer and release date could not be read."
  - "Edit tags" calls `onEdit` with the track.
  - An answer for the previous song is ignored after the track changes.
- [x] **Step 5:** Implement `SongDetails({ track, onEdit })` as two native `<details>` groups, "Song details" and "File details", both closed at first so the queue stays visible. The location wraps. When the release date is missing, `track.year` is used.
- [x] **Step 6:** Run `npm test` and `npx tsc --noEmit`. Expected: PASS. Commit: `feat: song and file details in the Now playing panel`.

### Task 5: LRCLIB client

**Files:** Create `crates/cover/src/lyrics.rs`. Modify `crates/cover/src/net.rs`, `crates/cover/src/lib.rs`.

**Interfaces:** Produces, in `iwaks_cover::lyrics`:

```rust
pub struct LyricsQuery<'a> { pub title: &'a str, pub artist: &'a str, pub duration_secs: u32 }
#[derive(Serialize, Deserialize)] #[serde(rename_all = "camelCase")]
pub struct LyricsHit { pub id: i64, pub title: String, pub artist: String, pub album: String,
    pub duration: f64, pub instrumental: bool, pub synced: Option<String>, pub plain: Option<String> }
pub enum LyricsError { Busy { seconds: u64 }, Unavailable(String), Malformed }
pub fn find(query: &LyricsQuery<'_>) -> Result<Option<LyricsHit>, LyricsError>;
pub fn search(text: &str) -> Result<Vec<LyricsHit>, LyricsError>;
```

- [x] **Step 1: Failing tests**, with the fetch injected as in `lookup_with`:
  - `the_request_carries_only_title_artist_and_duration`: the URL is `https://lrclib.net/api/get?track_name=...&artist_name=...&duration=259`, percent-encoded, with no `album_name`.
  - `status_404_is_a_miss` gives `Ok(None)`.
  - `status_429_and_503_say_how_long_to_wait`: `Retry-After: 7` gives `Busy { seconds: 7 }`; a missing or unreadable header gives 60.
  - `other_statuses_are_failures`: 400, 401 and 500 give `Unavailable`.
  - `a_cover_by_another_artist_is_not_accepted`: a hit by `YOASOBI` for artist `Ado` gives `Ok(None)`.
  - `a_different_version_is_not_accepted`: title `Hello (Live)` for `Hello`, or a duration 3 s off, gives `Ok(None)`.
  - `one_of_several_artists_is_enough`: artist `jon-YAKITORY feat. Ado` accepts `jon-YAKITORY`.
  - `empty_text_is_no_lyrics`: blank synced and plain text on a non-instrumental hit gives `Ok(None)`.
  - `no_request_is_sent_before_the_wait_is_over`: after a `Busy` answer, the next call returns `Busy` without fetching.
- [x] **Step 2:** Run `cargo test -p iwaks-cover lyrics`. Expected: FAIL.
- [x] **Step 3:** Implement. Reuse `itunes::artist_matches` and `itunes::encode_query`. Titles are compared case-insensitively with whitespace collapsed; text in brackets is kept, so `normalize` is not used. The new `net::get_response(url, user_agent) -> Result<Response { status, retry_after, body }, CoverError>` is HTTPS only, allows 3 redirects, has the 5 s timeout and caps the body at 2 MB. A process-wide mutex serializes requests, 300 ms apart. Add up to 30% to the wait after `Retry-After`. Log status and duration, never titles.
- [x] **Step 4:** Tests PASS. Add an `#[ignore]` live test that looks up "夜に駆ける" by YOASOBI, 259 s, and run it once with `cargo test -p iwaks-cover lyrics -- --ignored`. Commit: `feat(cover): LRCLIB lyrics client`.

### Task 6: Saved lyrics

**Files:** Create `crates/library/src/lyrics_cache.rs`. Modify `crates/library/src/lib.rs`.

**Interfaces:** Produces:

```rust
pub struct SavedLyrics { pub synced: Option<String>, pub plain: Option<String>, pub instrumental: bool }
pub enum Saved { Lyrics(SavedLyrics), Missing }
impl LyricsCache {
    pub fn open(path: &Path) -> Result<Self, LibraryError>;
    pub fn get(&self, track_path: &str, key: &str) -> Result<Option<Saved>, LibraryError>;
    pub fn store(&self, key: &str, saved: &Saved) -> Result<(), LibraryError>;
    pub fn pick(&self, track_path: &str, lyrics: &SavedLyrics) -> Result<(), LibraryError>;
    pub fn clear(&self) -> Result<(), LibraryError>;
}
```

- [x] **Step 1: Failing tests:** `a_pick_wins_over_an_automatic_result`; `a_miss_expires_after_seven_days`; `found_lyrics_do_not_expire`; `the_oldest_automatic_results_go_first` (limit 5,000 rows, picks never removed); `clear_removes_picks_and_results`; `a_blank_key_is_not_stored`; `a_damaged_file_is_an_error_and_is_not_deleted`.
- [x] **Step 2:** Run `cargo test -p iwaks-library lyrics_cache`. Expected: FAIL.
- [x] **Step 3:** Implement with two tables, `results` (by key) and `picks` (by track path), and `PRAGMA user_version = 1`.
- [x] **Step 4:** Tests PASS. Commit: `feat(library): lyrics cache in its own file`.

### Task 7: Lookup order and commands

**Files:** Create `src-tauri/src/lyrics.rs`. Modify `src-tauri/src/lib.rs` (replace `get_lyrics`, register commands, `AppState`).

**Interfaces:** Consumes Tasks 3, 5 and 6. Produces:

```rust
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LyricsAnswer {
    Found { lyrics: Lyrics, source: Source }, // Source: "file" | "saved" | "online"
    Instrumental, NotFound,
    Off,        // nothing local, and the setting is off
    NeedsTags,  // the title or artist tag is empty
    TooLong,    // over 3600 s
    FileError, Offline,
    Busy { seconds: u64 },
}
```

Async commands: `get_lyrics(path) -> LyricsAnswer`, `search_lyrics(text) -> Result<Vec<LyricsHit>, String>`, `pick_lyrics(path, hit: LyricsHit) -> Result<LyricsAnswer, String>`, `get_online_lyrics() -> bool`, `set_online_lyrics(enabled: bool)`, `clear_saved_lyrics()`. Setting key: `lyrics.online`; absent means off.

- [x] **Step 1: Failing tests** for `resolve(...)`, with provider, cache and flag injected:
  - `the_users_own_lyrics_come_first`: the provider is never called.
  - `saved_lyrics_show_while_the_setting_is_off`.
  - `off_never_asks`: gives `Off` with zero provider calls.
  - `a_file_name_is_never_sent`: an empty title tag gives `NeedsTags` with zero calls; so does an empty artist.
  - `an_unreadable_file_is_not_looked_up`: gives `FileError` with zero calls.
  - `songs_over_an_hour_are_not_looked_up`: gives `TooLong` with zero calls.
  - `a_file_without_a_readable_length_is_not_looked_up`: gives `FileError` with zero calls.
  - `turning_it_off_during_a_lookup_discards_the_answer`: gives `Off`, and nothing is stored.
  - `failures_are_not_remembered`: `Unavailable`, `Malformed` and `Busy` store nothing; a real miss stores `Missing`.
  - `a_broken_cache_does_not_stop_lyrics`: the provider's answer is returned.
  - `search_is_refused_while_off`: an error with zero calls.
- [x] **Step 2:** Run `cargo test -p iwaks lyrics`. Expected: FAIL.
- [x] **Step 3:** Implement. Title and artist come from `iwaks_tags::read::read_metadata`, not from `Track.title`, which may be the file name. The cache key is title, artist and whole seconds, lowercased and joined by U+001F. `lyrics.db` sits beside `iwaks.db`. Blocking work runs in `spawn_blocking`. Search text is trimmed and limited to 200 characters; a picked hit is limited to 1 MB.
- [x] **Step 4:** Run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS. Commit: `feat: look up missing lyrics online when allowed`.

### Task 8: Settings

**Files:** Modify `src/Settings.tsx`, `src/api.ts`. Test: `src/Settings.test.tsx`.

**Interfaces:** Consumes Task 7's commands as `getOnlineLyrics`, `setOnlineLyrics`, `clearSavedLyrics`.

- [x] **Step 1: Failing tests:** the switch starts off; turning it on calls `setOnlineLyrics(true)`; a failed save returns it to its old position and shows the error; "Clear" asks through `Dialog` before calling `clearSavedLyrics`; the words "Bit-perfect" no longer appear.
- [x] **Step 2:** Run `npx vitest run src/Settings.test.tsx`. Expected: FAIL.
- [x] **Step 3:** Implement a "Lyrics" group with this copy:
  - **Online lyrics:** "Looks for lyrics on LRCLIB when a song has none of its own. Iwaks sends the title, artist and length of the song, or what you type into a lyrics search. LRCLIB also sees your IP address. Your music files are not changed."
  - **Downloaded lyrics**, button "Clear": "Removes saved lyrics and the ones you picked. Lyrics in your music files stay."
  - **Exclusive mode**, new note: "Gives Iwaks the device to itself, so other apps are silent. The equalizer, ReplayGain and volume still change the sound. Turning this off hands the device back straight away."
- [x] **Step 4:** Tests PASS. Commit: `feat: online lyrics setting, and an accurate exclusive mode note`.

### Task 9: Lyrics panel

**Files:** Modify `src/LyricsPanel.tsx`, `src/api.ts`, `src/types.ts`, `src/App.css`, `src/App.test.tsx` (mock). Create `src/LyricsSearch.tsx`, `src/LyricsPanel.test.tsx`.

**Interfaces:** Consumes `LyricsAnswer` as a TypeScript union on `kind`. `LyricsSearch({ track, onPicked, onClose })` uses `Dialog`. `LyricsPanel` takes `track: Track | null` instead of `path`; update `NowPlaying.tsx:178` and `PlayerBar.tsx:301`.

- [x] **Step 1: Failing tests**, one per state with its exact text and action:

| State | Text | Action |
|---|---|---|
| loading | Looking for lyrics… | |
| `off` | No lyrics in this file. Iwaks can look online, which sends the title, artist and length to LRCLIB. | Turn on online lyrics |
| `notFound` | No lyrics found for this song. | Search by hand |
| `needsTags` | This file has no title or artist tag, so Iwaks can't look it up. | Search by hand |
| `tooLong` | This is too long to look up automatically. | Search by hand |
| `instrumental` | This song is instrumental. | Search by hand |
| `offline` | LRCLIB could not be reached. | Try again |
| `busy` | LRCLIB is busy. Try again in 7 seconds. | Try again, enabled when the wait is over |
| `fileError` | The lyrics in this file could not be read. | Search by hand |

  Also:
  - `needsTags`, `tooLong` and `fileError` offer "Turn on online lyrics" instead of the search while the setting is off.
  - `found` from `saved` or `online` shows "Lyrics from LRCLIB" with "Wrong lyrics?", which opens the search; `file` shows neither.
  - A late answer for the previous song is ignored.
  - A rejected call shows an error with "Try again" and never stays on loading.
  - Search starts with the title and artist tags, sends only on submit, lists title, artist, album, length and "Synced" or "Text only", and picking shows the lyrics at once.
  - A pick whose length differs from the song by more than 2 s shows as plain text, because its timing would be wrong.
- [x] **Step 2:** Run `npx vitest run src/LyricsPanel.test.tsx`. Expected: FAIL.
- [x] **Step 3:** Implement. A lookup runs only while the panel is mounted and visible. State changes are announced with `role="status"`; lyric lines are not. For `needsTags` the search box starts empty, so a file name is not sent by accident. The length rule for picks is applied in `pick_lyrics` (Task 7's file), with a Rust test `a_pick_of_another_length_is_saved_without_timing`.
- [x] **Step 4:** Run `npm test`, `npx tsc --noEmit` and `npm run build`. Expected: PASS. Commit: `feat: lyrics search and clear lyrics states`.

### Task 10: Documents, real-app check and local installer

**Files:** Modify `README.md` (features, Privacy), `docs/design.md` (A3 and the network crate rule), version in `Cargo.toml`, `package.json`, `src-tauri/tauri.conf.json` and lock files.

- [x] **Step 1:** README Privacy: Iwaks makes no internet connection until a repo is added or Discord covers or online lyrics are turned on. List what LRCLIB receives. `docs/design.md`: `iwaks-cover` also does lyrics, and `lyrics.db` is disposable. Set the version to 1.4.0.
- [x] **Step 2:** Run the full checks: `cargo fmt --all -- --check`, clippy, `cargo test --workspace`, `npm test`, `npx tsc --noEmit`.
- [x] **Step 3:** Real-app check with the test profile `com.iwaks.test133` and real mouse events, using an empty library and the demo library, at 1072x715 in both themes:
  - Setting off: opening lyrics makes no connection to `lrclib.net`, checked in the log and with `Get-NetTCPConnection` for the app's process.
  - Setting on: a tagged Japanese and English demo song get lyrics; the second view comes from the cache; the search and "Wrong lyrics?" work.
  - A manually opened mini player survives resizing the main window.
  - Editing a tag updates the panel at once.
  - 1.3.4 opens the same test library afterwards. **Not run:** only checked that the schema version is still 8.
- [x] **Step 4:** Fresh whole-branch review. Fix what it finds and repeat Step 2.
- [x] **Step 5:** Build with `npm run tauri build -- --bundles nsis` and give the user the installer path and SHA256.
- [x] **Step 6: User test, required before release.** The user approved the release without reporting single results, so the switch between real devices is not confirmed here. On the user's PC: lyrics for several Japanese and English songs, including Ado covers; after switching from DAC to wireless with crossfade on, the next songs stay on the wireless headphones. The user turns online lyrics on, so their titles are sent only by their own choice.
- [x] **Step 7:** After the user confirms: PR, green CI, merge commit, tag `v1.4.0`, release notes, check SHA256.
