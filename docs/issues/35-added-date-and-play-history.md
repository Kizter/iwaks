---
title: "Schema v5: added date and play history"
labels: ["enhancement", "priority:P1", "area:library"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The Home page (#38) shows "last played" and "recently added". Neither was
stored: there was no history at all, and "Newest first" used the file's modified
date, so retagging an old song moved it to the top.

## Outcome

- **`tracks.added_at`** is set when a track joins the library and never changes
  afterwards. One scan gives all its files the same time; those are then ordered
  by file date. "Newest first" now uses it. Rows from before v5 take their file
  date, capped at now.
- **`play_history`** logs one row per listen. Removing a track from the library
  removes its history.
- **A track counts as played after 10 seconds of listening**, or half its length
  if that is shorter. Elapsed time is measured, not position, because a restored
  session jumps straight to where it stopped.
- **Plays are written on their own thread**, so the playback thread never waits
  for the database.

## Upgrading

- Before migrating, an existing library is copied to `iwaks.db.v<N>.bak` beside
  it. If that copy cannot be made, the library is left alone and an error shown.
- The migration runs in one transaction: all of it applies, or none.

**0.3.0 cannot open a v5 library.** To go back: close Iwaks, delete `iwaks.db`
and any `iwaks.db-wal` / `iwaks.db-shm`, then rename `iwaks.db.v4.bak` to
`iwaks.db`. A dev build uses the same library as the installed app, so this
applies to trying one, too.

## Verification

- `crates/library/src/db.rs`: v1–v4 databases open with tracks, playlists,
  settings and search intact; the backup includes writes still in the WAL; a
  failed backup or a failed step leaves v4 untouched; concurrent opens.
- `crates/library/tests/history.rs`, `src-tauri/src/history.rs`: ordering,
  removed tracks, and what counts as a play.
- Migrated a copy of a real 0.3.0 library: same row counts, integrity check ok.

## Not in this item

- Commands and UI for the lists: #38.
- Tables for repos, extensions and downloads: with the features that use them.
  1.3.0 has not shipped, so each can still be its own schema step.
