---
title: "Slow first scan, and covers that fill the memory"
labels: ["performance", "priority:P2", "area:library", "area:ui", "area:player"]
milestone: "v1.3.1"
status: "done"
---

## Summary

Release builds were measured with a made library of 10,000 songs and 1,000 albums.
The first scan and the cover grids stood out, and are fixed here. Startup, search
and scrolling through songs were fast already and are left alone.

## Outcome

| | Before | After |
| --- | --- | --- |
| First scan | 17.1 s | 1.7 s |
| Memory after browsing the cover grids | about 1.9 GB | 0.65–0.72 GB |
| Opening Albums | 148 ms | 74 ms |
| Longest stall after opening Folders | 251 ms | 16 ms |
| Covers read when Albums opens | 1,000 | 9 |

- **Scan**: looking for another spelling of a path reads the whole table. The scan
  now does that only when it knows of one, not for every file.
- **Covers**: read shortly before they scroll into view, kept as thumbnails, and at
  most 1,000 of them. Now Playing still shows the original.
- **Player state**: read ten times a second, and no longer copies the whole queue.
- **Grids**: built again only when their content changes, not on every player update.

## Limits to know about

- The files were short and on an SSD, with small covers. Other libraries will give
  other numbers, above all on a hard disk.
- "Add files" still looks through the whole table for each file. That is only
  noticeable with hundreds of files at once.

## Verification

- Tests: a scan through another spelling keeps the same rows; covers are read only
  near the screen, and the oldest thumbnail is dropped.
- The old and the new build were measured one after the other on the same machine,
  the new one twice.
- The user got a build to try with their own library, and approved the release.
