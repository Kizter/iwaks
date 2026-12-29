import { useEffect, useState } from "react";
import {
  clearQueue,
  getQueue,
  playQueueAt,
  playerReshuffle,
  removeFromQueue,
  reorderQueue,
  saveQueueAsPlaylist,
} from "./api";
import { friendlyError } from "./format";
import { InlineName } from "./InlineName";
import { QueueList } from "./QueueList";
import type { PlayerState, Track } from "./types";

/** The session queue: reorder, remove, reshuffle, save, clear (issue #37). */
export function QueuePanel({
  state,
  onSaved,
}: {
  state: PlayerState;
  /** A playlist was created from the queue. Without it only the list is shown. */
  onSaved?: () => void;
}) {
  const [tracks, setTracks] = useState<Track[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // `queueVersion` is the only signal for a reshuffle, where the index, length
  // and shuffle flag all stay put.
  const signature = `${state.index}|${state.listLen}|${state.shuffle}|${state.queueVersion}`;
  useEffect(() => {
    let alive = true;
    getQueue()
      .then((q) => {
        if (alive) setTracks(q);
      })
      .catch((e) => {
        if (alive) setError(`Couldn't load the queue — ${friendlyError(e)}`);
      });
    return () => {
      alive = false;
    };
  }, [signature]);

  const run = async (failed: string, action: () => Promise<unknown>) => {
    setError(null);
    setNotice(null);
    try {
      await action();
      setTracks(await getQueue());
      return true;
    } catch (e) {
      setError(`${failed} — ${friendlyError(e)}`);
      return false;
    }
  };

  const save = async (name: string) => {
    if (await run("Couldn't save the queue", () => saveQueueAsPlaylist(name))) {
      setSaving(false);
      setNotice(`Saved as “${name}”`);
      onSaved?.();
    }
  };

  return (
    <>
      {onSaved && tracks !== null && tracks.length > 0 && (
        <div className="panel-actions">
          {saving ? (
            <InlineName
              initial=""
              placeholder="Playlist name…"
              onSave={(name) => void save(name)}
              onCancel={() => setSaving(false)}
            />
          ) : (
            <>
              <button
                type="button"
                className="btn-ghost"
                title="Shuffle the tracks after the current one"
                onClick={() => void run("Couldn't reshuffle", playerReshuffle)}
              >
                Reshuffle
              </button>
              <button type="button" className="btn-ghost" onClick={() => setSaving(true)}>
                Save as playlist
              </button>
              <button
                type="button"
                className="btn-danger"
                onClick={() => void run("Couldn't clear the queue", clearQueue)}
              >
                Clear queue
              </button>
            </>
          )}
        </div>
      )}
      {error && (
        <p className="panel-note error" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="panel-note" role="status">
          {notice}
        </p>
      )}
      <div className="panel-body">
        {tracks === null ? null : tracks.length === 0 ? (
          <div className="empty">
            <h2>The queue is empty</h2>
            <p>Play anything and it will line up here.</p>
          </div>
        ) : (
          <QueueList
            tracks={tracks}
            playingPath={state.current?.path ?? null}
            onPlay={(position) => void run("Couldn't play it", () => playQueueAt(position))}
            onReorder={(from, to) => void run("Reorder failed", () => reorderQueue(from, to))}
            onRemove={(position) =>
              void run("Couldn't remove the track", () => removeFromQueue(position))
            }
          />
        )}
      </div>
    </>
  );
}
