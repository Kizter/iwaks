/** Pure grouping of tracks into albums, artists and folders. */
import type { Track } from "./types";

export type GroupKind = "album" | "artist" | "folder";

/** Directory of a track file — the folder-grouping key. */
function dirOf(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i < 0 ? path : path.slice(0, i);
}

/** Last path segment of a directory (the display name of a folder group). */
export function nameOfDir(dir: string): string {
  const trimmed = dir.replace(/[\\/]$/, "");
  const i = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return i < 0 ? trimmed : trimmed.slice(i + 1);
}

/** Parent directory of `dir` (separator-agnostic), or `null` at a drive/root. */
export function parentOf(dir: string): string | null {
  const trimmed = dir.replace(/[\\/]+$/, "");
  const i = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return i <= 0 ? null : trimmed.slice(0, i);
}

/** Root→leaf segments of a directory path, each with its full dir path. */
export function folderSegments(path: string): Array<{ part: string; dir: string }> {
  const segs: Array<{ part: string; dir: string }> = [];
  let rest = path.replace(/[\\/]+$/, "");
  for (;;) {
    const i = Math.max(rest.lastIndexOf("/"), rest.lastIndexOf("\\"));
    if (i < 0) {
      if (rest) segs.unshift({ part: rest, dir: rest });
      break;
    }
    segs.unshift({ part: rest.slice(i + 1), dir: rest });
    rest = rest.slice(0, i);
  }
  return segs;
}

/** Name of the group a track belongs to; compare it with `sameGroup`. */
export function groupKeyOf(track: Track, kind: GroupKind): string {
  if (kind === "album") return track.album ?? "(Unknown album)";
  if (kind === "artist") return track.artist ?? "Unknown artist";
  return dirOf(track.path);
}

/** Files spell the same artist or album in different ways, such as "ADO". */
export const sameGroup = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Case-insensitive title/artist/album filter (playlist detail search). */
export function matches(track: Track, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (
    track.title.toLowerCase().includes(q) ||
    (track.artist ?? "").toLowerCase().includes(q) ||
    (track.album ?? "").toLowerCase().includes(q)
  );
}

export interface Group {
  key: string;
  label: string;
  /** Second line of its card. */
  sub: string;
  /** The latest one among its tracks. */
  year: number | null;
  count: number;
  tracks: Track[];
}

const countOf = (n: number, noun: string) => `${n.toLocaleString()} ${noun}${n === 1 ? "" : "s"}`;

/** Group tracks by album, artist or folder, in the order they first appear. */
export function groupBy(tracks: Track[], kind: GroupKind): Group[] {
  const index = new Map<string, Track[]>();
  for (const t of tracks) {
    const key = groupKeyOf(t, kind).toLowerCase();
    const list = index.get(key);
    if (list) list.push(t);
    else index.set(key, [t]);
  }
  const inside = new Map<string, number>();
  if (kind === "folder") {
    for (const dir of index.keys()) {
      const parent = parentOf(dir);
      if (parent !== null) inside.set(parent, (inside.get(parent) ?? 0) + 1);
    }
  }
  return [...index].map(([lower, list]) => {
    const key = groupKeyOf(list[0], kind);
    const songs = countOf(list.length, "song");
    const folders = inside.get(lower) ?? 0;
    return {
      key,
      label: kind === "folder" ? nameOfDir(key) : key,
      sub:
        kind === "album"
          ? (list[0].albumArtist ?? list[0].artist ?? "Unknown artist")
          : folders > 0
            ? `${songs} · ${countOf(folders, "subfolder")}`
            : songs,
      year: list.reduce<number | null>((y, t) => (t.year ? Math.max(y ?? 0, t.year) : y), null),
      count: list.length,
      tracks: list,
    };
  });
}

/** Folders whose parent has no songs of its own: where browsing starts. */
export function rootFolders(folders: Group[]): Group[] {
  const known = new Set(folders.map((f) => f.key.toLowerCase()));
  return folders.filter(({ key }) => !known.has((parentOf(key) ?? "").toLowerCase()));
}

export function subfolders(folders: Group[], dir: string): Group[] {
  return folders.filter(({ key }) => sameGroup(parentOf(key) ?? "", dir));
}
