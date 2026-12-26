import { describe, expect, it } from "vitest";
import { arrangementOf, sortGroups, sortInside, sortTracks } from "./arrange";
import { groupBy, rootFolders, subfolders } from "./grouping";
import type { Track } from "./types";

const track = (title: string, over: Partial<Track> = {}) =>
  ({
    path: `C:\\M\\${title}.flac`,
    title,
    artist: null,
    album: null,
    durationMs: 1,
    ...over,
  }) as Track;
const titles = (tracks: Track[]) => tracks.map((t) => t.title);

describe("arranging the library", () => {
  it("uses the default for what is not stored, or not known any more", () => {
    expect(arrangementOf({}, "songs")).toEqual({ sort: "artist", reversed: false, layout: "list" });
    const old = { albums: { sort: "custom", reversed: true, layout: "tiles" } } as never;
    expect(arrangementOf(old, "albums")).toEqual({ sort: "name", reversed: true, layout: "grid" });
  });

  it("sorts numbers by value, ignores case, and puts what has no name last", () => {
    const list = [track("a10", { album: "B" }), track("A9"), track("b", { album: "a" })];
    expect(titles(sortTracks(list, "name", false))).toEqual(["A9", "a10", "b"]);
    expect(titles(sortTracks(list, "album", false))).toEqual(["b", "a10", "A9"]);
    expect(titles(sortTracks(list, "custom", true))).toEqual(["b", "A9", "a10"]);
  });

  it("keeps albums of the same name apart", () => {
    const hits = (title: string, albumArtist: string, trackNo: number) =>
      track(title, { album: "Greatest Hits", albumArtist, trackNo });
    const list = [hits("q1", "Queen", 1), hits("a2", "ABBA", 2), hits("q2", "Queen", 2), hits("a1", "ABBA", 1)];
    expect(titles(sortTracks(list, "album", false))).toEqual(["a1", "a2", "q1", "q2"]);
  });

  it("keeps an album in disc and track order", () => {
    const list = [
      track("z", { discNo: 2, trackNo: 1 }),
      track("y", { discNo: 1, trackNo: 2 }),
      track("x", { trackNo: 1 }),
    ];
    expect(titles(sortInside(list, "album"))).toEqual(["x", "y", "z"]);
  });

  it("puts spellings of one artist together", () => {
    const groups = groupBy(
      [track("1", { artist: "ADO" }), track("2", { artist: "Ado" })],
      "artist",
    );
    expect(groups.map((g) => [g.key, g.count, g.sub])).toEqual([["ADO", 2, "2 songs"]]);
  });

  it("sorts groups, with the order they come in as recently added", () => {
    const groups = groupBy(
      [
        track("1", { album: "New", year: 1990 }),
        track("2", { album: "Old", year: 2020 }),
        track("3", { album: "Old", year: 2021 }),
      ],
      "album",
    );
    const by = (sort: "added" | "year" | "count", reversed = false) =>
      sortGroups(groups, sort, reversed).map((g) => g.key);
    expect(by("added")).toEqual(["New", "Old"]);
    expect(by("added", true)).toEqual(["Old", "New"]);
    expect(by("year")).toEqual(["Old", "New"]);
    expect(by("count")).toEqual(["Old", "New"]);
  });

  it("starts folders at the top, and finds what is inside", () => {
    const folders = groupBy(
      [
        track("1"),
        track("2", { path: "C:\\M\\Sub\\2.flac" }),
        track("3", { path: "D:\\X\\3.flac" }),
      ],
      "folder",
    );
    expect(rootFolders(folders).map((f) => [f.label, f.sub])).toEqual([
      ["M", "1 song · 1 subfolder"],
      ["X", "1 song"],
    ]);
    expect(subfolders(folders, "C:\\M").map((f) => f.label)).toEqual(["Sub"]);
  });
});
