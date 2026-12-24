---
title: "Download queue"
labels: ["enhancement", "priority:P1", "area:extensions"]
milestone: "v1.3.0"
status: "done"
---

## Summary

Songs found through an extension can be saved to disk and join the library
(`docs/design-v1.3.0.md` 6). The queue is `downloads.rs` in `crates/extensions`,
with commands and events for the page. The buttons come with #50.

## Outcome

- **Three at a time**, oldest first. Cancelling makes room and removes the `.part`.
- **The queue survives a crash.** The database only says what is waiting; what is
  running is known in memory. After a crash nothing has to be repaired.
- **Downloads are continued**, if the server confirms with `If-Range` that it is
  still the same file. Otherwise they start again.
- **A power cut cannot leave a hole.** The file is forced onto the disk every
  4 MB, and continuing starts at such a step, not at the end of the file.
- **A lost connection is tried three times**, counted anew whenever it got further.
  Then it is *Failed* with a reason and can be tried again.
- **Large files have no time limit**, but a server may not be silent for more than
  30 seconds.
- **What arrives must be music**, judged by its content. A sign-in page is refused
  and removed.
- **Saved as `Artist\Album\01 - Title.flac`**, named after the file's own tags, in
  `Music\Iwaks`. Names are made safe for Windows. A file that is there is never
  replaced; the new one gets ` (2)`.
- **Added to the library without a scan.** If a scan is writing, it waits.

Schema v7 adds the table `downloads`. The `.part` files are in the music folder
itself, not in the album's folder, so a failed download leaves no empty folders.

## Limits to know about

- After cancelling, a server that is silent keeps its place for up to 30 seconds.
- A server without an ETag or a date cannot be continued from.
- WMA, DSF and DFF files are refused, as `lofty` cannot check them.
- 8 GB per file.

## Verification

- 14 new tests, with a local server that breaks off, changes the file, answers
  with errors and trickles.
- In a real build against archive.org: a 61 MB FLAC, Iwaks killed at 9.0 MB, went
  on at 8.4 MB after the restart. ffmpeg decodes the same sound from it as from the
  original; the library shows 24-bit/96 kHz, and it plays. Then four MP3 files, of
  which three ran at once.

## For later items

- #50: `get_download_options`, `add_download`, `get_downloads`, `cancel_download`,
  `retry_download`, `dismiss_download`, `get_downloaded_songs`. Events:
  `downloads-changed` (reload the list, and the library when something was saved)
  and `download-progress`.
- #50: the folder is the setting `downloads.folder`; it has no command yet. The
  last chosen quality is not remembered yet either.
