---
title: "Roadmap v1.3.0 — new UI, extension repos, search and download"
labels: ["roadmap", "enhancement", "priority:P1"]
milestone: "v1.3.0"
status: "done"
---

# Roadmap v1.3.0

> **Meta issue.** Implements `docs/design-v1.3.0.md`, which is the source of
> truth for behaviour; this file only orders the work. An issue file
> (`docs/issues/NN-*.md`) is written when its item starts.

## Ordering rule

UI first, so the Repo and Search pages are built once, in the new style. Each
milestone ends with a dev build the user tries before the next one starts.
Everything ships together as v1.3.0.

## M1 — New UI

- [x] **34** Palette, type and radius tokens for both themes. Replace the values
      in `src/App.css`, keep the token names; extend `App.css.test.ts` with
      contrast checks. Update the window `backgroundColor` and the pre-paint
      script if they hold old colours.
- [x] **35** Schema v5, library part: `tracks.added_at` (backfilled from
      `modified_at`) and play history. Copy the v4 file before migrating. Tests
      open v1–v4 databases and assert no rows are lost.
- [x] **36** Five-item navigation. Library becomes one page with five tabs that
      remember tab and scroll position. Move the views out of `App.tsx` as they
      are touched, with no behaviour change.
- [x] **37** Queue panel and Sound panel in the player bar. Every existing
      control and keyboard shortcut still works.
- [x] **38** Home page: last played, recently added, playlists, empty state.
- [x] **39** Mini player: new style, progress bar, title kept while paused.
- [x] **40** Settings grouped into Appearance, Audio and Library.

**Done when:** every v0.3.0 feature is still reachable, both themes pass 4.5:1,
and the user has approved the dev build.

## M2 — Repos and extensions

- [x] **41** Enable a Content Security Policy. Check covers, fonts, IPC and the
      mini window in a release build, not only in dev.
- [x] **42** `crates/extensions`: registry parsing, URL normalisation, `.iwx`
      validation and SHA-256. Rejects foreign registry formats and unsafe ZIP
      entries.
- [x] **43** QuickJS sandbox with time and memory limits, plus the guarded HTTP
      client: domain check on every redirect, private addresses blocked.
      **Start with a spike** proving the engine builds with MSVC in CI and that
      an endless script can be interrupted.
- [x] **44** Install, update, disable and remove; schema for repos and
      extensions; DPAPI for secret settings. A failed update keeps the old
      version.
- [x] **45** Repo page and permission dialog, with every state in the design.

**Done when:** a local test repo installs, updates and removes cleanly, and
every sandbox limit has a failing-extension test.

## M3 — Search and download

- [x] **46** `iwaks-extensions` repo with the Internet Archive extension, tested
      offline against recorded responses. Public since 2026-12-25.
- [x] **47** Search page: local results while typing, extension results on
      Enter, isolated errors, stale results discarded.
- [x] **48** Tag filling and cover writing in `crates/tags`, without `.bak` and
      without overwriting existing tags.
- [x] **49** Download queue: three at a time, `.part` files, resume, validation,
      safe file names, persisted across restarts, added to Library when saved.
- [x] **50** Download UI and the Downloads group in Settings.
- [x] **51** Guide and template, so that anyone can make a repo.
- [x] **52** Eight silent failures found in the review before the release.

**Done when:** add repo → install → download a 24-bit FLAC → play it offline
works on the user's machine.

## Release

- [x] Update `docs/design.md` (offline non-goal, network-crate rule), README and
      screenshots.
- [x] Bump all manifests to 1.3.0, only after the user confirms M1–M3.
      Confirmed on 2026-12-25.
- [x] Tag and publish, only with explicit user approval. Shipped as
      [v1.3.0](https://github.com/Kizter/iwaks/releases/tag/v1.3.0); the published
      installer was installed, tried and removed again.

## Gates for every item

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `npm test`, `npm run build`. CI never contacts a real
music source.

## Out of scope

- `.sflx` packages, a converter for them, or any decryption API
- Streaming from search results
- Automatic extension updates
- macOS and Linux
