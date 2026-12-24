---
title: "Download buttons, the download list and the Downloads settings"
labels: ["enhancement", "priority:P1", "area:extensions", "area:ui"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The queue from #49 can be used from the Search page. This closes M3: add a repo,
install an extension, search, download, play.

## Outcome

- **Download** on every result asks the extension what it has and shows the
  qualities with their size. The one chosen last is selected, so Enter is enough.
- **Results say where a song stands**: *Waiting*, *Downloading* or *In library*. A
  saved song can be downloaded again in another quality.
- **A list of downloads** above the results: progress, cancel, try again, remove.
  Running ones come first; more than four are folded behind *Show all*.
  *Clear finished* leaves failed ones, so that no failure goes unseen.
- **The Search menu counts** the songs that are on their way, on every page.
- **A saved song appears at once** in Library, Home and Search.
- **Settings has a Downloads group** with the folder. A folder Iwaks cannot write
  to is refused right away. What is already in the queue keeps its folder.

Progress goes only to the list that shows it, so the rest of the window is not
drawn again many times a second.

## Limits to know about

- The last chosen quality is remembered per extension, not per format.
- There is no button to open the folder in Explorer.

## Verification

- 7 new tests for the list and the dialog, one for Settings, one for the sidebar
  and the library, and one in Rust for the folder.
- In a real build against archive.org, with the buttons only: four songs in
  24-bit/96 kHz, one cancelled, three saved, one played. No errors in the console.
- Looked at in both themes, and at 900 px wide. That showed the radio buttons
  stretched by the dialog's text field style, which is fixed.
