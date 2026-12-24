---
title: "Internet Archive extension in its own repo"
labels: ["enhancement", "priority:P1", "area:extensions"]
milestone: "v1.3.0"
status: "done, not published"
---

## Summary

The first real extension, in a separate `iwaks-extensions` repo
(`docs/design-v1.3.0.md` 5). It needs no account and offers 24-bit FLAC.

## Outcome

- **Search** opens the five best albums or concerts per page and lists their
  songs, because archive.org searches albums and Iwaks wants songs. Songs with
  the words in their title come first.
- **Only what is marked as free to share:** the Live Music Archive, and items with
  a Creative Commons or public domain mark. That is about 69,600 of the 336,600
  open 24-bit items (2026-12-25). Most of the rest say nothing about permission.
- **Resolve** offers the 24-bit FLAC and the MP3 made from it, with tags. A cover
  is given only when a file is named as one.
- **`run` example** in `crates/extensions` tries an extension from its source
  folder in the real sandbox.
- **`pack`** now puts the version in the file name, so a cached older registry
  still finds its own files. It refuses to change a version already packed.

Two fixes in `net.rs`, found by trying it:

- Connections are used again within one call. A new one to archive.org takes about
  a second; a search went from 18 to 3-8 seconds when their server is quick.
- `Range` is kept when redirected to another server, everything else is still
  dropped. Without it no download from archive.org could be resumed.

## Limits to know about

- archive.org itself can be slow: some searches still took about 20 seconds. The
  extension stops opening albums after 18 seconds and shows what it has.
- Uploaders choose the licence marks, and nobody checks them.
- The sample rate is not listed. Iwaks has to read it from the file.

## Verification

- 10 tests in `iwaks-extensions`, against recorded answers; no network.
- 1 new test and 1 extended in `net.rs`.
- By hand with `run`: several searches, a second page, and the first bytes of a
  FLAC, an MP3 and a cover, each answered with `206`.

## For later items

- Publishing needs the user's approval. The registry already points at
  `github.com/Kizter/iwaks-extensions`.
- #47: show that a search can take a while. To try it in a debug build, use
  `npm run test-repo:archive` (`dev/README.md`).
- #49: `Network::fetch` reads the answer into memory, so downloads need a way to
  stream to a file with the same checks.
