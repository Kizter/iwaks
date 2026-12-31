import { useState } from "react";
import { useBusy } from "./busy";

/** Small inline input for naming/renaming a playlist in place. */
export function InlineName({
  initial,
  placeholder,
  onSave,
  onCancel,
}: {
  initial: string;
  placeholder?: string;
  onSave: (name: string) => void;
  onCancel: () => void;
}) {
  const [draft, setDraft] = useState(initial);
  useBusy(true);
  return (
    <form
      className="inline-name"
      onSubmit={(e) => {
        e.preventDefault();
        if (draft.trim()) onSave(draft.trim());
      }}
    >
      <input
        autoFocus
        value={draft}
        placeholder={placeholder}
        aria-label="Playlist name"
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") onCancel();
        }}
      />
      <button type="submit" className="btn-ghost" disabled={!draft.trim()}>
        Save
      </button>
      <button type="button" className="btn-ghost" onClick={onCancel}>
        Cancel
      </button>
    </form>
  );
}
