import { useEffect, useState } from "react";
import { getSongDetails } from "./api";
import { formatBadge, formatBytes, formatRate } from "./format";
import type { SongDetails as Details, Track } from "./types";

type Row = [label: string, value: string | number | null | undefined];

/** A list of facts, without the ones the file does not know. */
function Facts({ rows }: { rows: Row[] }) {
  return (
    <dl>
      {rows.map(
        ([label, value]) =>
          value != null &&
          value !== "" && (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ),
      )}
    </dl>
  );
}

/** Everything the file says about the song, folded so the queue stays in view. */
export function SongDetails({ track, onEdit }: { track: Track; onEdit: (track: Track) => void }) {
  const [details, setDetails] = useState<Details | null>(null);
  const [failed, setFailed] = useState(false);
  const { path, modifiedAt } = track;

  useEffect(() => {
    let alive = true;
    setDetails(null);
    setFailed(false);
    getSongDetails(path)
      .then((d) => {
        if (alive) setDetails(d);
      })
      .catch((e: unknown) => {
        console.error(e);
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, [path, modifiedAt]);

  return (
    <div className="song-details">
      <details>
        <summary>Song details</summary>
        <Facts
          rows={[
            ["Title", track.title],
            ["Artist", track.artist],
            ["Album", track.album],
            ["Release date", details?.releaseDate ?? track.year],
            ["Genre", track.genre],
            ["Composer", details?.composer],
          ]}
        />
        {failed && <p role="status">Composer and release date could not be read.</p>}
        <button type="button" className="btn-ghost" onClick={() => onEdit(track)}>
          Edit tags
        </button>
      </details>
      <details>
        <summary>File details</summary>
        <Facts
          rows={[
            ["Format", formatBadge(track.format)],
            ["Bitrate", track.bitrate ? `${track.bitrate} kbps` : null],
            ["Sample rate", track.sampleRate ? formatRate(track.sampleRate) : null],
            ["Bit depth", track.bitDepth ? `${track.bitDepth} bit` : null],
            ["Size", track.fileSize > 0 ? formatBytes(track.fileSize) : null],
            ["Location", track.path],
          ]}
        />
      </details>
    </div>
  );
}
