---
title: "Mini player: new style, progress bar, title kept while paused"
labels: ["enhancement", "priority:P1", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The mini player had no progress, and its title turned into "Iwaks" whenever
playback was paused (`docs/design-v1.3.0.md` §4.3).

## Outcome

- **Seek bar with elapsed time and length.** It is the player bar's own, moved to
  `SeekBar.tsx` and used by both windows: dragging sends one seek, on release,
  and does not move the window.
- **The title stays while paused.** "Iwaks" shows only when nothing is loaded.
- **New layout**: title in the display face, transport centred, shuffle and the
  playlist picker at the edges. A thin border marks the frameless window's edge.
- The picker button is now an icon. Its text named the last playlist chosen in
  this window only, so it was wrong as soon as the main window played something
  else. The list still marks that choice.

Window size (320x160, minimum 280x145), always-on-top and dragging are unchanged.

## Verification

- `src/MiniPlayer.test.tsx`: title while paused, empty state, one seek per drag,
  window dragging, and every button.
- Rendered with a fake IPC layer at 320x160 in both themes, 280x145 and 500x300.

## Not verified here

- The real always-on-top window.
