import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import {
  addFiles,
  addToPlaylist,
  createPlaylist,
  deletePlaylist,
  exportM3u,
  getPlayerState,
  getPlaylistTracks,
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
  scanFolder,
  searchTracks,
} from "./api";
import "./App.css";
import { friendlyError, scanSummary } from "./format";
import {
  arrangementOf,
  isArrangements,
  sortGroups,
  sortInside,
  sortTracks,
  SORTS,
  trackSortOf,
  type Arrangement,
  type Arrangements,
  type SortId,
} from "./arrange";
import { Card, Cards, Mosaic } from "./Card";
import { Cover } from "./Cover";
import { DeleteDialog } from "./DeleteDialog";
import { DetailHead } from "./DetailHead";
import { NoResultsState, OnboardingState } from "./EmptyStates";
import { FolderCrumb, FolderDetail } from "./FolderViews";
import { Home } from "./Home";
import { InlineName } from "./InlineName";
import { NewPlaylistDialog } from "./NewPlaylistDialog";
import { NowPlaying } from "./NowPlaying";
import { PlaylistArt } from "./PlaylistArt";
import { RepoPage } from "./RepoPage";
import { ScrollArea } from "./scrollMemory";
import { SearchPage } from "./SearchPage";
import Settings from "./Settings";
import { Shell } from "./Shell";
import { SongMenu, type MenuItem } from "./SongMenu";
import { TagEditor } from "./TagEditor";
import { Skeleton, TrackList } from "./TrackList";
import {
  groupBy,
  groupKeyOf,
  matches,
  nameOfDir,
  rootFolders,
  sameGroup,
  subfolders,
  type Group,
  type GroupKind,
} from "./grouping";
import { isActive, useDownloads } from "./useDownloads";
import { useSearch } from "./useSearch";
import { useStored } from "./useStored";
import {
  LIBRARY_TABS,
  menuOf,
  tabOf,
  viewKey,
  type LibraryTab,
  type MenuId,
  type View,
} from "./views";
import {
  CaretLeft,
  FunnelSimple,
  ListBullets,
  MagnifyingGlass,
  MicrophoneStage,
  PencilSimple,
  Plus,
  SortAscending,
  SortDescending,
  SquaresFour,
  Trash,
  VinylRecord,
  X,
} from "@phosphor-icons/react";
import type { Playlist, PlayerState, ScanProgress, Track, TrackFilter, TrackSort } from "./types";
import iwaksMark from "./assets/iwaks-mark.png";

/** Seconds moved by the ← / → seek shortcuts. */
const SEEK_STEP = 10;

/** Debounced search-as-you-type hook, narrowed by the filter bar. A blank
 *  query returns the whole (filtered, sorted) library. */
function useTracks(
  query: string,
  filter: TrackFilter,
  sort: TrackSort,
  refreshKey: number,
) {
  const [state, setState] = useState<{
    tracks: Track[] | null;
    error: string | null;
    loading: boolean;
  }>({ tracks: null, error: null, loading: true });
  // Only typing is waited for; another order is wanted at once.
  const typed = useRef(query);
  useEffect(() => {
    let alive = true;
    setState((s) => ({ ...s, error: null, loading: true }));
    const pause = typed.current === query ? 0 : 180;
    typed.current = query;
    const timer = setTimeout(() => {
      const run = query.trim() === "" ? getTracks(filter, sort) : searchTracks(query, filter, sort);
      run
        .then((t) => {
          if (alive) setState({ tracks: t, error: null, loading: false });
        })
        // Keep the rows already on screen rather than throwing away the list
        // because one refetch failed.
        .catch((e) => {
          if (alive) setState((s) => ({ ...s, error: friendlyError(e), loading: false }));
        });
    }, pause);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
    // refreshKey: bump after scan/add so the list reflects new rows, or to try
    // again.
  }, [query, filter, sort, refreshKey]);
  return state;
}

/** Back arrow for toolbar title when browsing inside a group. */
function BackIcon() {
  return <CaretLeft size={15} aria-hidden="true" />;
}

function App() {
  const [query, setQuery] = useState("");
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
  const [view, setView] = useState<View>({ kind: "home" });
  // The album-art-first Now Playing surface (issue #10). Kept separate from
  // `view` so closing it returns to whatever the library was showing.
  const [nowPlaying, setNowPlaying] = useState(false);
  // Library narrowing + ordering (issues #20, #21). The filter object is
  // memoised so the query hook only refetches when a value really changes.
  const [genre, setGenre] = useState<string | null>(null);
  const [decade, setDecade] = useState<number | null>(null);
  const [arranged, setArranged] = useStored<Arrangements>("iwaks.library", {}, isArrangements);
  const tab = tabOf(view);
  // The other menus keep the order, so that coming back changes nothing.
  const lastTab = useRef<LibraryTab>("songs");
  if (tab) lastTab.current = tab;
  const place = view.kind === "playlist" ? "playlist" : lastTab.current;
  const { sort, reversed, layout } = arrangementOf(arranged, place);
  const arrange = (change: Partial<Arrangement>) =>
    setArranged({ ...arranged, [place]: { sort, reversed, layout, ...change } });
  const trackSort = trackSortOf(
    lastTab.current,
    arrangementOf(arranged, lastTab.current).sort,
  );
  const filter = useMemo<TrackFilter>(() => ({ genre, decade }), [genre, decade]);
  const [genres, setGenres] = useState<string[]>([]);
  const [decades, setDecades] = useState<number[]>([]);
  const {
    tracks,
    error: loadError,
    loading,
  } = useTracks(query, filter, trackSort, refreshKey);

  // ---- playlists (M4 slice 1) ----
  const [playlists, setPlaylists] = useState<Playlist[] | null>(null);
  const [plDetail, setPlDetail] = useState<{ name: string; tracks: Track[] } | null>(null);
  // Track awaiting a playlist choice (the "+" button on a row).
  const [addTarget, setAddTarget] = useState<Track | null>(null);
  // Track whose tags are being edited (the pencil button on a row).
  const [editTarget, setEditTarget] = useState<Track | null>(null);
  const [songMenu, setSongMenu] = useState<{ track: Track; x: number; y: number } | null>(null);
  // Song whose file is about to go to the Recycle Bin.
  const [deleteSong, setDeleteSong] = useState<Track | null>(null);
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
    if (!scanNote) return;
    const t = setTimeout(() => setScanNote(null), 10_000);
    return () => clearTimeout(t);
  }, [scanNote]);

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
      const { id, matched, skipped } = await importM3u(path);
      const songs = (n: number) => `${n.toLocaleString()} ${n === 1 ? "song" : "songs"}`;
      if (skipped === 0) {
        setNotice(`Playlist imported with ${songs(matched)}`);
      } else {
        // Stays until dismissed: the playlist is not what the file says.
        setBanner(
          `Imported ${songs(matched)}. Left out ${songs(skipped)} that ${skipped === 1 ? "is" : "are"} not in your library.`,
        );
      }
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

  const retryLoad = useCallback(() => setRefreshKey((k) => k + 1), []);

  const showing = useMemo(() => {
    const all = tracks ?? [];
    return view.kind === "songs" && reversed ? [...all].reverse() : all;
  }, [tracks, view.kind, reversed]);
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
  const groups = useMemo(() => {
    if (!gridKind) return [];
    const kind: GroupKind =
      gridKind === "albums" ? "album" : gridKind === "artists" ? "artist" : "folder";
    const all = groupBy(showing, kind);
    return sortGroups(kind === "folder" ? rootFolders(all) : all, sort, reversed);
  }, [gridKind, showing, sort, reversed]);
  const groupTracks = useMemo(
    () =>
      groupKind && groupKey
        ? sortInside(
            showing.filter((t) => sameGroup(groupKeyOf(t, groupKind), groupKey)),
            groupKind,
          )
        : null,
    [groupKind, groupKey, showing],
  );
  const folderChildren = useMemo(
    () =>
      groupKind === "folder" && groupKey
        ? sortGroups(subfolders(groupBy(showing, "folder"), groupKey), "name", false)
        : [],
    [groupKind, groupKey, showing],
  );
  const shownPlaylists = useMemo(() => {
    const name = query.trim().toLowerCase();
    const found = (playlists ?? [])
      .filter((p) => p.name.toLowerCase().includes(name))
      .sort((a, b) => b.id - a.id)
      .map((p) => ({ ...p, label: p.name, sub: "", year: null, count: p.trackCount }));
    return sortGroups(found, sort, reversed);
  }, [playlists, query, sort, reversed]);

  const openSongMenu = useCallback((track: Track, e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const button = e.type === "contextmenu" ? null : e.currentTarget.getBoundingClientRect();
    setSongMenu({
      track,
      x: button ? button.right : e.clientX,
      y: button ? button.bottom : e.clientY,
    });
  }, []);
  const closeSongMenu = useCallback(() => setSongMenu(null), []);

  // Up to thousands of cards, and the player state changes ten times a second:
  // built only when what they show changes.
  const playingNow =
    playerState && !playerState.paused && !playerState.stopped
      ? (playerState.current?.path ?? null)
      : null;
  const loadedPath = playerState && !playerState.stopped ? playerState.current?.path : null;
  const songCards = useCallback(
    (list: Track[], key: string) => (
      <Cards count={list.length} layout="grid" memoryKey={key}>
        {(i) => {
          const t = list[i];
          const play = () =>
            void (t.path === loadedPath ? playerTogglePlay() : playTracks(list, i));
          return (
            <Card
              key={t.id}
              title={t.title}
              sub={t.artist ?? "Unknown artist"}
              art={<Cover track={t} />}
              playing={t.path === playingNow}
              onOpen={play}
              onPlay={play}
              onMenu={(e) => openSongMenu(t, e)}
            />
          );
        }}
      </Cards>
    ),
    [loadedPath, playingNow, openSongMenu],
  );
  const grid = useMemo(() => {
    if (view.kind === "playlists") {
      return (
        <Cards count={shownPlaylists.length} layout={layout} memoryKey="playlists">
          {(i) => {
            const p = shownPlaylists[i];
            return (
              <Card
                key={p.id}
                title={p.name}
                sub={`${p.trackCount.toLocaleString()} ${p.trackCount === 1 ? "song" : "songs"}`}
                art={<PlaylistArt playlist={p} />}
                layout={layout}
                onOpen={() => setView({ kind: "playlist", id: p.id })}
                onPlay={
                  p.trackCount > 0
                    ? () =>
                        void getPlaylistTracks(p.id).then((list) => {
                          if (list?.length) void playTracks(list, 0);
                        })
                    : undefined
                }
              />
            );
          }}
        </Cards>
      );
    }
    if (view.kind === "songs" && layout === "grid") return songCards(showing, "songs");
    if (!gridKind) return null;
    const kind: GroupKind =
      gridKind === "albums" ? "album" : gridKind === "artists" ? "artist" : "folder";
    return (
      <Cards key={gridKind} count={groups.length} layout={layout} memoryKey={gridKind}>
        {(i) => {
          const g: Group = groups[i];
          return (
            <Card
              key={g.key}
              title={g.label}
              sub={kind === "album" && g.year ? `${g.year} · ${g.sub}` : g.sub}
              hint={g.key}
              round={kind === "artist"}
              art={<Cover track={g.tracks[0]} />}
              layout={layout}
              onOpen={() => setView({ kind, key: g.key })}
              onPlay={() => void playTracks(sortInside(g.tracks, kind), 0)}
            />
          );
        }}
      </Cards>
    );
  }, [view.kind, gridKind, groups, layout, shownPlaylists, showing, songCards]);

  const isGrid = gridKind !== null;
  const isPlaylists = view.kind === "playlists";
  const isPlaylistDetail = view.kind === "playlist";
  const currentPlaylist = isPlaylistDetail
    ? (playlists ?? []).find((p) => p.id === (view as { id: number }).id) ?? null
    : null;
  const plName = currentPlaylist?.name ?? plDetail?.name ?? "Playlist";
  const filteredPlTracks = useMemo(
    () =>
      isPlaylistDetail && plDetail
        ? sortTracks(
            plDetail.tracks.filter((t) => matches(t, query)),
            sort,
            reversed,
          )
        : null,
    [isPlaylistDetail, plDetail, query, sort, reversed],
  );
  const mix = view.kind === "mix" ? view : null;
  // Playlists do not come from the track list, so its state does not matter.
  const needsTracks = !isPlaylists && !isPlaylistDetail && !mix;
  const ready = !needsTracks || tracks !== null;
  const hasQuery = query.trim() !== "";
  // Onboarding ("Your music lives here") is only for a genuinely empty
  // library — never for a search that returned nothing.
  const isEmpty = mix
    ? false
    : ready
    ? isPlaylists
      ? playlists !== null && playlists.length === 0
      : isPlaylistDetail
        ? plDetail !== null && plDetail.tracks.length === 0 && !hasQuery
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
    !mix &&
    (isPlaylistDetail
      ? hasQuery && plDetail !== null && filteredPlTracks?.length === 0
      : isPlaylists
        ? hasQuery && playlists !== null && shownPlaylists.length === 0
        : (hasQuery || hasFilter) && (isGrid ? groups.length === 0 : showing.length === 0));
  const activeTracks = mix?.tracks ?? filteredPlTracks ?? groupTracks ?? showing;
  const onPlay = useCallback(
    (index: number) => {
      if (index < 0 || index >= activeTracks.length) return;
      void playTracks(activeTracks, index);
    },
    [activeTracks],
  );

  // ---- menus (issue #36) ----
  const menu = menuOf(view);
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
  // A search or filter left on in the Library could hide what was clicked.
  const openFromHome = useCallback(
    (to: View) => {
      setQuery("");
      clearFilters();
      setView(to);
    },
    [clearFilters],
  );
  const onSongDeleted = useCallback(
    (track: Track) => {
      setDeleteSong(null);
      setNotice(`“${track.title}” is in the Recycle Bin`);
      setRefreshKey((k) => k + 1);
      setView((v) =>
        v.kind === "mix" ? { ...v, tracks: v.tracks.filter((t) => t.id !== track.id) } : v,
      );
      if (view.kind !== "mix") void refreshPlaylists();
    },
    [view.kind, refreshPlaylists],
  );
  const menuItems = (track: Track): MenuItem[] => {
    const items: MenuItem[] = [
      { label: "Add to playlist", icon: Plus, run: () => setAddTarget(track) },
    ];
    if (view.kind === "playlist") {
      items.push({
        label: "Remove from this playlist",
        icon: X,
        run: () => void onRemoveFromDetail(track),
      });
    }
    if (track.album && view.kind !== "album") {
      items.push({
        label: "Go to album",
        icon: VinylRecord,
        run: () => openFromHome({ kind: "album", key: groupKeyOf(track, "album") }),
      });
    }
    if (track.artist && view.kind !== "artist") {
      items.push({
        label: "Go to artist",
        icon: MicrophoneStage,
        run: () => openFromHome({ kind: "artist", key: groupKeyOf(track, "artist") }),
      });
    }
    items.push(
      { label: "Edit tags", icon: PencilSimple, run: () => setEditTarget(track) },
      { label: "Delete song", icon: Trash, danger: true, run: () => setDeleteSong(track) },
    );
    return items;
  };
  const search = useSearch();
  const downloads = useDownloads(useCallback(() => setRefreshKey((k) => k + 1), []));
  const downloading = downloads.items.filter(isActive).length;
  const toggleNowPlaying = useCallback(() => setNowPlaying((on) => !on), []);

  // A page and the track list inside it scroll separately.
  const scrollKey = viewKey(view);
  const listKey = `${scrollKey} list`;
  const detailTitle =
    groupKind === "folder" && groupKey ? nameOfDir(groupKey) : (groupKey ?? "");
  // Questions about a song or playlist, asked from any page.
  const dialogs = (
    <>
      {creating && (
        <NewPlaylistDialog onCreate={(n) => void createNew(n)} onClose={() => setCreating(false)} />
      )}
      {songMenu && (
        <SongMenu
          title={songMenu.track.title}
          x={songMenu.x}
          y={songMenu.y}
          items={menuItems(songMenu.track)}
          onClose={closeSongMenu}
        />
      )}
      {deleteSong && (
        <DeleteDialog
          track={deleteSong}
          onDeleted={() => onSongDeleted(deleteSong)}
          onClose={() => setDeleteSong(null)}
        />
      )}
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
    </>
  );
  const shell = (page: ReactNode) => (
    <Shell
      playerState={playerState}
      view={view}
      menu={menu}
      playlists={playlists ?? []}
      downloading={downloading}
      onNavigate={navigate}
      onOpen={(to) => {
        setNowPlaying(false);
        openFromHome(to);
      }}
      onNewPlaylist={() => setCreating(true)}
      nowPlaying={nowPlaying}
      onToggleNowPlaying={toggleNowPlaying}
      onQueueSaved={refreshPlaylists}
    >
      {page}
      {dialogs}
    </Shell>
  );
  // Now Playing is a full content surface of its own (issue #10): big art and
  // lyrics, no search box. The sidebar and player bar stay put around it.
  if (nowPlaying) {
    return shell(<NowPlaying state={playerState} onClose={() => setNowPlaying(false)} />);
  }
  // Scan progress and banners, for the pages a scan can be started from.
  const messages = (
    <>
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
    </>
  );
  // The other menus are surfaces of their own: no library toolbar, no list.
  if (
    view.kind === "home" ||
    view.kind === "repo" ||
    view.kind === "search" ||
    view.kind === "settings"
  ) {
    return shell(
      <>
        {view.kind === "home" ? (
          <Home
            playerState={playerState}
            playlists={playlists ?? []}
            refreshKey={refreshKey}
            scanning={scanning}
            messages={messages}
            onScan={() => void onScan()}
            onOpen={openFromHome}
            onMenu={openSongMenu}
          />
        ) : view.kind === "settings" ? (
          <Settings
            scanning={scanning || adding}
            messages={messages}
            onScan={() => void onScan()}
          />
        ) : view.kind === "repo" ? (
          <RepoPage />
        ) : (
          <SearchPage
            search={search}
            downloads={downloads}
            refreshKey={refreshKey}
            onOpenRepo={() => setView({ kind: "repo" })}
            onOpenLibrary={(q) => {
              clearFilters();
              setQuery(q);
              setView({ kind: "songs" });
            }}
            onOpenGenre={(g) => {
              setQuery("");
              setDecade(null);
              setGenre(g);
              setView({ kind: "songs" });
            }}
            onMenu={openSongMenu}
          />
        )}
      </>,
    );
  }
  const count = isGrid
    ? groups.length
    : isPlaylists
      ? shownPlaylists.length
      : isPlaylistDetail
        ? (filteredPlTracks?.length ?? 0)
        : showing.length;
  const onTab = view.kind === tab;
  const up: View = mix ? { kind: "home" } : { kind: tab ?? "songs" };
  const upName = mix ? "Home" : (LIBRARY_TABS.find((t) => t.id === tab)?.label ?? "Songs");
  const first = groupTracks?.[0];
  const reorderable = sort === "custom" && !reversed;

  return shell(
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          {!onTab && (
            <button
              type="button"
              className="back-btn"
              aria-label={`Back to ${upName}`}
              title="Back"
              onClick={() => setView(up)}
            >
              <BackIcon />
            </button>
          )}
          {groupKind === "folder" && groupKey ? (
            <FolderCrumb
              path={groupKey}
              onNavigate={(dir) => setView({ kind: "folder", key: dir })}
            />
          ) : (
            onTab && <h1>Library</h1>
          )}
          {onTab && ready && !isEmpty && <span className="count">{count.toLocaleString()}</span>}
        </div>
        <div className="toolbar-actions">
          {!mix && (
            <label className="search">
              <span className="visually-hidden">Search your library</span>
              <MagnifyingGlass className="search-ico" size={16} aria-hidden="true" />
              <input
                type="search"
                placeholder={isPlaylists ? "Search playlists…" : "Search library…"}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
          )}
          {onTab && isPlaylists && (
            <>
              <button className="btn-ghost" onClick={() => void onImportM3u()}>
                Import .m3u
              </button>
              <button className="btn-primary" onClick={() => setCreating(true)}>
                New playlist
              </button>
            </>
          )}
          {onTab && !isPlaylists && (
            <>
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
            </>
          )}
        </div>
      </div>

      {mix ? (
        <DetailHead
          kind="Mix for you"
          title={`${mix.name} mix`}
          art={<Mosaic tracks={mix.tracks} />}
          tracks={mix.tracks}
        />
      ) : isPlaylistDetail ? (
        <DetailHead
          kind="Playlist"
          title={plName}
          art={
            currentPlaylist && <PlaylistArt playlist={currentPlaylist} size={44} />
          }
          tracks={filteredPlTracks ?? []}
        >
          {currentPlaylist &&
            (renaming ? (
              <InlineName
                initial={currentPlaylist.name}
                onSave={(n) => void onRename(n)}
                onCancel={() => setRenaming(false)}
              />
            ) : (
              <button className="btn-ghost" onClick={() => setRenaming(true)}>
                Rename
              </button>
            ))}
          <button className="btn-ghost" onClick={() => void onExport()}>
            Export
          </button>
          <button className="btn-danger" onClick={() => void onDelete()}>
            Delete
          </button>
        </DetailHead>
      ) : groupKind && groupKey && (groupKind !== "folder" || first) ? (
        <DetailHead
          kind={groupKind === "album" ? "Album" : groupKind === "artist" ? "Artist" : "Folder"}
          title={detailTitle}
          sub={
            groupKind === "album" && first
              ? [first.albumArtist ?? first.artist, first.year].filter(Boolean).join(" · ")
              : null
          }
          round={groupKind === "artist"}
          art={first && <Cover track={first} />}
          tracks={groupTracks ?? []}
        />
      ) : groupKind ? (
        <h1 className="visually-hidden">{detailTitle}</h1>
      ) : null}

      {(onTab || isPlaylistDetail || (groupKind && hasFilter)) && (
        <div className="library-bar">
          {onTab && (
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
          <div className="filter-bar" role="group" aria-label="Filter and sort">
            {onTab && !isPlaylists && genres.length > 0 && (
              <label className="filter-ctl">
                <FunnelSimple size={14} aria-hidden="true" />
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
            {onTab && !isPlaylists && decades.length > 0 && (
              <label className="filter-ctl">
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
            {hasFilter && !isPlaylists && !isPlaylistDetail && (
              <button className="btn-ghost" onClick={clearFilters}>
                Clear filters
              </button>
            )}
            {!groupKind && (
              <>
                <label className="filter-ctl">
                  <select
                    value={sort}
                    aria-label="Sort by"
                    onChange={(e) => arrange({ sort: e.target.value as SortId, reversed: false })}
                  >
                    {SORTS[place].map((o) => (
                      <option key={o.value} value={o.value}>
                        {o.label}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className={`icon-btn${reversed ? " repeat-on" : ""}`}
                  aria-label="Reverse the order"
                  title="Reverse the order"
                  aria-pressed={reversed}
                  onClick={() => arrange({ reversed: !reversed })}
                >
                  {reversed ? (
                    <SortDescending size={18} aria-hidden="true" />
                  ) : (
                    <SortAscending size={18} aria-hidden="true" />
                  )}
                </button>
                <div className="layout-switch" role="group" aria-label="Layout">
                  {(
                    [
                      ["list", "List", ListBullets],
                      ["grid", "Grid", SquaresFour],
                    ] as const
                  ).map(([id, label, LayoutIcon]) => (
                    <button
                      key={id}
                      type="button"
                      className={layout === id ? "on" : undefined}
                      aria-label={label}
                      title={label}
                      aria-pressed={layout === id}
                      onClick={() => arrange({ layout: id })}
                    >
                      <LayoutIcon size={17} aria-hidden="true" />
                    </button>
                  ))}
                </div>
              </>
            )}
          </div>
        </div>
      )}

      {messages}
      {needsTracks && loadError && tracks !== null && (
        <div className="banner error" role="alert">
          <span>Couldn't refresh this list — {loadError}</span>
          <button className="btn-ghost" onClick={retryLoad}>
            Try again
          </button>
        </div>
      )}

      {!grid &&
        !(isPlaylistDetail && layout === "grid") &&
        activeTracks.length > 0 &&
        folderChildren.length === 0 && (
          <div className="track-head">
            <span aria-hidden="true" />
            <span>Title</span>
            <span className="track-album">Album</span>
            <span className="track-head-dur">Time</span>
          </div>
        )}

      <ScrollArea key={scrollKey} memoryKey={scrollKey}>
        {needsTracks && loading && tracks === null ? (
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
        ) : noResults ? (
          <NoResultsState
            query={query}
            filtered={hasFilter}
            onClearQuery={() => setQuery("")}
            onClearFilters={clearFilters}
          />
        ) : isEmpty ? (
          <OnboardingState scanning={scanning} onScan={onScan} />
        ) : needsTracks && tracks === null ? (
          <div className="error-state">
            <h2>Couldn't load your library</h2>
            <p>{loadError}</p>
            <button className="btn-primary" onClick={retryLoad}>
              Try again
            </button>
          </div>
        ) : isPlaylistDetail && filteredPlTracks && layout === "grid" ? (
          songCards(filteredPlTracks, scrollKey)
        ) : isPlaylistDetail && filteredPlTracks ? (
          <TrackList
            key={listKey}
            scrollKey={listKey}
            tracks={filteredPlTracks}
            playingPath={playerState?.current?.path ?? null}
            onPlay={onPlay}
            onMenu={openSongMenu}
            onRemove={(t) => void onRemoveFromDetail(t)}
            onReorder={
              reorderable ? (from, to) => void onReorderPlaylist(from, to) : undefined
            }
          />
        ) : grid ? (
          grid
        ) : groupKind === "folder" && groupKey ? (
          <FolderDetail
            folders={folderChildren}
            scrollKey={listKey}
            tracks={groupTracks ?? []}
            playingPath={playerState?.current?.path ?? null}
            noTracksNote={
              query.trim() === ""
                ? folderChildren.length > 0
                  ? "No tracks directly in this folder — music lives in the subfolders below."
                  : "No tracks in this folder."
                : "No tracks in this folder match your search."
            }
            onOpen={(dir) => setView({ kind: "folder", key: dir })}
            onPlay={onPlay}
            onAdd={(t) => setAddTarget(t)}
            onMenu={openSongMenu}
          />
        ) : groupKind && groupTracks && groupTracks.length === 0 ? (
          <p className="scan-note">
            No tracks in this {groupKind}
            {hasQuery || hasFilter ? " match your search" : ""}.
          </p>
        ) : (
          <TrackList
            key={listKey}
            scrollKey={listKey}
            tracks={activeTracks}
            playingPath={playerState?.current?.path ?? null}
            onPlay={onPlay}
            onAdd={(t) => setAddTarget(t)}
            onMenu={openSongMenu}
          />
        )}
      </ScrollArea>

    </>,
  );
}

export default App;