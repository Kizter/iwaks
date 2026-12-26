import { useEffect, useState } from "react";
import { ArrowClockwise, X } from "@phosphor-icons/react";
import { cancelDownload, dismissDownload, listenDownloadProgress, retryDownload } from "./api";
import { FoundCover } from "./FoundCover";
import { byLine, extensionError, formatBytes } from "./format";
import type { DownloadItem, DownloadPhase, DownloadProgress } from "./types";
import { isActive } from "./useDownloads";

/** Shown before "Show all", so that a long queue does not bury the results. */
const SHOWN = 4;

const ORDER: DownloadPhase[] = [
  "downloading",
  "checking",
  "queued",
  "failed",
  "cancelled",
  "saved",
];

/** The queue, on the Search page (issue #50). */
export function DownloadList({ items }: { items: DownloadItem[] }) {
  const [all, setAll] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<Record<number, DownloadProgress>>({});

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listenDownloadProgress((p) => {
      if (!disposed) setProgress((old) => ({ ...old, [p.id]: p }));
    }).then((u) => {
      if (disposed) u();
      else unlisten = u;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  if (items.length === 0) return null;

  const run = async (action: Promise<unknown>) => {
    setError(null);
    try {
      await action;
    } catch (e) {
      setError(extensionError(e));
    }
  };

  // Waiting songs in the order they will start, the others newest first.
  const sorted = [...items].sort(
    (a, b) =>
      ORDER.indexOf(a.phase) - ORDER.indexOf(b.phase) || (isActive(a) ? a.id - b.id : b.id - a.id),
  );
  const done = items.filter((i) => i.phase === "saved" || i.phase === "cancelled");
  return (
    <section className="search-group" aria-label="Downloads">
      <div className="shelf-head">
        <h2>Downloads</h2>
        {done.length > 0 && (
          <button
            type="button"
            className="btn-ghost"
            onClick={() => void run(Promise.all(done.map((i) => dismissDownload(i.id))))}
          >
            Clear finished
          </button>
        )}
      </div>
      <p className="set-note" role="status">
        {summary(items)}
      </p>
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      <ul className="result-list">
        {(all ? sorted : sorted.slice(0, SHOWN)).map((item) => (
          <li key={item.id} className="result-row">
            <FoundCover extension={item.extensionId} url={item.coverUrl} />
            <span className="track-main">
              <span className="track-title" title={item.title}>
                {item.title}
              </span>
              <span className="track-sub">
                {byLine(item.artist, item.album)} · {item.quality}
              </span>
              <Phase item={item} progress={progress[item.id] ?? item} />
            </span>
            <span className="download-actions">
              {(item.phase === "failed" || item.phase === "cancelled") && (
                <button
                  type="button"
                  className="icon-btn"
                  title="Try again"
                  aria-label={`Try ${item.title} again`}
                  onClick={() => void run(retryDownload(item.id))}
                >
                  <ArrowClockwise size={17} aria-hidden="true" />
                </button>
              )}
              {isActive(item) ? (
                <button
                  type="button"
                  className="icon-btn"
                  title="Cancel"
                  aria-label={`Cancel ${item.title}`}
                  onClick={() => void run(cancelDownload(item.id))}
                >
                  <X size={17} aria-hidden="true" />
                </button>
              ) : (
                <button
                  type="button"
                  className="icon-btn"
                  title="Remove from this list"
                  aria-label={`Remove ${item.title} from this list`}
                  onClick={() => void run(dismissDownload(item.id))}
                >
                  <X size={17} aria-hidden="true" />
                </button>
              )}
            </span>
          </li>
        ))}
      </ul>
      {items.length > SHOWN && (
        <button type="button" className="btn-ghost search-more" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${items.length.toLocaleString()}`}
        </button>
      )}
    </section>
  );
}

function summary(items: DownloadItem[]): string {
  const count = (...phases: DownloadPhase[]) =>
    items.filter((i) => phases.includes(i.phase)).length;
  return [
    [count("downloading", "checking"), "downloading"],
    [count("queued"), "waiting"],
    [count("failed"), "failed"],
    [count("saved"), "saved"],
    [count("cancelled"), "cancelled"],
  ]
    .filter(([n]) => n)
    .map(([n, what]) => `${n} ${what}`)
    .join(" · ");
}

function Phase({ item, progress }: { item: DownloadItem; progress: DownloadProgress }) {
  const { received, total, percent } = progress;
  switch (item.phase) {
    case "queued":
      return <span className="track-sub">Waiting</span>;
    case "checking":
      return <span className="track-sub">Checking the file…</span>;
    case "saved":
      return (
        <span className="track-sub">
          {item.trackId === null ? "Not in your library any more" : "Saved to your library"}
        </span>
      );
    case "cancelled":
      return <span className="track-sub">Cancelled</span>;
    case "failed":
      return <span className="download-error">{item.error ?? "It could not be downloaded."}</span>;
    case "downloading": {
      // `null`: under way, but nobody can say how far.
      const share = total ? Math.min(1, received / total) : percent === null ? null : percent / 100;
      return (
        <span className="download-progress">
          <span
            className={share === null ? "progress-bar is-working" : "progress-bar"}
            role="progressbar"
            aria-label={`Downloading ${item.title}`}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={share === null ? undefined : Math.floor(share * 100)}
          >
            <span
              // A new one, so that it does not slide back from where it was.
              key={share === null ? "working" : "share"}
              className="progress-fill"
              style={share === null ? undefined : { transform: `scaleX(${share})` }}
            />
          </span>
          <span className="progress-label">
            {received === 0
              ? "Preparing…"
              : total
                ? `${formatBytes(received)} of ${formatBytes(total)}`
                : formatBytes(received)}
          </span>
        </span>
      );
    }
  }
}
