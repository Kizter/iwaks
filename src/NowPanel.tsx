import { memo, useEffect, useState } from "react";
import { ArrowsOutSimple, X } from "@phosphor-icons/react";
import { getQueue } from "./api";
import { Cover } from "./Cover";
import { formatTech } from "./format";
import { SongDetails } from "./SongDetails";
import type { Track } from "./types";

/** Songs shown after the current one. */
const NEXT = 6;

/**
 * What is playing and what comes next, beside every page. Memoised, because the
 * player reports its position ten times a second.
 */
export const NowPanel = memo(function NowPanel({
  track,
  queue,
  onExpand,
  onEdit,
  onClose,
}: {
  track: Track | null;
  /** Changes when the queue does. */
  queue: string;
  onExpand: () => void;
  onEdit: (track: Track) => void;
  onClose: () => void;
}) {
  const [next, setNext] = useState<Track[]>([]);
  const path = track?.path;
  useEffect(() => {
    if (!path) {
      setNext([]);
      return;
    }
    let alive = true;
    getQueue()
      .then((all) => {
        const at = all.findIndex((t) => t.path === path);
        if (alive) setNext(all.slice(at + 1, at + 1 + NEXT));
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [path, queue]);

  return (
    <aside className="now-side" aria-label="Now playing">
      <div className="now-side-head">
        <h2>Now playing</h2>
        <button
          type="button"
          className="icon-btn"
          aria-label="Open the full view with lyrics"
          title="Full view with lyrics"
          onClick={onExpand}
        >
          <ArrowsOutSimple size={17} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="icon-btn"
          aria-label="Hide this panel"
          title="Hide"
          onClick={onClose}
        >
          <X size={16} aria-hidden="true" />
        </button>
      </div>
      {track ? (
        <div className="now-side-body">
          <span className="now-side-art">
            <Cover track={track} size={56} full />
          </span>
          <h3 className="now-side-title">{track.title}</h3>
          <p className="now-side-sub">{track.artist ?? "Unknown artist"}</p>
          {track.album && <p className="now-side-sub">{track.album}</p>}
          <p className="now-side-tech">
            {[formatTech(track), track.genre, track.year].filter(Boolean).join(" · ")}
          </p>
          <SongDetails track={track} onEdit={onEdit} />
          {next.length > 0 && (
            <section className="now-side-next" aria-label="Next in the queue">
              <h4>Next in the queue</h4>
              <ul>
                {next.map((t) => (
                  <li key={t.path}>
                    <Cover track={t} />
                    <span className="track-main">
                      <span className="now-next-title">{t.title}</span>
                      <span className="track-sub">{t.artist ?? "Unknown artist"}</span>
                    </span>
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
      ) : (
        <p className="now-side-empty">Play something and it shows up here.</p>
      )}
    </aside>
  );
});
