---
title: "Fill empty tags and add a cover to downloaded files"
labels: ["enhancement", "bug", "priority:P1", "area:tags"]
milestone: "v1.3.0"
status: "done"
---

## Summary

`fill_missing` in `crates/tags` completes a downloaded file
(`docs/design-v1.3.0.md` 6). The download queue (#49) will call it; nothing in the
app does yet. A bug in the tag editor of 0.3.0 was found and fixed on the way.

## Outcome

- **Only empty fields are filled.** Whatever the file says about itself stays,
  odd values such as track `A1` and second artists included.
- **A cover is added only when the file has no picture**, and only JPEG or PNG.
- **No `.bak`.** The new version is written beside the file and replaces it in one
  step, so after an error or a power cut the old one is still whole.
- **Works on `.part` files**: the kind is read from the content.
- **FLAC has its own metadata writer** (`flac.rs`). It copies the sound unchanged
  and does not load the file into memory, whatever its size.

## The bug in the tag editor

`lofty` 0.22 damages a FLAC that has no padding block and reports success. The
sound then no longer starts where the header says, and in a file with no metadata
at all, part of the sound was changed too. Most programs that make FLAC files add
padding, so few files are affected.

The editor in 0.3.0 has this bug. It does make a `.bak`, which holds the undamaged
file until the next edit of the same song. The editor now uses the new writer for
FLAC, and leaves fields that were not edited as they are: before, editing anything
dropped a second artist.

## Limits to know about

- Files other than FLAC are held in memory while writing, so above 512 MB they
  are refused and keep the tags they came with.
- WavPack gets neither a cover nor a disc number; `lofty` does not write them.
- For a moment, a file needs its own size again in free space.

## Verification

- 9 new tests, two of them with files `lofty` damaged.
- By hand on a 24-bit/96 kHz FLAC and an MP3 from archive.org, and on untagged
  FLAC, MP3, AAC, ALAC, Ogg, Opus, AIFF, WAV and WavPack files: tags read back, and
  ffmpeg decodes exactly the same sound before and after.

## For later items

- #49: if filling fails, keep the download and write the reason to the log. The
  file is still good.
- #49: `read_metadata` goes by the file extension, so a `.part` file needs its
  kind read from the content as `fill_missing` does.
