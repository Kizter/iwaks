import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { DotsSixVertical, X } from "@phosphor-icons/react";
import { Cover } from "./Cover";
import { formatDuration } from "./format";
import { ROW_HEIGHT } from "./TrackList";
import type { Track } from "./types";

/** Six-dot grip shown on queue rows (drag to reorder). */
function GripIcon() {
  return <DotsSixVertical size={14} aria-hidden="true" />;
}

/**
 * Rows of the queue panel (M4 slice 2, issue #37): play-order rows with drag-handle reorder.
 * Same fixed-row virtualization as `TrackList`; HTML5 drag & drop maps to
 * `reorder_queue(from, to)` — the dragged track lands at the hovered slot.
 */
export function QueueList({
  tracks,
  playingPath,
  onPlay,
  onReorder,
  onRemove,
}: {
  tracks: Track[];
  playingPath: string | null;
  onPlay: (position: number) => void;
  onReorder: (from: number, to: number) => void;
  onRemove?: (position: number) => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(0);
  const dragFrom = useRef<number | null>(null);
  const [dragSrc, setDragSrc] = useState<number | null>(null);
  const [dragOver, setDragOver] = useState<number | null>(null);
  const [announce, setAnnounce] = useState("");
  const pendingFocus = useRef<number | null>(null);

  // Open on the playing track, with one played track above it for context.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const playing = tracks.findIndex((t) => t.path === playingPath);
    if (!el || playing < 1) return;
    el.scrollTop = (playing - 1) * ROW_HEIGHT;
    setScrollTop(el.scrollTop);
    // Only when the panel opens: later moves must not yank the list around.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    setViewH(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  const onScroll = useCallback(() => {
    setScrollTop(scrollRef.current?.scrollTop ?? 0);
  }, []);

  const clearDrag = useCallback(() => {
    dragFrom.current = null;
    setDragSrc(null);
    setDragOver(null);
  }, []);

  // Keyboard reorder: once the order changes, keep focus on the moved track.
  useEffect(() => {
    const idx = pendingFocus.current;
    if (idx === null) return;
    pendingFocus.current = null;
    const el = scrollRef.current?.querySelector<HTMLElement>(
      `[data-queue-index="${idx}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
    el?.focus();
  }, [tracks]);

  const moveRow = useCallback(
    (from: number, to: number) => {
      if (to < 0 || to >= tracks.length || to === from) return;
      pendingFocus.current = to;
      onReorder(from, to);
      setAnnounce(`${tracks[from].title} moved to position ${to + 1}`);
    },
    [tracks, onReorder],
  );

  const start = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - 8);
  const end = Math.min(tracks.length, Math.ceil((scrollTop + viewH) / ROW_HEIGHT) + 8);
  const rows: ReactNode[] = [];
  for (let i = start; i < end; i++) {
    const t = tracks[i];
    const isPlaying = t.path === playingPath;
    rows.push(
      <li
        key={t.id === 0 ? `${t.path}-${i}` : t.id}
        className={`track-row queue-row${isPlaying ? " is-playing" : ""}${dragSrc === i ? " queue-source" : ""}${dragOver === i ? " drag-over" : ""}`}
        style={{ transform: `translateY(${i * ROW_HEIGHT}px)` }}
        title={t.path}
        tabIndex={0}
        data-queue-index={i}
        aria-label={`${t.title}${t.artist ? ` — ${t.artist}` : ""}, position ${i + 1} of ${tracks.length}${isPlaying ? ", now playing" : ""}. Enter plays it. Alt+Up or Alt+Down to reorder.${onRemove ? " Press Delete to drop it from the queue." : ""}`}
        aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
        onClick={(e) => {
          if (!(e.target as Element).closest("button, .queue-handle")) onPlay(i);
        }}
        onKeyDown={(e) => {
          // On its button, Enter is for the button.
          if (e.key === "Enter" && e.target === e.currentTarget) {
            onPlay(i);
            return;
          }
          if (onRemove && (e.key === "Delete" || e.key === "Backspace")) {
            e.preventDefault();
            onRemove(i);
            return;
          }
          if (!e.altKey) return;
          if (e.key === "ArrowUp") {
            e.preventDefault();
            moveRow(i, i - 1);
          } else if (e.key === "ArrowDown") {
            e.preventDefault();
            moveRow(i, i + 1);
          }
        }}
        draggable
        onDragStart={(e) => {
          dragFrom.current = i;
          setDragSrc(i);
          e.dataTransfer.effectAllowed = "move";
        }}
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = "move";
          setDragOver(i);
        }}
        onDragLeave={() => setDragOver((cur) => (cur === i ? null : cur))}
        onDrop={(e) => {
          e.preventDefault();
          const from = dragFrom.current;
          if (from !== null && from !== i) onReorder(from, i);
          clearDrag();
        }}
        onDragEnd={clearDrag}
      >
        <span className="queue-pos" aria-hidden="true">
          {i + 1}
        </span>
        <Cover track={t} />
        <span className="track-main">
          <span className="track-title">{t.title}</span>
          <span className="track-sub">
            {t.artist ?? "Unknown artist"}
            {t.album ? ` · ${t.album}` : ""}
          </span>
        </span>
        <span className="track-meta">
          {isPlaying && (
            <span className="queue-now" role="status">
              <span className="queue-now-dot" aria-hidden="true" />
              <span className="visually-hidden">Now playing</span>
            </span>
          )}
          <span className="track-dur">{formatDuration(t.durationMs)}</span>
          {onRemove && (
            <button
              type="button"
              className="row-btn"
              title="Remove from queue"
              aria-label={`Remove ${t.title} from the queue`}
              onClick={() => onRemove(i)}
            >
              <X size={11} aria-hidden="true" />
            </button>
          )}
          <span className="queue-handle" title="Drag to reorder" aria-hidden="true">
            <GripIcon />
          </span>
        </span>
      </li>,
    );
  }

  return (
    <div
      className="track-scroll"
      ref={scrollRef}
      onScroll={onScroll}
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
