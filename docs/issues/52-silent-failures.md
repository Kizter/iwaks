---
title: "Failures that nobody was told about"
labels: ["bug", "priority:P1", "area:library", "area:player", "area:downloads"]
milestone: "v1.3.0"
status: "done"
---

## Summary

A review before the release looked for errors that Iwaks swallowed. Eight could
lose data or leave the app stuck, and are fixed here.

## Outcome

- **Equalizer presets**: saving is off until the stored presets were read. Before,
  one failed read followed by one save erased all of them.
- **Settings**: when they cannot be read at startup, only what the user changes is
  written. Before, the defaults replaced everything. Failed writes are logged.
- **Library list**: "Try again" now shows what it loaded, and a search that fails
  says so.
- **Tags**: every kind of file is written as a copy that then takes the place of
  the original. A file in use is still written in place, but the original is put
  back when that fails, or kept as `<file>.original-1` when even that fails.
- **Playback**: a song that cannot be played is named in a banner and in the log.
  Playback stops after one failed round, at most 20 songs in a row, or at once
  when the audio output is the problem. Before, repeat went round forever.
- **`.m3u` import**: a failed import leaves no half-filled playlist, and a message
  counts the songs that are not in the library.
- **Scan**: a crash in the scan ends it with an error, not with "Scanning…"
  until the next start.
- **Downloads**: a result the database refuses no longer blocks a place in the
  queue, and a song that is saved but not in the library is not downloaded twice.

## Limits to know about

- That a saved song is still missing in the library is only remembered until Iwaks
  is closed. After that, scanning the folder adds it.
- The other findings of the review are less serious and wait for v1.3.1.

## Verification

- A test for every item, in Rust or in the interface.
- In the built app: tags edited while the song kept playing, two broken songs with
  the banner, and damaged settings that stayed as they were until a change.
