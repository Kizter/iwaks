import type { ReactNode } from "react";
import { Play, Shuffle } from "@phosphor-icons/react";
import { playerSetShuffle, playTracks } from "./api";
import { attempt } from "./attempt";
import { songsAndLength } from "./format";
import type { Track } from "./types";

/** Top of an album, artist, playlist or mix: what it is, and play it all. */
export function DetailHead({
  kind,
  title,
  sub,
  art,
  round = false,
  tracks,
  children,
}: {
  kind: string;
  title: string;
  sub?: string | null;
  art: ReactNode;
  round?: boolean;
  tracks: Track[];
  /** More buttons. */
  children?: ReactNode;
}) {
  const shuffle = async () => {
    await playTracks(tracks, Math.floor(Math.random() * tracks.length));
    await playerSetShuffle(true);
  };
  return (
    <header className="detail-head">
      <span className={`card-art${round ? " round" : ""}`}>{art}</span>
      <div className="detail-text">
        <p className="detail-kind">{kind}</p>
        <h1 title={title}>{title}</h1>
        <p className="detail-sub">{[sub, songsAndLength(tracks)].filter(Boolean).join(" · ")}</p>
        <div className="detail-actions">
          <button
            type="button"
            className="btn-primary with-icon"
            disabled={tracks.length === 0}
            onClick={() => attempt(() => playTracks(tracks, 0))}
          >
            <Play size={16} weight="fill" aria-hidden="true" />
            Play
          </button>
          <button
            type="button"
            className="btn-ghost with-icon"
            disabled={tracks.length === 0}
            onClick={() => attempt(shuffle)}
          >
            <Shuffle size={16} aria-hidden="true" />
            Shuffle
          </button>
          {children}
        </div>
      </div>
    </header>
  );
}
