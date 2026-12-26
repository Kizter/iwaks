import { useState } from "react";
import { deleteTrack } from "./api";
import { Dialog } from "./Dialog";
import { friendlyError } from "./format";
import type { Track } from "./types";

/** Asks before a song's file goes to the Recycle Bin. */
export function DeleteDialog({
  track,
  onDeleted,
  onClose,
}: {
  track: Track;
  onDeleted: () => void;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      // Windows may ask as well, and the answer can be no.
      if ((await deleteTrack(track.id)) === false) onClose();
      else onDeleted();
    } catch (e) {
      setError(friendlyError(e));
      setBusy(false);
    }
  };
  return (
    <Dialog title={`Delete “${track.title}”?`} onClose={() => !busy && onClose()}>
      <p className="dialog-note">
        Its file moves to the Recycle Bin, where you can restore it. The song also leaves your
        playlists and the queue.
      </p>
      <p className="dialog-note dialog-path">{track.path}</p>
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      <p className="visually-hidden" role="status">
        {busy ? "Deleting…" : ""}
      </p>
      <div className="dialog-actions">
        <button type="button" className="btn-ghost" aria-disabled={busy} onClick={() => !busy && onClose()}>
          Cancel
        </button>
        <button
          type="button"
          className="btn-danger"
          aria-disabled={busy}
          onClick={() => !busy && void remove()}
        >
          {busy ? "Deleting…" : "Move to Recycle Bin"}
        </button>
      </div>
    </Dialog>
  );
}
