---
title: "Five-item navigation, Library as one page with tabs"
labels: ["enhancement", "priority:P1", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The sidebar listed six library views. v1.3.0 needs room for repos and search, so
it becomes Home, Library, Repo, Search and Settings
(`docs/design-v1.3.0.md` §4.1).

## Outcome

- **Library is one page** with Songs, Albums, Artists, Folders and Playlists as
  tabs; the genre, year and sort filters sit beside them.
- **It remembers where you were**: the tab, an open album or folder, and the
  scroll position of each list, until the app closes. Clicking Library while
  already in it goes up from an album or folder to its tab.
- **The queue left the sidebar.** A button in the player bar opens it, and
  closes it again. It is still a page; #37 turns it into a panel.
- **Home, Repo and Search say "Not ready yet"** until #38, #45 and #47. The app
  still opens on Library until Home exists.
- **`App.tsx` went from about 2,430 to 1,460 lines.** `TrackList`, `QueueList`,
  `FolderViews`, `TagEditor` and `grouping` moved to their own files unchanged,
  apart from the scroll memory.

The tabs are plain buttons in a `nav`, not an ARIA tablist: a tablist needs the
left and right arrow keys, which already seek the playing track.

Fixed on the way: covers on album, artist and folder cards were cropped to a
36px strip, because the row thumbnail's height applied to them too. This was
already the case in 0.3.0.

## Verification

- `src/App.test.tsx`: menus, tabs, returning to an open album, scroll positions,
  Now Playing, and the queue button.
- Rendered with a fake IPC layer at 900x600 and 1200x800: no cut titles or
  overflow on any page; scroll positions restored in a real browser engine.

## Known, left for #37

At 1200px the player bar's tools wrap onto a second row. Grouping them into the
Sound panel shortens the row.
