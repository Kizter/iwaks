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

/** Case-insensitive sort of folder paths by display name. */
export function folderNameCompare(a: string, b: string): number {
  return nameOfDir(a).localeCompare(nameOfDir(b), undefined, { sensitivity: "base" });
}

/** Group key a track belongs to — must match `groupBy` exactly. */
export function groupKeyOf(track: Track, kind: GroupKind): string {
  if (kind === "album") return track.album ?? "(Unknown album)";
  if (kind === "artist") return track.artist ?? "Unknown artist";
  return dirOf(track.path);
}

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
  sub: string;
  tracks: Track[];
}

/** Group tracks by album / artist / containing folder (case-insensitive alpha). */
export function groupBy(tracks: Track[], kind: GroupKind): Group[] {
  const index = new Map<string, Track[]>();
  for (const t of tracks) {
    const key = groupKeyOf(t, kind);
    const list = index.get(key);
    if (list) list.push(t);
    else index.set(key, [t]);
  }
  const groups: Group[] = [];
  for (const [key, list] of index) {
    const count = `${list.length} ${list.length === 1 ? "track" : "tracks"}`;
    groups.push({
      key,
      label: kind === "folder" ? nameOfDir(key) : key,
      sub: kind === "album" ? (list[0].albumArtist ?? list[0].artist ?? "Unknown artist") : count,
      tracks: list,
    });
  }
  return groups.sort((a, b) => a.label.localeCompare(b.label, undefined, { sensitivity: "base" }));
}

// ---- folder browse tree (M4 slice 3) — hierarchy derived client-side ----

/** Stats of one directory node in the folder browse tree. */
export interface FolderStat {
  /** Tracks directly inside this folder (not its subfolders). */
  direct: number;
  /** Direct subfolders that also contain tracks. */
  subfolder: number;
  /** First track for card art and ordering. */
  cover: Track;
}

export interface FolderTree {
  /** All library directories, keyed by path → stats. */
  stats: Map<string, FolderStat>;
  /** Top-level roots: directories whose parent has no tracks of its own. */
  roots: string[];
}

/**
 * Build the folder hierarchy from the library: every distinct directory is a
 * node; a directory is a *root* when its parent holds no tracks itself, and a
 * node's children are the directories whose parent is exactly that node.
 */
export function buildFolderTree(tracks: Track[]): FolderTree {
  const direct = new Map<string, { n: number; cover: Track }>();
  for (const t of tracks) {
    const dir = dirOf(t.path);
    const cur = direct.get(dir);
    direct.set(dir, { n: (cur?.n ?? 0) + 1, cover: cur?.cover ?? t });
  }
  const sub = new Map<string, number>();
  for (const dir of direct.keys()) {
    const p = parentOf(dir);
    if (p !== null && direct.has(p)) sub.set(p, (sub.get(p) ?? 0) + 1);
  }
  const stats = new Map<string, FolderStat>();
  for (const [dir, { n, cover }] of direct) {
    stats.set(dir, { direct: n, subfolder: sub.get(dir) ?? 0, cover });
  }
  const roots = [...direct.keys()]
    .filter((d) => {
      const p = parentOf(d);
      return p === null || !direct.has(p);
    })
    .sort(folderNameCompare);
  return { stats, roots };
}
