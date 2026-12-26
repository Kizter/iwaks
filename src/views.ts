/** What the main area can show, and which menu each view belongs to (issue #36). */
import type { Track } from "./types";

export type LibraryTab = "songs" | "albums" | "artists" | "folders" | "playlists";

export type MenuId = "home" | "library" | "repo" | "search" | "settings";

export type View =
  | { kind: Exclude<MenuId, "library"> }
  | { kind: LibraryTab }
  | { kind: "mix"; name: string; tracks: Track[] }
  | { kind: "playlist"; id: number }
  | { kind: "album"; key: string }
  | { kind: "artist"; key: string }
  | { kind: "folder"; key: string };

export const LIBRARY_TABS: ReadonlyArray<{ id: LibraryTab; label: string }> = [
  { id: "songs", label: "Songs" },
  { id: "albums", label: "Albums" },
  { id: "artists", label: "Artists" },
  { id: "folders", label: "Folders" },
  { id: "playlists", label: "Playlists" },
];

/** The Library tab a view sits under (a tab or its detail), if any. */
export function tabOf(view: View): LibraryTab | null {
  switch (view.kind) {
    case "album":
      return "albums";
    case "artist":
      return "artists";
    case "folder":
      return "folders";
    case "playlist":
      return "playlists";
    default:
      return LIBRARY_TABS.find((t) => t.id === view.kind)?.id ?? null;
  }
}

/** The menu a view belongs to. */
export function menuOf(view: View): MenuId {
  switch (view.kind) {
    case "home":
    case "repo":
    case "search":
    case "settings":
      return view.kind;
    case "mix":
      return "home";
    default:
      return "library";
  }
}

/** Identity of a view, for React keys and remembered scroll positions. */
export function viewKey(view: View): string {
  return JSON.stringify(view.kind === "mix" ? [view.kind, view.name] : view);
}
