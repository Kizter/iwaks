---
title: "Roadmap v1.7.0: compact and square mini player"
labels: ["roadmap", "enhancement", "priority:P1"]
milestone: "v1.7.0"
status: "implemented, not released yet"
---

# Iwaks 1.7.0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** The mini player comes in two shapes, compact and square, with volume, lyrics and queue in both. It opens where and how the user left it.

**Architecture:** One window, as today. Rust owns its size, place and shape: pure functions in `src-tauri/src/mini.rs` compute the rectangle, thin commands apply it. The page asks for a shape or an open panel and never sets a size itself. The page is split into a frame, two layouts and shared controls. `SeekBar`, `VolumeSlider`, `LyricsPanel` and `QueueList` are the ones of the main window.

**Tech Stack:** Tauri 2, Rust, React, TypeScript, Vitest. No new dependency.

**Spec:** `docs/brief-2026-v1.4-v1.7.md`, row 1.7.0, and the user's two reference pictures.

## Global Constraints

- Nothing the mini player can do today is lost: seek, previous, play, next, shuffle, choosing a playlist or the queue, dragging from anywhere, always on top, following the theme.
- In Original the volume slider controls the device, as in the main window. The mini player never makes anything louder by opening, closing or changing shape.
- Text on the cover has a contrast of at least 4.5:1 on any picture, in both themes.
- Every control has a name and works with the keyboard. With reduced motion nothing scrolls by itself.
- The window is never outside the visible screens, also after a monitor was removed or the scale changed.
- The badge shows the real format of the file. No Dolby Atmos.
- Online lyrics keep their rule: a lookup only when the user turned it on and lyrics are on screen.
- The Kami palette and fonts stay. UI text is English.
- New setting `mini.window.v1`. Existing settings and the library schema (v8) stay as they are.
- Work only in `C:\project-2\iwaks`.

## The two shapes

Sizes are in CSS px. The user's screen has 1707x960 of them.

| | Compact | Square |
|---|---|---|
| Size | 520x132, width from 420 to 760 | 340x340, from 280 to 600, always square |
| Cover | small, on the left | fills the window |
| Song | title, and "artist - album" that scrolls when it is too long; format badge | the same, on the lower part, over a blurred copy of the cover |
| Time | elapsed, seek bar, remaining as a negative number | the same |
| Buttons | volume, options, previous, play, next, lyrics, queue | the same |
| Window buttons | square shape, open Iwaks, minimize, close | compact shape, open Iwaks, minimize, close; shown on hover or keyboard focus |
| Lyrics, queue, playlists | the window grows to 460 high while one is open, upwards when there is no room below | they cover the picture inside the window; its size stays |

**Options** holds shuffle, repeat and "Choose what to play".

## Decisions

| Topic | Decision |
|---|---|
| First start | Compact, at the lower right of the screen with the main window |
| Remembered | Shape, place, and the size of each shape. Not whether a panel was open |
| Changing shape | The corner nearest to the edge of the screen stays where it is, so the window does not wander |
| Open Iwaks | Brings the main window back and closes the mini player |
| Minimize | The mini player goes to the taskbar. For that it gets its own entry there, which it does not have today |
| Close | Closes the mini player. Music goes on, as today |
| Automatic opening | As today: it appears when the main window is minimized and goes away when that comes back |
| Volume | A button that opens a slider and mutes with a second press on its icon |
| Queue | Click to play, remove, and reorder. Saving and clearing stay in the main window |
| Shortcuts | Space, left and right arrow, Shift with the arrows as in the main window; Escape closes an open panel first and does not close the window |
| Blur | A small blurred copy of the cover that does not change while the song plays, instead of a live blur of what is behind |

## Review Focus

1. Window placement: scale 168%, two monitors with different scales, a monitor that is gone, taskbar at any side, growing and shrinking several times without drifting (Tasks 1, 2).
2. Creating, closing and resizing the window from the wrong thread or during the minimize transition freezes the app (`sync_mini` in `lib.rs` describes it) (Task 2).
3. Original: the mini player's volume must reach only the device that Original lowered (Task 3).
4. Two windows showing lyrics of the same song: one lookup, not two (Task 4).
5. Contrast on white, black and busy covers (Task 5).

## Task 1: Where the window goes

**Files:** modify `src-tauri/src/mini.rs`

- [x] Failing tests: default place; clamping on one and two screens, with different scales and with a negative origin; a missing screen; growing down and up and back to exactly the same rectangle; changing shape at each corner; damaged or missing setting; sizes out of range
- [x] `Shape`, `Stored` (serde, with defaults) and `place(stored, shape, panel_open, screens) -> Rect`
- [x] Commit

## Task 2: The window follows

**Files:** modify `src-tauri/src/lib.rs`, `mini.rs`, `capabilities/mini.json`

- [x] Commands `set_mini_shape`, `set_mini_panel`, `mini_opens_above`, `mini_rescaled`, `open_main`. The first shape is in the address of the page
- [x] Moves and resizes by the user are stored 250 ms after the last one and once the mouse is released, but not those Iwaks made itself. With an open panel the place of the player counts
- [x] Square stays square: the size snaps when the user lets go
- [x] Created hidden with the background of the theme and shown at its place, so nothing flashes white or jumps
- [x] Remove `core:window:allow-set-size` from the page's rights
- [x] Commit

## Task 3: Compact

**Files:** create `src/mini/` (`MiniPlayer.tsx`, `controls.tsx`, `Marquee.tsx`) with tests; modify `src/SeekBar.tsx`, `src/main.tsx`, `src/App.css`; delete `src/MiniPlayer.tsx`

- [x] Failing tests: every control of today's test, remaining time, volume in both sound modes, repeat, shortcuts, Escape order, nothing loaded, an action that fails is reported
- [x] `SeekBar` can show the remaining time; the main window keeps the length
- [x] `Marquee` moves only when the text is too long and motion is allowed, and waits while paused
- [x] Commit

## Task 4: Lyrics, queue and playlists

**Files:** create `src/mini/Sources.tsx`; modify `src-tauri/src/lyrics.rs`, `src/QueueList.tsx` if needed

- [x] Failing tests: one panel at a time; opening asks for the panel size and closing gives it back; two requests for one song at the same moment take turns, so the second finds what was saved
- [x] The panels use `LyricsPanel`, `QueueList` and today's playlist picker
- [x] Commit

## Task 5: Square

**Files:** modify `src/mini/mini.css`, `src/App.css`

- [x] Failing tests: the same controls as compact, window buttons reachable by keyboard, a song without a cover
- [x] Contrast measured on screenshots with a white, a black and a busy cover, both themes
- [x] Commit

## Task 6: Release preparation

- [x] Version 1.7.0, README with a picture of both shapes, `docs/design.md`
- [x] Clippy, all Rust and UI tests, `tsc`
- [x] The real app at 168%: both shapes, both themes, all four corners, panels, minimize and restore, automatic opening, restart, keyboard only, Original with a silent file
- [x] CPU use with the mini player open and music playing, written down here: no difference that can be told from the noise. Median of five times 10 s in a debug build, all processes, in % of one core: text at rest 5.9, scrolling 5.8. Not compared with 1.6.0
- [x] Independent review of the whole branch with the Review Focus above; fix what it finds
- [ ] Local installer for the user. Release only after the user agrees.

## Not in this release

Equalizer controls in the mini player, transparency, snapping to other windows, and word-by-word lyrics. Problems the user finds in 1.6.0 (DAC, switching to Bluetooth) are fixed in 1.6.1, before or beside this.
