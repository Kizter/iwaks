import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEventHandler,
  type ReactNode,
} from "react";
import { DotsThree, Plus, SpeakerHigh, X } from "@phosphor-icons/react";
import type { MenuHandler } from "./Card";
import { Cover } from "./Cover";
import { catchFocus } from "./focus";
import { formatBadge, formatDuration } from "./format";
import { useScrollMemory } from "./scrollMemory";
import type { Track } from "./types";

export const ROW_HEIGHT = 56;

function PlusIcon() {
  return <Plus size={13} aria-hidden="true" />;
}

function CloseIcon() {
  return <X size={11} aria-hidden="true" />;
}

/** Per-index HTML5 drag handlers, present only when the list is reorderable. */
interface RowDrag {
  start: DragEventHandler;
  over: DragEventHandler;
  leave: DragEventHandler;
  drop: DragEventHandler;
  end: DragEventHandler;
  source: boolean;
  overTarget: boolean;
}

function TrackRow({
  track,
  index,
  top,
  isPlaying,
  onPlay,
  onAdd,
  onRemove,
  onMenu,
  reorder,
  drag,
}: {
  track: Track;
  index: number;
  top: number;
  isPlaying: boolean;
  onPlay: () => void;
  onAdd?: (t: Track) => void;
  onRemove?: (t: Track) => void;
  onMenu?: MenuHandler;
  /** Row index and list length, set only when the list can be reordered. */
  reorder?: { index: number; total: number; move: (from: number, to: number) => void };
  drag?: RowDrag;
}) {
  const artist = track.artist ?? "Unknown artist";
  const album = track.album ?? "";
  // A finished drag ends with a click event in most browsers; swallow that one
  // so dropping a row never also starts playback.
  const dragged = useRef(false);
  return (
    <li
      className={`track-row${isPlaying ? " is-playing" : ""}${drag?.source ? " queue-source" : ""}${drag?.overTarget ? " drag-over" : ""}`}
      style={{ transform: `translateY(${top}px)` }}
      title={track.path}
      onMouseDown={() => {
        // A new press always starts clean, so a cancelled drag cannot swallow
        // the click that follows it.
        dragged.current = false;
      }}
      onClick={(e) => {
        // A click made by the keyboard has no count.
        if (dragged.current && e.detail > 0) {
          dragged.current = false;
          return;
        }
        onPlay();
      }}
      onContextMenu={(e) => onMenu?.(track, e)}
      draggable={drag ? true : undefined}
      onDragStart={
        drag
          ? (e) => {
              dragged.current = true;
              drag.start(e);
            }
          : undefined
      }
      onDragOver={drag?.over}
      onDragLeave={drag?.leave}
      onDrop={drag?.drop}
      onDragEnd={drag?.end}
    >
      {/* For the keyboard and screen readers. The mouse goes through it to the
          row, which can be dragged; its click ends up there too. */}
      <button
        type="button"
        className="track-open"
        data-row={index}
        data-track-index={reorder?.index}
        aria-label={`Play ${track.title}, ${artist}${reorder ? `, position ${reorder.index + 1} of ${reorder.total}. Alt+Up or Alt+Down to reorder.` : ""}`}
        aria-current={isPlaying || undefined}
        aria-keyshortcuts={reorder ? "Alt+ArrowUp Alt+ArrowDown" : undefined}
        onKeyDown={(e) => {
          if (reorder && e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
            e.preventDefault();
            reorder.move(reorder.index, reorder.index + (e.key === "ArrowUp" ? -1 : 1));
          }
        }}
      />
      <Cover track={track} />
      <span className="track-main">
        <span className="track-title">
          {isPlaying && (
            <SpeakerHigh className="playing-ico" size={14} weight="fill" aria-hidden="true" />
          )}
          {track.title}
        </span>
        <span className="track-sub">
          {artist}
          {album && <span className="sub-album"> · {album}</span>}
        </span>
      </span>
      <span className="track-album">{album}</span>
      <span className="track-meta">
        {onAdd && (
          <button
            type="button"
            className="row-btn"
            title="Add to playlist"
            aria-label={`Add ${track.title} to a playlist`}
            onClick={(e) => {
              e.stopPropagation();
              onAdd(track);
            }}
          >
            <PlusIcon />
          </button>
        )}
        {onRemove && (
          <button
            type="button"
            className="row-btn"
            title="Remove from playlist"
            aria-label={`Remove ${track.title} from this playlist`}
            onClick={(e) => {
              e.stopPropagation();
              onRemove(track);
            }}
          >
            <CloseIcon />
          </button>
        )}
        <span className="track-badge">{formatBadge(track.format)}</span>
        <span className="track-dur">{formatDuration(track.durationMs)}</span>
        {onMenu && (
          <button
            type="button"
            className="row-btn row-more"
            title="More"
            aria-label={`More for ${track.title}`}
            aria-haspopup="menu"
            onClick={(e) => onMenu(track, e)}
          >
            <DotsThree size={18} weight="bold" aria-hidden="true" />
          </button>
        )}
      </span>
    </li>
  );
}

/** Fixed-row-height virtualized list (hand-rolled — no dependency, React-19-safe).
 *
 * When `onReorder` is given, rows become draggable and `Alt`+`↑`/`↓` moves
 * them — the same affordance as the session queue, so the playlist editor
 * finally has a way to set its own play order (issue #18).
 */
export function TrackList({
  tracks,
  scrollKey,
  playingPath,
  onPlay,
  onAdd,
  onRemove,
  onMenu,
  onReorder,
}: {
  tracks: Track[];
  /** Where the scroll position is remembered; use it as the React `key` too. */
  scrollKey: string;
  playingPath: string | null;
  onPlay: (index: number) => void;
  onAdd?: (t: Track) => void;
  onRemove?: (t: Track) => void;
  onMenu?: MenuHandler;
  onReorder?: (from: number, to: number) => void;
}) {
  const { ref: scrollRef, remember } = useScrollMemory(scrollKey);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(0);
  const dragFrom = useRef<number | null>(null);
  const [dragSrc, setDragSrc] = useState<number | null>(null);
  const [dragOver, setDragOver] = useState<number | null>(null);
  const [announce, setAnnounce] = useState("");
  const pendingFocus = useRef<number | null>(null);

  // Layout effect: the rows at a restored position are there on first paint.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    setScrollTop(el.scrollTop);
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    setViewH(el.clientHeight);
    return () => ro.disconnect();
  }, [scrollRef]);

  const onScroll = useCallback(() => {
    setScrollTop(scrollRef.current?.scrollTop ?? 0);
    remember();
  }, [scrollRef, remember]);

  const clearDrag = useCallback(() => {
    dragFrom.current = null;
    setDragSrc(null);
    setDragOver(null);
  }, []);

  // Keyboard reorder: keep focus on the row that moved.
  useEffect(() => {
    const idx = pendingFocus.current;
    if (idx === null) return;
    pendingFocus.current = null;
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-track-index="${idx}"]`);
    el?.scrollIntoView({ block: "nearest" });
    el?.focus();
  }, [tracks, scrollRef]);

  // The row that had the focus is gone: go on with the one in its place.
  const focusedRow = useRef<{ at: number; path: string } | null>(null);
  useEffect(() => {
    const row = focusedRow.current;
    if (!row || document.activeElement !== document.body) return;
    if (tracks.some((t) => t.path === row.path)) return;
    const at = Math.min(row.at, tracks.length - 1);
    catchFocus(scrollRef.current?.querySelector<HTMLElement>(`[data-row="${at}"]`));
  }, [tracks, scrollRef]);

  const moveRow = useCallback(
    (from: number, to: number) => {
      if (!onReorder || to < 0 || to >= tracks.length || to === from) return;
      pendingFocus.current = to;
      onReorder(from, to);
      setAnnounce(`${tracks[from].title} moved to position ${to + 1} of ${tracks.length}`);
    },
    [tracks, onReorder],
  );

  const start = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - 8);
  const end = Math.min(tracks.length, Math.ceil((scrollTop + viewH) / ROW_HEIGHT) + 8);
  const rows: ReactNode[] = [];
  for (let i = start; i < end; i++) {
    const t = tracks[i];
    rows.push(
      <TrackRow
        key={t.id === 0 ? t.path : t.id}
        track={t}
        index={i}
        top={i * ROW_HEIGHT}
        isPlaying={t.path === playingPath}
        onPlay={() => onPlay(i)}
        onAdd={onAdd}
        onRemove={onRemove}
        onMenu={onMenu}
        reorder={onReorder ? { index: i, total: tracks.length, move: moveRow } : undefined}
        drag={
          onReorder
            ? {
                source: dragSrc === i,
                overTarget: dragOver === i,
                start: (e) => {
                  dragFrom.current = i;
                  setDragSrc(i);
                  e.dataTransfer.effectAllowed = "move";
                },
                over: (e) => {
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "move";
                  setDragOver(i);
                },
                leave: () => setDragOver((cur) => (cur === i ? null : cur)),
                drop: (e) => {
                  e.preventDefault();
                  const from = dragFrom.current;
                  if (from !== null && from !== i) onReorder(from, i);
                  clearDrag();
                },
                end: clearDrag,
              }
            : undefined
        }
      />,
    );
  }

  return (
    <div
      className="track-scroll"
      ref={scrollRef}
      onScroll={onScroll}
      onFocus={(e) => {
        const row = e.target.closest("li")?.querySelector<HTMLElement>("[data-row]");
        const at = Number(row?.dataset.row);
        focusedRow.current = row && tracks[at] ? { at, path: tracks[at].path } : null;
      }}
      // A click on a row focuses nothing, and leaves the row that was focused.
      onPointerDown={() => {
        focusedRow.current = null;
      }}
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault();
        clearDrag();
      }}
    >
      <ul className="track-inner" style={{ height: tracks.length * ROW_HEIGHT }}>
        {rows}
      </ul>
      <span className="visually-hidden" role="status" aria-live="polite">
        {announce}
      </span>
    </div>
  );
}

export function Skeleton({ count }: { count: number }) {
  return (
    <div className="skeleton" aria-hidden="true">
      {Array.from({ length: Math.min(count, 14) }, (_, i) => (
        <div key={i} className="sk-row" style={{ top: i * ROW_HEIGHT }} />
      ))}
    </div>
  );
}
