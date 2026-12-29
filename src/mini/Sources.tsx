import { useEffect, useState } from "react";
import { ListBullets, Queue as QueueIcon } from "@phosphor-icons/react";
import { getPlaylistTracks, getQueue, listPlaylists, playTracks } from "../api";
import { friendlyError } from "../format";
import type { Playlist, Track } from "../types";

/** The queue from its start, or a playlist. */
export function Sources({ onPlayed }: { onPlayed: () => void }) {
  const [playlists, setPlaylists] = useState<Playlist[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    listPlaylists()
      .then((list) => alive && setPlaylists(list))
      .catch((e) => alive && setError(friendlyError(e)));
    return () => {
      alive = false;
    };
  }, []);

  const play = async (load: () => Promise<Track[] | null>) => {
    setError(null);
    try {
      const tracks = await load();
      if (!tracks?.length) return setError("There are no songs in there.");
      await playTracks(tracks, 0);
      onPlayed();
    } catch (e) {
      setError(friendlyError(e));
    }
  };

  return (
    <div className="mini-source-list">
      {error && (
        <p className="panel-note error" role="alert">
          {error}
        </p>
      )}
      <ul>
        <li>
          <button type="button" onClick={() => void play(getQueue)}>
            <QueueIcon size={16} aria-hidden="true" />
            <span className="mini-source-name">Queue (session)</span>
          </button>
        </li>
        {playlists?.map((p) => (
          <li key={p.id}>
            <button type="button" onClick={() => void play(() => getPlaylistTracks(p.id))}>
              <ListBullets size={16} aria-hidden="true" />
              <span className="mini-source-name">{p.name}</span>
              <span className="mini-source-count">{p.trackCount}</span>
            </button>
          </li>
        ))}
      </ul>
      {playlists?.length === 0 && (
        <p className="panel-note">No playlists yet. Create one in the main window.</p>
      )}
    </div>
  );
}
