---
title: "Settings grouped into Appearance, Audio and Library"
labels: ["enhancement", "priority:P2", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

Settings was five cards in the order they had been built, starting with Discord
(`docs/design-v1.3.0.md` §4.1).

## Outcome

- **Appearance**: theme.
- **Audio**: output device, exclusive mode, crossfade, fade length.
- **Library**: scan a folder (new here, with progress on the page) and album art
  on Discord.
- **Help**: log file and keyboard shortcuts. Not in the design's list, but both
  needed a place.
- Explanations are shorter; what each option costs is still stated.
- The page keeps its scroll position, like the others.

Fixed on the way:

- Every error appeared under Discord, whichever setting had failed. It now shows
  in that setting's own group, and goes away on the next change.
- A switch that was off could hardly be seen in the dark theme.
- The fade slider used the browser's blue.

*Downloads* joins as a group together with the download manager.

## Verification

- `src/Settings.test.tsx`: every setting in its group, saving, a failed save,
  scanning, and the device picker tests from #33.
- Rendered with a fake IPC layer at 900 and 1200px wide, in both themes.

## Not verified here

- Switching devices and exclusive mode in the real window.
