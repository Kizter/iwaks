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
  if (state === null) {
    return (
      <span className="found-action">
        <button
          type="button"
          className="btn-ghost"
          aria-label={`Download ${song.title}`}
          onClick={onDownload}
        >
          Download
        </button>
      </span>
    );
  }
  if (state === "saved") {
    return (
      <span className="found-action">
        <span className="found-state">In library</span>
        <button
          type="button"
          className="icon-btn"
          title="Download again"
          aria-label={`Download ${song.title} again`}
          onClick={onDownload}
        >
          <DownloadSimple size={17} aria-hidden="true" />
        </button>
      </span>
    );
  }
  return (
    <span className="found-action">
      <span className="found-state">{state === "queued" ? "Waiting" : "Downloading"}</span>
    </span>
  );
}
