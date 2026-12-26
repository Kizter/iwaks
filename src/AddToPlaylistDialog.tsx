import { useState } from "react";
import { Dialog } from "./Dialog";
import { friendlyError } from "./format";
import type { Playlist, Track } from "./types";

export function AddToPlaylistDialog({
  track,
  playlists,
  onAdd,
  onCreate,
  onClose,
}: {
  track: Track;
  playlists: Playlist[];
  onAdd: (playlistId: number) => Promise<void>;
  /** Create a playlist with the song in it. */
  onCreate: (name: string) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const run = (action: Promise<void>) => {
    setError(null);
    action.catch((e: unknown) => setError(`Couldn't add the song — ${friendlyError(e)}`));
  };
  return (
    <Dialog title={`Add “${track.title}” to…`} onClose={onClose} closedby="any">
      <div className="picker-list">
        {playlists.map((p) => (
          <button
            key={p.id}
            type="button"
            className="picker-item"
            onClick={() => run(onAdd(p.id))}
          >
            <span>{p.name}</span>
            <span className="count">{p.trackCount}</span>
          </button>
        ))}
        {playlists.length === 0 && (
          <p className="picker-empty">No playlists yet — create one below.</p>
        )}
      </div>
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      <form
        className="picker-new"
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim()) run(onCreate(name.trim()));
        }}
      >
        <input
          value={name}
          placeholder="New playlist name…"
          aria-label="New playlist name"
          onChange={(e) => setName(e.target.value)}
        />
        <button type="submit" className="btn-primary" disabled={!name.trim()}>
          Create &amp; add
        </button>
      </form>
    </Dialog>
  );
}
