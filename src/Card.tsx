import { useCallback, useEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { DotsThree, Pause, Play } from "@phosphor-icons/react";
import type { Layout } from "./arrange";
import { Cover } from "./Cover";
import type { Track } from "./types";

export type MenuHandler = (track: Track, event: MouseEvent) => void;

/**
 * Something with a picture: a song, album, artist, playlist or mix. The same
 * parts make a row when it is laid out as a list.
 */
export function Card({
  title,
  sub,
  art,
  hint,
  round = false,
  layout = "grid",
  playing = false,
  label,
  mark,
  onOpen,
  onPlay,
  onMenu,
}: {
  title: string;
  sub?: string;
  art: ReactNode;
  hint?: string;
  /** Artists have round pictures. */
  round?: boolean;
  layout?: Layout;
  playing?: boolean;
  /** What a click does, when it does not simply open it. */
  label?: string;
  /** A small icon on the picture for the same. */
  mark?: ReactNode;
  onOpen: () => void;
  /** Adds a button to play it without opening it. */
  onPlay?: () => void;
  onMenu?: (event: MouseEvent) => void;
}) {
  return (
    <div
      className={`card${layout === "list" ? " card-row" : ""}${playing ? " is-playing" : ""}`}
      onContextMenu={onMenu}
    >
      <button
        type="button"
        className="group-card"
        title={hint ?? title}
        aria-label={label}
        aria-current={playing || undefined}
        onClick={onOpen}
      >
        <span className={`card-art${round ? " round" : ""}`}>
          {art}
          {mark && <span className="card-mark">{mark}</span>}
        </span>
        <span className="card-text">
          <span className="group-name">{title}</span>
          {sub && <span className="group-sub">{sub}</span>}
        </span>
      </button>
      {onPlay && (
        <button
          type="button"
          className="icon-btn play-main card-play"
          aria-label={`${playing ? "Pause" : "Play"} ${title}`}
          onClick={onPlay}
        >
          {playing ? (
            <Pause size={18} weight="fill" aria-hidden="true" />
          ) : (
            <Play size={18} weight="fill" aria-hidden="true" />
          )}
        </button>
      )}
      {onMenu && (
        <button
          type="button"
          className="icon-btn card-more"
          aria-label={`More for ${title}`}
          aria-haspopup="menu"
          onClick={onMenu}
        >
          <DotsThree size={20} weight="bold" aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

/** Up to four covers in one, for a mix. */
export function Mosaic({ tracks }: { tracks: Track[] }) {
  const albums = new Map(tracks.map((t) => [t.album ?? t.path, t]));
  const four = [...albums.values()].slice(0, 4);
  const shown = four.length === 4 ? four : tracks.slice(0, 1);
  return (
    <span className={`mosaic${shown.length === 4 ? " of-four" : ""}`}>
      {shown.map((t) => (
        <Cover key={t.path} track={t} />
      ))}
    </span>
  );
}

const STEP = 120;
/** How many were shown when a page was left, so that it can scroll back. */
const reached = new Map<string, number>();
/** For the next page of the main window, see `kept.ts`. */
export const cardsReached = (): Array<[string, number]> => [...reached];
export function restoreCards(saved: Array<[string, number]>) {
  for (const [key, count] of saved) reached.set(key, count);
}

/** Many cards. More are added as the end comes near, as there can be thousands. */
export function Cards({
  count,
  layout,
  memoryKey,
  children,
}: {
  count: number;
  layout: Layout;
  memoryKey: string;
  children: (index: number) => ReactNode;
}) {
  const observes = typeof IntersectionObserver !== "undefined";
  const [limit, setLimit] = useState(observes ? (reached.get(memoryKey) ?? STEP) : count);
  const end = useRef<HTMLDivElement>(null);
  const grow = useCallback(() => {
    setLimit((old) => {
      reached.set(memoryKey, old + STEP);
      return old + STEP;
    });
  }, [memoryKey]);

  const shown = observes ? Math.min(count, limit) : count;
  useEffect(() => {
    if (shown >= count || !end.current) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) grow();
      },
      { scrollMargin: "800px" } as IntersectionObserverInit,
    );
    observer.observe(end.current);
    return () => observer.disconnect();
  }, [shown, count, grow]);

  return (
    <>
      <div className={layout === "grid" ? "group-grid" : "group-list"}>
        {Array.from({ length: shown }, (_, i) => children(i))}
      </div>
      {shown < count && <div ref={end} className="cards-end" />}
    </>
  );
}

/** One titled row of cards that scrolls sideways when it does not fit. */
export function Shelf({
  title,
  from,
  all,
  onAll,
  children,
}: {
  title: string;
  /** Where it comes from, when that is not the library. */
  from?: string;
  all?: string;
  onAll?: () => void;
  children: ReactNode;
}) {
  return (
    <section className="shelf" aria-label={from ? `${title}, ${from}` : title}>
      <div className="shelf-head">
        <h2>
          {title} {from && <span className="shelf-from">{from}</span>}
        </h2>
        {all && (
          <button type="button" className="btn-ghost" onClick={onAll}>
            {all}
          </button>
        )}
      </div>
      <div className="shelf-row">{children}</div>
    </section>
  );
}
