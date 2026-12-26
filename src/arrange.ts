/** How each part of the Library is sorted and laid out. */
import type { Group, GroupKind } from "./grouping";
import type { Track, TrackSort } from "./types";
import type { LibraryTab } from "./views";

export type Layout = "list" | "grid";
export type SortId = "name" | "artist" | "album" | "year" | "added" | "length" | "count" | "custom";

/** `playlist` is the songs inside one, `playlists` the playlists themselves. */
export type Place = LibraryTab | "playlist";

export interface Arrangement {
  sort: SortId;
  /** The other way round than what is usual for this sort. */
  reversed: boolean;
  layout: Layout;
}

const NAME = { value: "name", label: "Name" } as const;
const TITLE = { value: "name", label: "Title" } as const;
const ARTIST = { value: "artist", label: "Artist" } as const;
const ALBUM = { value: "album", label: "Album" } as const;
const ADDED = { value: "added", label: "Recently added" } as const;
const LENGTH = { value: "length", label: "Longest" } as const;
const COUNT = { value: "count", label: "Most songs" } as const;

/** The first one of each is the default. */
export const SORTS: Record<Place, ReadonlyArray<{ value: SortId; label: string }>> = {
  songs: [ARTIST, TITLE, ALBUM, ADDED, LENGTH],
  albums: [NAME, ARTIST, { value: "year", label: "Newest release" }, ADDED, COUNT],
  artists: [NAME, ADDED, COUNT],
  folders: [NAME, ADDED, COUNT],
  playlists: [NAME, { value: "added", label: "Recently created" }, COUNT],
  playlist: [{ value: "custom", label: "Playlist order" }, TITLE, ARTIST, ALBUM, LENGTH],
};

/** By place, or by `playlist:` and its id. */
export type Arrangements = Partial<Record<string, Arrangement>>;

export const isArrangements = (value: unknown): value is Arrangements =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** What is stored for a place, or its default. */
export function arrangementOf(
  stored: Arrangements,
  place: Place,
  key: string = place,
): Arrangement {
  const { sort, reversed, layout }: Partial<Arrangement> = stored[key] ?? {};
  return {
    sort: (SORTS[place].find((s) => s.value === sort) ?? SORTS[place][0]).value,
    reversed: reversed === true,
    layout:
      layout === "list" || layout === "grid"
        ? layout
        : place === "songs" || place === "playlist"
          ? "list"
          : "grid",
  };
}

/** The order to ask the library for; `sortTracks` does the others. Groups
 *  follow the songs in them. */
export const trackSortOf = (tab: LibraryTab, sort: SortId): TrackSort =>
  sort === "added" && tab !== "playlists" ? "added" : "artistAlbum";

const { compare } = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
type Order<T> = (a: T, b: T) => number;
const by =
  <T>(...orders: Order<T>[]): Order<T> =>
  (a, b) => {
    for (const order of orders) {
      const difference = order(a, b);
      if (difference !== 0) return difference;
    }
    return 0;
  };
/** Nothing comes last. */
const text =
  <T>(of: (item: T) => string | null): Order<T> =>
  (a, b) => {
    const [x, y] = [of(a), of(b)];
    return x && y ? compare(x, y) : Number(!x) - Number(!y);
  };

const inAlbum: Order<Track> = by(
  (a, b) => (a.discNo ?? 1) - (b.discNo ?? 1),
  (a, b) => (a.trackNo ?? 1e6) - (b.trackNo ?? 1e6),
  text((t) => t.title),
);

/** Songs as they belong inside an album, artist or folder. */
export function sortInside(tracks: Track[], kind: GroupKind): Track[] {
  if (kind === "folder") return [...tracks].sort(text((t) => t.path));
  return [...tracks].sort(
    kind === "album"
      ? inAlbum
      : by(
          text((t) => t.album),
          inAlbum,
        ),
  );
}

/** Songs of a playlist or the library; `custom` and `added` are the order they come in. */
export function sortTracks(tracks: Track[], sort: SortId, reversed: boolean): Track[] {
  const orders: Partial<Record<SortId, Order<Track>>> = {
    name: text((t) => t.title),
    artist: by(
      text((t) => t.artist),
      text((t) => t.album),
      inAlbum,
    ),
    album: by(
      text((t) => t.album),
      // Many albums are called "Greatest Hits".
      text((t) => t.albumArtist),
      inAlbum,
    ),
    length: (a, b) => b.durationMs - a.durationMs,
  };
  const order = orders[sort];
  const sorted = order ? [...tracks].sort(order) : [...tracks];
  return reversed ? sorted.reverse() : sorted;
}

/** Groups or playlists; `added` is the order they come in. */
export function sortGroups<G extends Pick<Group, "label" | "sub" | "year" | "count">>(
  groups: G[],
  sort: SortId,
  reversed: boolean,
): G[] {
  const label = text<G>((g) => g.label);
  const orders: Partial<Record<SortId, Order<G>>> = {
    name: label,
    artist: by(
      text((g) => g.sub),
      label,
    ),
    year: by((a, b) => (b.year ?? 0) - (a.year ?? 0), label),
    count: by((a, b) => b.count - a.count, label),
  };
  const order = orders[sort];
  const sorted = order ? [...groups].sort(order) : [...groups];
  return reversed ? sorted.reverse() : sorted;
}
