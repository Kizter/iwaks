---
title: "Queue and Sound panels in the player bar"
labels: ["enhancement", "priority:P1", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The player bar had about ten tools, wrapped onto a second row, and opened a
different popup for each. The queue replaced the page you were on
(`docs/design-v1.3.0.md` D23, D24, §4.3).

## Outcome

- **One panel at a time, above the bar**: Queue, Sound or Lyrics. The page
  behind it stays usable. The same button, the X or Escape closes it.
- **Queue** has reorder (drag or Alt+Up/Down), remove, reshuffle, save as
  playlist and clear. It opens on the playing track and reports errors in the
  panel. Saving no longer jumps to the new playlist.
- **Sound** groups speed, sleep timer, equalizer and ReplayGain. Its button is
  highlighted, and its tooltip says why, when any of the first three is active.
- **The bar is one row** down to the 900px minimum window, cover art included.
- **Motion** is a CSS transition along one path, so it can turn around halfway;
  with `prefers-reduced-motion` it only fades.

Where the old controls went: reshuffle (dice) is in Queue; speed is a choice of
six instead of a button that cycles; the format badge is no longer in queue rows.

Fixed on the way, both present in 0.3.0:

- The sleep timer menu fell back to "Off" right after a choice, because it kept
  its own copy of the state. It now shows what the player reports.
- The preamp slider was drawn vertically.

## Verification

- `src/App.test.tsx`: every queue and sound action reaches the player; errors;
  one panel at a time; Escape order with Now Playing and text fields; focus
  returns to the button.
- Rendered with a fake IPC layer at 900, 1000, 1161 and 1200px: one row, no
  overflow, panel inside the window; exit animation reversed halfway.

## Not verified here

- Dragging rows and hearing the changes in the real window.
