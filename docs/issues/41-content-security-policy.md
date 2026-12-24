---
title: "Enable a Content Security Policy"
labels: ["enhancement", "priority:P1", "area:security"]
milestone: "v1.3.0"
status: "done"
---

## Summary

`tauri.conf.json` had `"csp": null`. Repo and extension text will soon be shown
in the window, so nothing in it may run as code or reach the network
(`docs/design-v1.3.0.md` §7).

## Outcome

- **Everything is refused unless listed**: scripts, styles and fonts from the app
  itself, images from the app or `data:` (cover art), and connections to the
  app's own IPC only. No `unsafe-inline`, no remote host.
- The theme script in `index.html` still runs; Tauri adds its hash at build time.
- **Fonts are never inlined.** Vite had turned the five smallest into `data:`
  URLs, which the policy would have blocked (`assetsInlineLimit: 0`).

Found while testing, present in 0.3.0 too:

- **The mini player button could freeze the whole app.** It created a window from
  a synchronous command, which deadlocks on Windows. The command now runs off the
  main thread.
- The mini player showed *Pause* with nothing loaded.

The policy is not applied by `tauri dev`, where pages come from Vite. Test
anything that loads a new kind of resource in a release build.

## Verification

- `src/csp.test.ts`: the policy stays closed, and `data:` is for images only.
- A release build in real WebView2, with its own identifier and data folder:
  - no violations in the main or mini window; cover art, all 125 font files, the
    early theme, scan events and IPC work;
  - a remote fetch, image and frame, an inline script and an inline event handler
    are all blocked;
  - the mini player opens and closes by its command and by minimizing, and the
    app keeps answering.
