import { useState } from "react";
import { Dialog } from "./Dialog";
import { friendlyError } from "./format";

export function NewPlaylistDialog({
  onCreate,
  onClose,
}: {
  onCreate: (name: string) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  return (
    <Dialog title="New playlist" onClose={onClose}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!name.trim()) return;
          setError(null);
          onCreate(name.trim()).catch((e: unknown) =>
            setError(`Couldn't create the playlist — ${friendlyError(e)}`),
          );
        }}
      >
        <input
          autoFocus
          value={name}
          aria-label="Playlist name"
          placeholder="Playlist name"
          onChange={(e) => setName(e.target.value)}
        />
        {error && (
          <p className="set-error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="btn-ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn-primary" disabled={!name.trim()}>
            Create
          </button>
        </div>
      </form>
    </Dialog>
  );
}
