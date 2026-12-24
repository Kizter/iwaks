---
title: "Search page: library while typing, extensions on Enter"
labels: ["enhancement", "priority:P1", "area:extensions", "area:ui"]
milestone: "v1.3.0"
status: "done"
---

## Summary

One box for the library and every extension that is switched on
(`docs/design-v1.3.0.md` 6). Results can be looked at; downloading them comes with
#49 and #50.

## Outcome

- **Library** matches appear while typing. The first five can be played, and the
  rest open in the Library.
- **Extensions** are asked on Enter only, all at once. Each has its own section
  that fills when it answers. One that fails shows why, with *Retry*, and the
  others are not affected.
- **More results** loads the next page. If that fails, what was there stays.
- **An older search never replaces a newer one**, however late it answers.
- **Results survive going to another menu**, because a search can take 20 seconds
  (`useSearch.ts` lives above the page).
- **Without extensions** the page says so and leads to Repo. No connection is made.
- **Answers are checked** in Rust (`runner.rs`): songs without id or title are left
  out, and texts and lists have a limit.
- **Covers** are fetched by Rust, only from the extension's own domains, and only
  if the bytes are a JPEG, PNG, GIF or WebP. The page itself still contacts nobody.

## Limits to know about

- A search that was replaced still runs to its end in the background, at most 30
  seconds. Its answer is dropped.
- Covers are kept until Iwaks is closed, not on disk.

## Verification

- 4 new tests in `crates/extensions`, 6 for the page.
- Run in a real WebView2 debug build with its own data folder, against archive.org:
  library and extension results together, leaving the page during a search, a new
  search during an old one, covers, "Show all". No console messages.
- Looked at in both themes, and at 900 px wide.

## For later items

- #49/#50: mark songs that were downloaded before as *In library*, by extension
  and song id. `Runner` needs a `resolve` next to `search`.
