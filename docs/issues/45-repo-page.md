---
title: "Repo page and permission dialog"
labels: ["enhancement", "priority:P1", "area:extensions", "area:ui"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The page where repos are added and extensions are installed, updated and removed
(`docs/design-v1.3.0.md` 5). It puts the work of #42 to #44 on screen.

## Outcome

- **Repo page:** address field, installed extensions, and one section per repo.
  No repo is added or recommended by default. Errors appear next to the button
  that caused them, in the words the backend wrote.
- **Permission dialog** before every install and update: where it comes from,
  which domains it can reach, and a warning when it asks for the local network.
  An update marks what is new. Accepting installs exactly the package shown.
- **Settings dialog** for extensions that have settings. A saved secret is never
  shown, only that there is one.
- **Updates are checked by hand** with *Check for updates*, so the page makes no
  connection on its own.
- **Test repo** in `dev/`, with instructions in `dev/README.md`. Its address works
  in debug builds only.
- **`pack` example** in `crates/extensions` turns source folders into a repo ready
  to upload, and refuses to write anything Iwaks would refuse to read.

## Verification

- 11 new frontend tests for the page states and both dialogs.
- Run in a real WebView2 debug build with its own data folder: refused addresses,
  install, settings, update with settings kept, a package with a wrong checksum,
  switching off and removing. No console messages.
- Looked at in both themes, and at 900 px wide.

## For later items

- #46: build the published repo with the `pack` example.
- #47: installed extensions do nothing visible until Search uses them. Skip the
  ones that are switched off.
