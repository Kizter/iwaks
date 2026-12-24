import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  addFiles,
  addToPlaylist,
  clearQueue,
  createPlaylist,
  deletePlaylist,
  exportM3u,
  getPlayerState,
  getPlaylistTracks,
  getQueue,
  getTracks,
  importM3u,
  listenPlayer,
  listenScan,
  listDecades,
  listGenres,
  listPlaylists,
  pickFiles,
  pickFolder,
  pickM3uFile,
  pickM3uSave,
  playTracks,
  playerNext,
  playerPrev,
  playerSeekRelative,
  playerTogglePlay,
  removeFromPlaylist,
  renamePlaylist,
  reorderPlaylist,
  reorderQueue,
  removeFromQueue,
  saveQueueAsPlaylist,
  scanFolder,
  searchTracks,
} from "./api";
import "./App.css";
import { friendlyError, scanSummary } from "./format";
import { ComingSoon } from "./ComingSoon";
import { Cover } from "./Cover";
import { NoResultsState, OnboardingState } from "./EmptyStates";
import { FolderCrumb, FolderDetail } from "./FolderViews";
import { NowPlaying } from "./NowPlaying";
import { QueueList } from "./QueueList";
import { ScrollArea } from "./scrollMemory";
import Settings from "./Settings";
import { Shell } from "./Shell";
import { TagEditor } from "./TagEditor";
import { Skeleton, TrackList } from "./TrackList";
import {
  buildFolderTree,
  folderNameCompare,
  groupBy,
  groupKeyOf,
  matches,
  nameOfDir,
  parentOf,
  type GroupKind,
} from "./grouping";
import { LIBRARY_TABS, menuOf, tabOf, viewKey, type MenuId, type View } from "./views";
import {
  ArrowsDownUp,
  CaretLeft,
  FunnelSimple,
  ListBullets,
  MagnifyingGlass,
} from "@phosphor-icons/react";
import type { Playlist, PlayerState, ScanProgress, Track, TrackFilter, TrackSort } from "./types";
import iwaksMark from "./assets/iwaks-mark.png";

/** Seconds moved by the ← / → seek shortcuts. */
const SEEK_STEP = 10;

/** Sort choices offered by the filter bar (issue #21). */
const SORT_OPTIONS: Array<{ value: TrackSort; label: string }> = [
  { value: "artistAlbum", label: "Artist → Album" },
  { value: "title", label: "Title" },
  { value: "added", label: "Newest first" },
  { value: "longest", label: "Longest first" },
];

/** Debounced search-as-you-type hook, narrowed by the filter bar. A blank
 *  query returns the whole (filtered, sorted) library. */
function useTracks(
  query: string,
  filter: TrackFilter,
  sort: TrackSort,
  refreshKey: number,
) {
  const [tracks, setTracks] = useState<Track[] | null>(null);
  useEffect(() => {
    let alive = true;
    const timer = setTimeout(() => {
      const run = query.trim() === "" ? getTracks(filter, sort) : searchTracks(query, filter, sort);
      run
        .then((t) => {
          if (alive) setTracks(t);
        })
        // Keep the rows already on screen rather than throwing away the list
        // because one refetch failed.
        .catch(() => {});
    }, 180);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
    // refreshKey: bump after scan/add so the list reflects new rows.
  }, [query, filter, sort, refreshKey]);
  return tracks;
}

/** Back arrow for toolbar title when browsing inside a group. */
function BackIcon() {
  return <CaretLeft size={15} aria-hidden="true" />;
}

/** Small inline input for naming/renaming a playlist (toolbar). */
function InlineName({
  initial,
  placeholder,
  onSave,
  onCancel,
}: {
  initial: string;
  placeholder?: string;
  onSave: (name: string) => void;
  onCancel: () => void;
}) {
  const [draft, setDraft] = useState(initial);
  return (
    <form
      className="inline-name"
      onSubmit={(e) => {
        e.preventDefault();
        if (draft.trim()) onSave(draft.trim());
      }}
    >
      <input
        autoFocus
        value={draft}
        placeholder={placeholder}
        aria-label="Playlist name"
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") onCancel();
        }}
      />
      <button type="submit" className="btn-ghost" disabled={!draft.trim()}>
        Save
      </button>
      <button type="button" className="btn-ghost" onClick={onCancel}>
        Cancel
      </button>
    </form>
  );
}

function App() {
  const [query, setQuery] = useState("");
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const [adding, setAdding] = useState(false);
  const [scanProg, setScanProg] = useState<ScanProgress | null>(null);
  const [scanNote, setScanNote] = useState<string | null>(null);
  const [banner, setBanner] = useState<string | null>(null);
  // Success feedback is transient and styled apart from an error banner, which
  // stays until dismissed (issue #16).
  const [notice, setNotice] = useState<string | null>(null);
  const [playerState, setPlayerState] = useState<PlayerState | null>(null);
  const [playerError, setPlayerError] = useState<string | null>(null);
  // Bumped after a scan/add finishes so the track list re-fetches.
  const [refreshKey, setRefreshKey] = useState(0);
  // Playlist awaiting delete confirmation in the app's own modal.
  const [deleteTarget, setDeleteTarget] = useState<Playlist | null>(null);
  // Active library view: song list, browse grid, or a specific group detail.
  const [view, setView] = useState<View>({ kind: "songs" });
  // The album-art-first Now Playing surface (issue #10). Kept separate from
  // `view` so closing it returns to whatever the library was showing.
  const [nowPlaying, setNowPlaying] = useState(false);
  // Library narrowing + ordering (issues #20, #21). The filter object is
  // memoised so the query hook only refetches when a value really changes.
  const [genre, setGenre] = useState<string | null>(null);
  const [decade, setDecade] = useState<number | null>(null);
  const [sort, setSort] = useState<TrackSort>("artistAlbum");
  const filter = useMemo<TrackFilter>(() => ({ genre, decade }), [genre, decade]);
  const [genres, setGenres] = useState<string[]>([]);
  const [decades, setDecades] = useState<number[]>([]);
  const tracks = useTracks(query, filter, sort, refreshKey);

  // ---- session queue (M4 slice 2) ----
  const [queue, setQueue] = useState<Track[] | null>(null);
  const [saveQueueOpen, setSaveQueueOpen] = useState(false);

  // ---- playlists (M4 slice 1) ----
  const [playlists, setPlaylists] = useState<Playlist[] | null>(null);
  const [plDetail, setPlDetail] = useState<{ name: string; tracks: Track[] } | null>(null);
  // Track awaiting a playlist choice (the "+" button on a row).
  const [addTarget, setAddTarget] = useState<Track | null>(null);
  // Track whose tags are being edited (the pencil button on a row).
  const [editTarget, setEditTarget] = useState<Track | null>(null);
  const [plDraft, setPlDraft] = useState("");
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState(false);

  // Theme (issue #25) is applied by `initTheme()` in `main.tsx`, before this
  // component renders: the mini player is a second document and needs the same
  // start-up path (issue #32), so it cannot live in one root's effect.

  // Facets for the filter chips, refetched after a scan brings in new tags.
  useEffect(() => {
    let alive = true;
    Promise.all([listGenres(), listDecades()])
      .then(([g, d]) => {
        if (!alive) return;
        setGenres(g);
        setDecades(d);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [refreshKey]);

  // Success notices fade on their own; error banners never do.
  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => setNotice(null), 4000);
    return () => clearTimeout(t);
  }, [notice]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listenScan({
      onProgress: (p, finished) => {
        if (disposed) return;
        setScanProg(p);
        if (finished) {
          setScanning(false);
          setScanNote(scanSummary(p));
          setRefreshKey((k) => k + 1); // bring the new rows into the list
        }
      },
      onError: (msg) => {
        if (disposed) return;
        setScanning(false);
        setBanner(`Scan failed — ${friendlyError(msg)}`);
      },
    }).then((u) => {
      if (disposed) u();
      else unlisten = u;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Playback: initial state + live updates / init errors.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    getPlayerState()
      .then((s) => {
        if (!disposed) setPlayerState(s);
      })
      .catch(() => {});
    listenPlayer(
      (s) => {
        if (disposed) return;
        setPlayerState(s);
        setPlayerError(null);
      },
      (msg) => {
        if (disposed) return;
        setPlayerError(friendlyError(msg));
      },
    ).then((u) => {
      if (disposed) u();
      else unlisten = u;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Session queue: refetch whenever the playing position, list size, shuffle
  // state, or queue order (reshuffle/reorder) changes. `queueVersion` is the
  // only signal for a reshuffle, where index/listLen/shuffle all stay put.
  const queueSig = useMemo(
    () =>
      playerState
        ? `${playerState.index ?? "-"}|${playerState.listLen}|${playerState.shuffle}|${playerState.queueVersion}`
        : "",
    [playerState],
  );
  useEffect(() => {
    let alive = true;
    getQueue()
      .then((q) => {
        if (alive) setQueue(q);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [queueSig]);

  // Space toggles play/pause (never while typing or when a button is focused).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (!el) return;
      const tag = el.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "BUTTON" ||
        el.isContentEditable ||
        el.closest("[role='button']")
      ) {
        return;
      }
      if (e.code === "Space") {
        e.preventDefault();
        void playerTogglePlay();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Transport shortcuts (issue #17): ←/→ seek ±10 s, Shift+←/→ jump tracks, `/`
  // focuses the search box. Skipped while typing so a stray key never hijacks a
  // text field, and never with Ctrl/Alt held — those stay with the queue reorder.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable)) {
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      switch (e.code) {
        case "ArrowLeft":
          e.preventDefault();
          void (e.shiftKey ? playerPrev() : playerSeekRelative(-SEEK_STEP));
          break;
        case "ArrowRight":
          e.preventDefault();
          void (e.shiftKey ? playerNext() : playerSeekRelative(SEEK_STEP));
          break;
        case "Slash": {
          if (e.shiftKey) return;
          e.preventDefault();
          // Hidden on views that do not filter, so a missing input is the no-op.
          const input = document.querySelector<HTMLInputElement>(".search input");
          input?.focus();
          input?.select();
          break;
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Now Playing shortcuts: `N` opens the view, `Escape` closes it. Skipped
  // while typing so a stray key never hijacks a text field.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable)) {
        return;
      }
      if (e.key === "Escape") {
        setNowPlaying(false);
        return;
      }
      if ((e.key === "n" || e.key === "N") && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        setNowPlaying(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Track-level load states: the search hook owns data; a failed load shows a banner.
  useEffect(() => {
    if (tracks === null && status === "loading") {
      const t = setTimeout(
        () =>
          getTracks(filter, sort)
            .catch((e) => setLoadError(friendlyError(e)))
            .finally(() => setStatus("ready")),
        1200,
      );
      return () => clearTimeout(t);
    }
    if (tracks !== null && status === "loading") setStatus("ready");
  }, [tracks, status, filter, sort]);

  // ---- playlists: list load, detail load on entry, picker Esc handler ----
  useEffect(() => {
    let alive = true;
    listPlaylists()
      .then((l) => {
        if (alive) setPlaylists(l);
      })
      .catch((e) => {
        if (alive) setBanner(`Couldn't load playlists — ${friendlyError(e)}`);
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (view.kind !== "playlist") return;
    let alive = true;
    setPlDetail(null);
    setRenaming(false);
    (async () => {
      try {
        const detail = await getPlaylistTracks(view.id);
        if (!alive) return;
        if (detail === null) {
          setView({ kind: "playlists" });
          return;
        }
        const list = await listPlaylists();
        if (!alive) return;
        setPlaylists(list);
        setPlDetail({
          name: list.find((p) => p.id === view.id)?.name ?? "Playlist",
          tracks: detail,
        });
      } catch (e) {
        if (alive) setBanner(`Couldn't load playlist — ${friendlyError(e)}`);
      }
    })();
    return () => {
      alive = false;
    };
  }, [view]);

  useEffect(() => {
    if (!addTarget) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setAddTarget(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [addTarget]);

  useEffect(() => {
    if (!editTarget) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setEditTarget(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editTarget]);

  const refreshPlaylists = useCallback(async () => {
    try {
      const list = await listPlaylists();
      setPlaylists(list);
      if (view.kind === "playlist") {
        const current = list.find((p) => p.id === view.id);
        if (!current) {
          setView({ kind: "playlists" });
          return;
        }
        const detail = await getPlaylistTracks(current.id);
        setPlDetail({ name: current.name, tracks: detail ?? [] });
      }
    } catch (e) {
      setBanner(`Playlist update failed — ${friendlyError(e)}`);
    }
  }, [view]);

  const createNew = useCallback(
    async (name: string) => {
      try {
        const id = await createPlaylist(name);
        setCreating(false);
        await refreshPlaylists();
        setView({ kind: "playlist", id });
      } catch (e) {
        setBanner(`Couldn't create playlist — ${friendlyError(e)}`);
      }
    },
    [refreshPlaylists],
  );

  const onRename = useCallback(
    async (name: string) => {
      if (view.kind !== "playlist") return;
      try {
        await renamePlaylist(view.id, name);
        setRenaming(false);
        await refreshPlaylists();
      } catch (e) {
        setBanner(`Rename failed — ${friendlyError(e)}`);
      }
    },
    [view, refreshPlaylists],
  );

  const onImportM3u = useCallback(async () => {
    const path = await pickM3uFile();
    if (!path) return;
    try {
      const id = await importM3u(path);
      setNotice("Playlist imported");
      await refreshPlaylists();
      setView({ kind: "playlist", id });
    } catch (e) {
      setBanner(`Import failed — ${friendlyError(e)}`);
    }
  }, [refreshPlaylists]);

  const onExport = useCallback(async () => {
    if (view.kind !== "playlist") return;
    const current = (playlists ?? []).find((p) => p.id === view.id);
    const picked = await pickM3uSave(`${current?.name ?? "playlist"}.m3u`);
    if (!picked) return;
    try {
      await exportM3u(view.id, picked);
      setNotice("Playlist exported");
    } catch (e) {
      setBanner(`Export failed — ${friendlyError(e)}`);
    }
  }, [view, playlists]);

  const onDelete = useCallback(() => {
    // Deleting a playlist is destructive, so it asks in the app's own modal
    // instead of a native window.confirm (issue #16).
    if (view.kind !== "playlist") return;
    setDeleteTarget((playlists ?? []).find((p) => p.id === view.id) ?? null);
  }, [view, playlists]);

  const confirmDelete = useCallback(async () => {
    if (!deleteTarget) return;
    const target = deleteTarget;
    setDeleteTarget(null);
    try {
      await deletePlaylist(target.id);
      setView({ kind: "playlists" });
      await refreshPlaylists();
    } catch (e) {
      setBanner(`Delete failed — ${friendlyError(e)}`);
    }
  }, [deleteTarget, refreshPlaylists]);

  const onRemoveFromDetail = useCallback(
    async (track: Track) => {
      if (view.kind !== "playlist") return;
      try {
        await removeFromPlaylist(view.id, track.id);
        await refreshPlaylists();
      } catch (e) {
        setBanner(`Couldn't remove track — ${friendlyError(e)}`);
      }
    },
    [view, refreshPlaylists],
  );

  const onReorderPlaylist = useCallback(
    async (from: number, to: number) => {
      if (view.kind !== "playlist" || !plDetail) return;
      // Same filter the list shows, recomputed here so the handler does not
      // depend on a value declared further down the render body.
      const visible = plDetail.tracks.filter((t) => matches(t, query));
      const moved = visible[from];
      const target = visible[to];
      if (!moved || !target) return;
      // `visible` may be a filtered subset, so the move is expressed on track
      // ids — "put the dragged track where the hovered one was" — and applied
      // to the full playlist order.
      const full = plDetail.tracks;
      const fromPos = full.findIndex((t) => t.id === moved.id);
      const toPos = full.findIndex((t) => t.id === target.id);
      if (fromPos < 0 || toPos < 0 || fromPos === toPos) return;
      const next = [...full];
      const [item] = next.splice(fromPos, 1);
      next.splice(toPos, 0, item);
      try {
        await reorderPlaylist(view.id, next.map((t) => t.id));
        await refreshPlaylists();
      } catch (e) {
        setBanner(`Reorder failed — ${friendlyError(e)}`);
      }
    },
    [view, plDetail, query, refreshPlaylists],
  );

  const onReorderQueue = useCallback(async (from: number, to: number) => {
    try {
      await reorderQueue(from, to);
      setQueue(await getQueue());
    } catch (e) {
      setBanner(`Reorder failed — ${friendlyError(e)}`);
    }
  }, []);

  const onRemoveFromQueue = useCallback(async (position: number) => {
    try {
      await removeFromQueue(position);
      setQueue(await getQueue());
    } catch (e) {
      setBanner(`Couldn't remove track — ${friendlyError(e)}`);
    }
  }, []);

  const onClearQueue = useCallback(async () => {
    try {
      await clearQueue();
      setQueue([]);
    } catch (e) {
      setBanner(`Couldn't clear the queue — ${friendlyError(e)}`);
    }
  }, []);

  const onSaveQueue = useCallback(
    async (name: string) => {
      try {
        const id = await saveQueueAsPlaylist(name);
        setSaveQueueOpen(false);
        setNotice("Queue saved as playlist");
        await refreshPlaylists();
        setView({ kind: "playlist", id });
      } catch (e) {
        setBanner(`Couldn't save queue — ${friendlyError(e)}`);
      }
    },
    [refreshPlaylists],
  );

  const addTrackToPlaylist = useCallback(
    async (playlistId: number) => {
      const t = addTarget;
      if (!t) return;
      try {
        await addToPlaylist(playlistId, t.id);
        setNotice(`Added “${t.title}” to playlist`);
        setAddTarget(null);
        await refreshPlaylists();
      } catch (e) {
        setBanner(`Couldn't add track — ${friendlyError(e)}`);
      }
    },
    [addTarget, refreshPlaylists],
  );

  const addTrackNewPlaylist = useCallback(
    async (name: string) => {
      const t = addTarget;
      if (!t) return;
      try {
        const id = await createPlaylist(name);
        await addToPlaylist(id, t.id);
        setNotice(`Created playlist with “${t.title}”`);
        setAddTarget(null);
        await refreshPlaylists();
        setView({ kind: "playlist", id });
      } catch (e) {
        setBanner(`Couldn't add track — ${friendlyError(e)}`);
      }
    },
    [addTarget, refreshPlaylists],
  );

  const onScan = useCallback(async () => {
    setBanner(null);
    setNotice(null);
    setScanNote(null);
    const folder = await pickFolder();
    if (!folder) return;
    try {
      setScanning(true);
      setScanProg({ totalFiles: 0, scanned: 0, added: 0, updated: 0, skipped: 0, removed: 0, errors: 0 });
      await scanFolder(folder);
    } catch (e) {
      setScanning(false);
      setBanner(`Couldn't start a scan — ${friendlyError(e)}`);
    }
  }, []);

  const onAddFiles = useCallback(async () => {
    setBanner(null);
    setNotice(null);
    setScanNote(null);
    const files = await pickFiles();
    if (!files || files.length === 0) return;
    try {
      setAdding(true);
      const report = await addFiles(files);
      const noun = report.added === 1 ? "file" : "files";
      setScanNote(
        `Added ${report.added.toLocaleString()} ${noun}${report.errors > 0 ? ` · ${report.errors} skipped` : ""}`,
      );
      setRefreshKey((k) => k + 1); // bring the new rows into the list
    } catch (e) {
      setBanner(`Couldn't add files — ${friendlyError(e)}`);
    } finally {
      setAdding(false);
    }
  }, []);

  const retryLoad = useCallback(() => {
    setStatus("loading");
    setLoadError(null);
    setQuery("");
  }, []);

  const showing = tracks ?? [];
  const progressPct =
    scanProg && scanProg.totalFiles > 0
      ? Math.min(100, Math.round((scanProg.scanned / scanProg.totalFiles) * 100))
      : 0;

  // ---- browse views: group grid / group detail, derived from the library ----
  const gridKind =
    view.kind === "albums" || view.kind === "artists" || view.kind === "folders"
      ? view.kind
      : null;
  const groupKind: GroupKind | null =
    view.kind === "album" || view.kind === "artist" || view.kind === "folder" ? view.kind : null;
  const groupKey: string | null = groupKind ? (view as { key: string }).key : null;
  const groups = useMemo(
    () =>
      gridKind
        ? groupBy(showing, gridKind === "albums" ? "album" : gridKind === "artists" ? "artist" : "folder")
        : [],
    [gridKind, showing],
  );
  const groupTracks = useMemo(
    () =>
      groupKind && groupKey ? showing.filter((t) => groupKeyOf(t, groupKind) === groupKey) : null,
    [groupKind, groupKey, showing],
  );
  // Folder browse tree (M4 slice 3). Derived from `showing` (search-filtered)
  // for consistency with the other browse grids.
  const folderTree = useMemo(
    () => (gridKind === "folders" || groupKind === "folder" ? buildFolderTree(showing) : null),
    [gridKind, groupKind, showing],
  );
  const folderChildren = useMemo(
    () =>
      folderTree && groupKind === "folder" && groupKey
        ? [...folderTree.stats.keys()]
            .filter((d) => d !== groupKey && parentOf(d) === groupKey)
            .sort(folderNameCompare)
        : null,
    [folderTree, groupKind, groupKey],
  );

  const isGrid = gridKind !== null;
  const isPlaylists = view.kind === "playlists";
  const isPlaylistDetail = view.kind === "playlist";
  const isQueue = view.kind === "queue";
  const currentPlaylist = isPlaylistDetail
    ? (playlists ?? []).find((p) => p.id === (view as { id: number }).id) ?? null
    : null;
  const plName = currentPlaylist?.name ?? plDetail?.name ?? "Playlist";
  const filteredPlTracks =
    isPlaylistDetail && plDetail ? plDetail.tracks.filter((t) => matches(t, query)) : null;
  const ready = status === "ready" && tracks !== null;
  const hasQuery = query.trim() !== "";
  // Onboarding ("Your music lives here") is only for a genuinely empty
  // library — never for a search that returned nothing.
  const isEmpty = ready
    ? isPlaylists
      ? playlists !== null && playlists.length === 0
      : isPlaylistDetail
        ? plDetail !== null && plDetail.tracks.length === 0 && !hasQuery
        : isQueue
          ? false // the queue renders its own empty state below
          : !hasQuery && (isGrid ? groups.length === 0 : showing.length === 0)
    : false;
  // A genre/decade filter narrows just like typing does, so the empty state
  // has to account for it too (issue #20).
  const hasFilter = genre !== null || decade !== null;
  const clearFilters = useCallback(() => {
    setGenre(null);
    setDecade(null);
  }, []);
  // A search/filter matched nothing: distinct from both the onboarding empty
  // state and an empty playlist.
  const noResults =
    ready &&
    (hasQuery || hasFilter) &&
    (isPlaylistDetail
      ? (filteredPlTracks?.length ?? 0) === 0
      : !isQueue && !isPlaylists && (isGrid ? groups.length === 0 : showing.length === 0));
  const activeTracks = filteredPlTracks ?? groupTracks ?? showing;
  // The query only filters views that honour it: the queue and the playlists
  // grid ignore it, so the box is hidden there instead of typing into nothing
  // (issue #16).
  const searchApplies = !isQueue && !isPlaylists;

  const onPlay = useCallback(
    (index: number) => {
      if (index < 0 || index >= activeTracks.length) return;
      void playTracks(activeTracks, index);
    },
    [activeTracks],
  );

  // ---- menus (issue #36) ----
  const menu = menuOf(view);
  const tab = tabOf(view);
  // Where the Library menu goes back to after visiting another one.
  const lastLibrary = useRef<View>({ kind: "songs" });
  useEffect(() => {
    if (tabOf(view)) lastLibrary.current = view;
  }, [view]);

  const navigate = useCallback(
    (to: MenuId) => {
      setNowPlaying(false);
      if (to !== "library") {
        setView({ kind: to });
      } else if (tab === null) {
        setView(lastLibrary.current);
      } else if (!nowPlaying) {
        // Already in the Library: go up from an album, folder… to its tab.
        setView({ kind: tab });
      }
    },
    [tab, nowPlaying],
  );
  const toggleNowPlaying = useCallback(() => setNowPlaying((on) => !on), []);
  // The queue is a page until it becomes a panel of the player bar (issue #37).
  const queueOpen = view.kind === "queue" && !nowPlaying;
  const toggleQueue = useCallback(() => {
    setNowPlaying(false);
    setView(queueOpen ? lastLibrary.current : { kind: "queue" });
  }, [queueOpen]);

  // A page and the track list inside it scroll separately.
  const scrollKey = viewKey(view);
  const listKey = `${scrollKey} list`;
  const detailTitle =
    groupKind === "folder" && groupKey ? nameOfDir(groupKey) : (groupKey ?? "");
  // Now Playing is a full content surface of its own (issue #10): big art and
  // lyrics, no search box. The sidebar and player bar stay put around it.
  if (nowPlaying) {
    return (
      <Shell
        playerState={playerState}
        menu={menu}
        onNavigate={navigate}
        nowPlaying={nowPlaying}
        onToggleNowPlaying={toggleNowPlaying}
        queueOpen={queueOpen}
        onToggleQueue={toggleQueue}
      >
        <NowPlaying state={playerState} onClose={() => setNowPlaying(false)} />
      </Shell>
    );
  }
  // The other menus are surfaces of their own: no library toolbar, no list.
  if (
    view.kind === "home" ||
    view.kind === "repo" ||
    view.kind === "search" ||
    view.kind === "settings"
  ) {
    return (
      <Shell
        playerState={playerState}
        menu={menu}
        onNavigate={navigate}
        nowPlaying={nowPlaying}
        onToggleNowPlaying={toggleNowPlaying}
        queueOpen={queueOpen}
        onToggleQueue={toggleQueue}
      >
        {view.kind === "settings" ? <Settings /> : <ComingSoon page={view.kind} />}
      </Shell>
    );
  }
  const pageTitle = isQueue
    ? "Queue"
    : isPlaylistDetail
      ? plName
      : groupKind
        ? detailTitle
        : "Library";
  const count = isGrid
    ? groups.length
    : isPlaylists
      ? playlists?.length ?? 0
      : isPlaylistDetail
        ? filteredPlTracks?.length ?? 0
        : isQueue
          ? queue?.length ?? 0
          : groupKind && groupTracks
            ? groupTracks.length
            : showing.length;

  return (
    <Shell
      playerState={playerState}
      menu={menu}
      onNavigate={navigate}
      nowPlaying={nowPlaying}
      onToggleNowPlaying={toggleNowPlaying}
      queueOpen={queueOpen}
      onToggleQueue={toggleQueue}
    >
      <div className="toolbar">
        <div className="toolbar-title">
          {(groupKind || isPlaylistDetail) && (
            <button
              type="button"
              className="back-btn"
              aria-label={
                isPlaylistDetail
                  ? "Back to Playlists"
                  : `Back to ${groupKind === "album" ? "Albums" : groupKind === "artist" ? "Artists" : "Folders"}`
              }
              title="Back"
              onClick={() =>
                isPlaylistDetail
                  ? setView({ kind: "playlists" })
                  : setView({ kind: groupKind === "album" ? "albums" : groupKind === "artist" ? "artists" : "folders" })
              }
            >
              <BackIcon />
            </button>
          )}
          {groupKind === "folder" && groupKey ? (
            <>
              <h1 className="visually-hidden">{pageTitle}</h1>
              <FolderCrumb
                path={groupKey}
                onNavigate={(dir) => setView({ kind: "folder", key: dir })}
              />
            </>
          ) : (
            <h1>{pageTitle}</h1>
          )}
          {(tracks !== null || isPlaylists || isPlaylistDetail) && !isEmpty && (
            <span className="count">{count.toLocaleString()}</span>
          )}
        </div>
        <div className="toolbar-actions">
          {searchApplies && (
            <label className="search">
              <span className="visually-hidden">Search your library</span>
              <MagnifyingGlass className="search-ico" size={16} aria-hidden="true" />
              <input
                type="search"
                placeholder="Search songs, artists, albums…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
          )}
          <button
            className="btn-ghost"
            onClick={() => void onAddFiles()}
            disabled={scanning || adding}
          >
            {adding ? "Adding…" : "Add files"}
          </button>
          <button className="btn-primary" onClick={onScan} disabled={scanning || adding}>
            {scanning ? "Scanning…" : "Add folder"}
          </button>
          {isPlaylists && (
            <>
              {creating ? (
                <InlineName
                  initial=""
                  placeholder="Playlist name…"
                  onSave={(n) => void createNew(n)}
                  onCancel={() => setCreating(false)}
                />
              ) : (
                <button
                  className="btn-ghost"
                  onClick={() => setCreating(true)}
                  disabled={scanning || adding}
                >
                  New playlist
                </button>
              )}
              <button
                className="btn-ghost"
                onClick={() => void onImportM3u()}
                disabled={scanning || adding}
              >
                Import .m3u
              </button>
            </>
          )}
          {isPlaylistDetail && currentPlaylist && (
            <>
              {renaming ? (
                <InlineName
                  initial={currentPlaylist.name}
                  onSave={(n) => void onRename(n)}
                  onCancel={() => setRenaming(false)}
                />
              ) : (
                <button
                  className="btn-ghost"
                  onClick={() => setRenaming(true)}
                  disabled={scanning || adding}
                >
                  Rename
                </button>
              )}
              <button className="btn-ghost" onClick={() => void onExport()}>
                Export
              </button>
              <button className="btn-danger" onClick={() => void onDelete()}>
                Delete
              </button>
            </>
          )}
          {isQueue && (queue?.length ?? 0) > 0 && (
            <>
              {saveQueueOpen ? (
                <InlineName
                  initial=""
                  placeholder="Playlist name…"
                  onSave={(n) => void onSaveQueue(n)}
                  onCancel={() => setSaveQueueOpen(false)}
                />
              ) : (
                <button
                  className="btn-ghost"
                  onClick={() => setSaveQueueOpen(true)}
                >
                  Save as playlist
                </button>
              )}
              <button className="btn-danger" onClick={() => void onClearQueue()}>
                Clear queue
              </button>
            </>
          )}
        </div>
      </div>

      {!isQueue && (
        <div className="library-bar">
          {view.kind === tab && (
            <nav className="tabs" aria-label="Library sections">
              {LIBRARY_TABS.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  className={`tab${t.id === tab ? " on" : ""}`}
                  aria-current={t.id === tab ? "page" : undefined}
                  onClick={() => setView({ kind: t.id })}
                >
                  {t.label}
                </button>
              ))}
            </nav>
          )}
          {searchApplies && (genres.length > 0 || decades.length > 0) && (
            <div className="filter-bar" role="group" aria-label="Filter and sort the library">
              {genres.length > 0 && (
                <label className="filter-ctl">
                  <FunnelSimple size={14} aria-hidden="true" />
                  <span className="visually-hidden">Filter by genre</span>
                  <select
                    value={genre ?? ""}
                    aria-label="Filter by genre"
                    onChange={(e) => setGenre(e.target.value || null)}
                  >
                    <option value="">All genres</option>
                    {genres.map((g) => (
                      <option key={g} value={g}>
                        {g}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {decades.length > 0 && (
                <label className="filter-ctl">
                  <span className="visually-hidden">Filter by decade</span>
                  <select
                    value={decade ?? ""}
                    aria-label="Filter by decade"
                    onChange={(e) => setDecade(e.target.value ? Number(e.target.value) : null)}
                  >
                    <option value="">All years</option>
                    {decades.map((d) => (
                      <option key={d} value={d}>
                        {d}s
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <label className="filter-ctl">
                <ArrowsDownUp size={14} aria-hidden="true" />
                <span className="visually-hidden">Sort tracks by</span>
                <select
                  value={sort}
                  aria-label="Sort tracks by"
                  onChange={(e) => setSort(e.target.value as TrackSort)}
                >
                  {SORT_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
              {hasFilter && (
                <button className="btn-ghost" onClick={clearFilters}>
                  Clear filters
                </button>
              )}
            </div>
          )}
        </div>
      )}

      {scanning && scanProg && (
        <div className="progress" role="status" aria-label="Scanning your music folder">
          <div className="progress-bar">
            <div className="progress-fill" style={{ transform: `scaleX(${progressPct / 100})` }} />
          </div>
          <span className="progress-label">
            Scanning… {scanProg.scanned.toLocaleString()}
            {scanProg.totalFiles > 0
              ? ` of ${scanProg.totalFiles.toLocaleString()} files`
              : " files"}
          </span>
        </div>
      )}

      {scanNote && (
        <p className="scan-note">
          Scan finished — {scanNote}
          {query.trim() !== "" && " · showing results for “" + query.trim() + "”"}
        </p>
      )}
      {playerError && (
        <div className="banner error" role="alert">
          <span>{playerError}</span>
          <button className="btn-ghost" onClick={() => setPlayerError(null)}>
            Dismiss
          </button>
        </div>
      )}
      {banner && (
        <div className="banner error" role="alert">
          <span>{banner}</span>
          <button className="btn-ghost" onClick={() => setBanner(null)}>
            Dismiss
          </button>
        </div>
      )}
      {notice && (
        <div className="banner notice" role="status">
          <span>{notice}</span>
        </div>
      )}

      {!isGrid && !isPlaylists && !(groupKind === "folder" && (folderChildren?.length ?? 0) > 0) &&
        (isQueue ? (
          <div className="queue-head">
            <span aria-hidden="true" />
            <span aria-hidden="true" />
            <span>Title</span>
            <span className="queue-head-dur">Time</span>
          </div>
        ) : (
          <div className="track-head">
            <span aria-hidden="true" />
            <span>Title</span>
            <span className="track-head-dur">Time</span>
          </div>
        ))}

      <ScrollArea key={scrollKey} memoryKey={scrollKey}>
        {status === "loading" && tracks === null ? (
          <Skeleton count={16} />
        ) : (isPlaylists && playlists === null) || (isPlaylistDetail && plDetail === null) ? (
          <Skeleton count={12} />
        ) : isEmpty && isPlaylists ? (
          <div className="empty">
            <img className="empty-mark" src={iwaksMark} alt="" />
            <h2>No playlists yet</h2>
            <p>Create a playlist, or import an .m3u file from disk.</p>
            <div className="empty-actions">
              <button className="btn-primary" onClick={() => setCreating(true)}>
                New playlist
              </button>
              <button className="btn-ghost" onClick={() => void onImportM3u()}>
                Import .m3u
              </button>
            </div>
          </div>
        ) : isEmpty && isPlaylistDetail ? (
          <div className="empty">
            <h2>This playlist is empty</h2>
            <p>Use the “+” button next to any song to add it here.</p>
          </div>
        ) : isQueue && queue === null ? (
          <Skeleton count={10} />
        ) : isQueue && queue !== null && queue.length === 0 ? (
          <div className="empty">
            <img className="empty-mark" src={iwaksMark} alt="" />
            <h2>The queue is empty</h2>
            <p>
              Start playing anything to build your session queue — then reorder
              it here, or save it as a playlist.
            </p>
          </div>
        ) : isQueue && queue ? (
          <QueueList
            tracks={queue}
            playingPath={playerState?.current?.path ?? null}
            onReorder={(from, to) => void onReorderQueue(from, to)}
            onRemove={(position) => void onRemoveFromQueue(position)}
          />
        ) : noResults ? (
          <NoResultsState
            query={query}
            filtered={hasFilter}
            onClearQuery={() => setQuery("")}
            onClearFilters={clearFilters}
          />
        ) : isEmpty ? (
          <OnboardingState scanning={scanning} onScan={onScan} />
        ) : loadError || status === "error" ? (
          <div className="error-state">
            <h2>Couldn't load your library</h2>
            <p>{loadError ?? "Something went wrong while reading the database."}</p>
            <button className="btn-primary" onClick={retryLoad}>
              Try again
            </button>
          </div>
        ) : isPlaylists ? (
          <div className="group-grid">
            {(playlists ?? []).map((p) => (
              <button
                key={p.id}
                type="button"
                className="group-card playlist-card"
                onClick={() => setView({ kind: "playlist", id: p.id })}
              >
                <span className="playlist-art" aria-hidden="true">
                  <ListBullets size={30} aria-hidden="true" />
                </span>
                <span className="group-name">{p.name}</span>
                <span className="group-sub">
                  {p.trackCount.toLocaleString()} {p.trackCount === 1 ? "song" : "songs"}
                </span>
              </button>
            ))}
          </div>
        ) : isPlaylistDetail && filteredPlTracks ? (
          <TrackList
            key={listKey}
            scrollKey={listKey}
            tracks={filteredPlTracks}
            playingPath={playerState?.current?.path ?? null}
            onPlay={onPlay}
            onEdit={(t) => setEditTarget(t)}
            onRemove={(t) => void onRemoveFromDetail(t)}
            onReorder={(from, to) => void onReorderPlaylist(from, to)}
          />
        ) : gridKind === "folders" && folderTree ? (
          <div className="group-grid">
            {folderTree.roots.map((dir) => {
              const s = folderTree.stats.get(dir)!;
              return (
                <button
                  key={dir}
                  type="button"
                  className="group-card"
                  title={dir}
                  onClick={() => setView({ kind: "folder", key: dir })}
                >
                  <Cover track={s.cover} />
                  <span className="group-name">{nameOfDir(dir)}</span>
                  <span className="group-sub">
                    {s.direct} {s.direct === 1 ? "song" : "songs"}
                    {s.subfolder > 0
                      ? ` · ${s.subfolder} ${s.subfolder === 1 ? "subfolder" : "subfolders"}`
                      : ""}
                  </span>
                </button>
              );
            })}
          </div>
        ) : gridKind ? (
          <div className="group-grid">
            {groups.map((g) => (
              <button
                key={`${gridKind}-${g.key}`}
                type="button"
                className="group-card"
                title={g.key}
                onClick={() =>
                  setView(
                    gridKind === "albums"
                      ? { kind: "album", key: g.key }
                      : gridKind === "artists"
                        ? { kind: "artist", key: g.key }
                        : { kind: "folder", key: g.key },
                  )
                }
              >
                <Cover track={g.tracks[0]} />
                <span className="group-name">{g.label}</span>
                <span className="group-sub">
                  {g.sub}
                  {" · "}
                  {g.tracks.length.toLocaleString()} {g.tracks.length === 1 ? "song" : "songs"}
                </span>
              </button>
            ))}
          </div>
        ) : groupKind === "folder" && groupKey && folderTree ? (
          <FolderDetail
            children={folderChildren ?? []}
            stats={folderTree.stats}
            scrollKey={listKey}
            tracks={groupTracks ?? []}
            playingPath={playerState?.current?.path ?? null}
            noTracksNote={
              query.trim() === ""
                ? (folderChildren?.length ?? 0) > 0
                  ? "No tracks directly in this folder — music lives in the subfolders below."
                  : "No tracks in this folder."
                : "No tracks in this folder match your search."
            }
            onOpen={(dir) => setView({ kind: "folder", key: dir })}
            onPlay={onPlay}
            onAdd={(t) => setAddTarget(t)}
            onEdit={(t) => setEditTarget(t)}
          />
        ) : groupKind && groupTracks && groupTracks.length === 0 ? (
          <p className="scan-note">No tracks in this {groupKind} match your search.</p>
        ) : (
          <TrackList
            key={listKey}
            scrollKey={listKey}
            tracks={groupTracks ?? showing}
            playingPath={playerState?.current?.path ?? null}
            onPlay={onPlay}
            onAdd={(t) => setAddTarget(t)}
            onEdit={(t) => setEditTarget(t)}
          />
        )}
      </ScrollArea>

      {addTarget && (
        <div className="picker-backdrop" onClick={() => setAddTarget(null)}>
          <div
            className="picker"
            role="dialog"
            aria-modal="true"
            aria-label="Add to playlist"
            onClick={(e) => e.stopPropagation()}
          >
            <p className="picker-title">
              Add “{addTarget.title}” to…
            </p>
            <div className="picker-list">
              {(playlists ?? []).map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className="picker-item"
                  onClick={() => void addTrackToPlaylist(p.id)}
                >
                  <span>{p.name}</span>
                  <span className="count">{p.trackCount}</span>
                </button>
              ))}
              {(playlists?.length ?? 0) === 0 && (
                <p className="picker-empty">No playlists yet — create one below.</p>
              )}
            </div>
            <form
              className="picker-new"
              onSubmit={(e) => {
                e.preventDefault();
                if (plDraft.trim()) void addTrackNewPlaylist(plDraft.trim());
              }}
            >
              <input
                autoFocus
                value={plDraft}
                placeholder="New playlist name…"
                aria-label="New playlist name"
                onChange={(e) => setPlDraft(e.target.value)}
              />
              <button type="submit" className="btn-primary" disabled={!plDraft.trim()}>
                Create &amp; add
              </button>
            </form>
          </div>
        </div>
      )}

      {deleteTarget && (
        <div className="picker-backdrop" onClick={() => setDeleteTarget(null)}>
          <div
            className="picker"
            role="dialog"
            aria-modal="true"
            aria-label="Delete playlist"
            onClick={(e) => e.stopPropagation()}
          >
            <p className="picker-title">Delete “{deleteTarget.name}”?</p>
            <p className="picker-empty">
              {deleteTarget.trackCount === 1
                ? "Its 1 track stays in your library — only the playlist entry is removed."
                : `Its ${deleteTarget.trackCount.toLocaleString()} tracks stay in your library — only the playlist entries are removed.`}
            </p>
            <div className="picker-new">
              <button
                type="button"
                className="btn-ghost"
                onClick={() => setDeleteTarget(null)}
              >
                Cancel
              </button>
              <button type="button" className="btn-danger" onClick={() => void confirmDelete()}>
                Delete playlist
              </button>
            </div>
          </div>
        </div>
      )}

      {editTarget && (
        <TagEditor
          track={editTarget}
          onCancel={() => setEditTarget(null)}
          onSaved={() => {
            setEditTarget(null);
            setRefreshKey((k) => k + 1);
            if (view.kind === "playlist") void refreshPlaylists();
          }}
        />
      )}
    </Shell>
  );
}

export default App;