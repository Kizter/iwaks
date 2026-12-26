import { DownloadSimple } from "@phosphor-icons/react";
import { FoundCover } from "./FoundCover";
import { byLine, formatDuration } from "./format";
import type { DownloadPhase, ExtensionManifest, FoundSong } from "./types";

/** What can be done with a song of one extension. */
export interface FoundActions {
  stateOf: (song: FoundSong) => DownloadPhase | null;
  onDownload: (song: FoundSong) => void;
}

/** Songs that are not in the library, with a button to download each. */
export function FoundList({
  songs,
  source,
  actions,
}: {
  songs: FoundSong[];
  source: ExtensionManifest;
  actions: FoundActions;
}) {
  return (
    <ul className="result-list">
      {songs.map((s, i) => (
        // A playlist can hold a song twice.
        <li key={`${s.id} ${i}`} className="result-row found-row">
          <FoundCover extension={source.id} url={s.coverUrl} />
          <span className="track-main">
            <span className="track-title" title={s.title}>
              {s.title}
            </span>
            <span className="track-sub">{byLine(s.artist, s.album)}</span>
            {s.license && <span className="track-sub">{s.license}</span>}
          </span>
          <span className="track-meta">
            {s.qualities.map((q) => (
              <span className="track-badge" key={q}>
                {q}
              </span>
            ))}
            <span className="track-dur">
              {s.durationMs === null ? "" : formatDuration(s.durationMs)}
            </span>
          </span>
          <DownloadState
            song={s}
            state={actions.stateOf(s)}
            onDownload={() => actions.onDownload(s)}
          />
        </li>
      ))}
    </ul>
  );
}

/** The button, or where the song stands. A saved one can be had in another quality. */
function DownloadState({
  song,
  state,
  onDownload,
}: {
  song: FoundSong;
  state: DownloadPhase | null;
  onDownload: () => void;
}) {
  const saved = state === "saved";
  const busy = state !== null && !saved;
  const label = !busy ? "Download" : state === "queued" ? "Waiting" : "Downloading";
  // One button in every state, so that it keeps the focus.
  return (
    <span className="found-action">
      {saved && <span className="found-state">In library</span>}
      <button
        type="button"
        className={saved ? "icon-btn" : busy ? "btn-ghost found-busy" : "btn-ghost"}
        title={saved ? "Download again" : undefined}
        aria-disabled={busy || undefined}
        aria-label={
          busy
            ? `${song.title}: ${label}`
            : saved
              ? `Download ${song.title} again`
              : `Download ${song.title}`
        }
        onClick={() => {
          if (!busy) onDownload();
        }}
      >
        {saved ? <DownloadSimple size={17} aria-hidden="true" /> : label}
      </button>
    </span>
  );
}
