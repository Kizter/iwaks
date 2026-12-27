import { useState } from "react";
import { pickLyrics, searchLyrics } from "./api";
import { Dialog } from "./Dialog";
import { extensionError, formatDuration } from "./format";
import type { LyricsHit, LyricsReply, Track } from "./types";

/**
 * Search LRCLIB by hand and choose the lyrics for one file. Nothing is sent
 * before the user presses Search.
 */
export function LyricsSearch({
  track,
  tagged,
  onPicked,
  onClose,
}: {
  track: Track;
  /** Without tags the title is the file name, which is not suggested. */
  tagged: boolean;
  onPicked: (reply: LyricsReply) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState(
    tagged ? [track.title, track.artist].filter(Boolean).join(" ") : "",
  );
  const [hits, setHits] = useState<LyricsHit[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(extensionError(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title="Search lyrics" onClose={onClose}>
      <form
        className="lyr-search"
        onSubmit={(e) => {
          e.preventDefault();
          if (!text.trim() || busy) return;
          void run(async () => setHits(await searchLyrics(text)));
        }}
      >
        <input
          type="text"
          value={text}
          maxLength={200}
          autoFocus
          aria-label="Title and artist"
          placeholder="Title and artist"
          onChange={(e) => setText(e.target.value)}
        />
        <button type="submit" className="btn-primary" disabled={busy || !text.trim()}>
          Search
        </button>
      </form>
      <p className="lyr-note">
        What you type is sent to LRCLIB. {tagged ? `“${track.title}”` : "This song"} is{" "}
        {formatDuration(track.durationMs)} long; lyrics of another length are shown without timing.
      </p>
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      <p className="lyr-note" role="status">
        {busy ? "One moment…" : hits?.length === 0 ? "Nothing found. Try other words." : ""}
      </p>
      {hits && hits.length > 0 && (
        <ul className="lyr-hits" aria-label="Results">
          {hits.map((hit) => (
            <li key={hit.id}>
              <button
                type="button"
                disabled={busy}
                onClick={() => void run(async () => onPicked(await pickLyrics(track.path, hit)))}
              >
                <span className="lyr-hit-title">{hit.title}</span>
                <span className="track-sub">
                  {[hit.artist, hit.album].filter(Boolean).join(" · ")}
                </span>
                <span className="lyr-hit-kind">
                  {formatDuration(hit.duration * 1000)} ·{" "}
                  {hit.synced ? "Synced" : hit.plain ? "Text only" : "Instrumental"}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="dialog-actions">
        <button type="button" className="btn-ghost" onClick={onClose}>
          Close
        </button>
      </div>
    </Dialog>
  );
}
