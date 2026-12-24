---
title: "Home page: last played, recently added, playlists"
labels: ["enhancement", "priority:P1", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

A start page (`docs/design-v1.3.0.md` §4.1) built on the added date and play
history from #35. Iwaks now opens on it.

## Outcome

- **Last played** is the main element, with the five tracks before it beside it.
  If that track is already loaded, the button resumes or pauses it instead of
  starting over; otherwise the listed tracks become the queue.
- **Recently added** shows up to 12 albums, one card each, by their newest track.
  Opening one clears any search or filter left on in the Library, which could
  otherwise hide it.
- **Playlists** shows up to 12. A section with nothing in it is left out.
- **An empty library** gets *Add music folder*, with scan progress and errors on
  the same page.
- The page updates while it is open: the backend sends `history-changed` after
  each stored play.

New commands: `get_recently_played` and `get_recently_added`.

## Verification

- `src/App.test.tsx`: opening page, play and pause, live update, album and
  playlist links, missing sections, empty library, failed load.
- `crates/library/tests/history.rs`, `src-tauri/src/history.rs`: list order; the
  signal is sent only after a play is stored.
- Rendered with a fake IPC layer at 900x600 dark and 1200x800 light.

## Not verified here

- The list filling up from real playback in the real window.
