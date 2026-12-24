import { useState } from "react";
import { writeTags } from "./api";
import { friendlyError } from "./format";
import type { Track } from "./types";

/** Trimmed value or `null` when blank (blank fields remove the tag). */
function blankField(s: string): string | null {
  const t = s.trim();
  return t ? t : null;
}

/**
 * Modal tag editor (M4 slice 4): edit the 8 core tag fields of one track.
 * Saving writes the file via `write_tags` (a `.bak` backup is created first)
 * and refreshes the library row; the dialog stays open on failure. Blank
 * fields remove that tag from the file.
 */
export function TagEditor({
  track,
  onCancel,
  onSaved,
}: {
  track: Track;
  onCancel: () => void;
  onSaved: () => void;
}) {
  const [title, setTitle] = useState(track.title);
  const [artist, setArtist] = useState(track.artist ?? "");
  const [album, setAlbum] = useState(track.album ?? "");
  const [albumArtist, setAlbumArtist] = useState(track.albumArtist ?? "");
  const [genre, setGenre] = useState(track.genre ?? "");
  const [year, setYear] = useState(track.year?.toString() ?? "");
  const [trackNo, setTrackNo] = useState(track.trackNo?.toString() ?? "");
  const [discNo, setDiscNo] = useState(track.discNo?.toString() ?? "");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  /** "" → `null` (removes the tag); malformed input → "invalid". */
  const parseNum = (v: string): number | null | "invalid" => {
    const t = v.trim();
    if (!t) return null;
    const n = Number(t);
    return Number.isInteger(n) && n >= 0 ? n : "invalid";
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const y = parseNum(year);
    const tn = parseNum(trackNo);
    const dn = parseNum(discNo);
    if (y === "invalid" || tn === "invalid" || dn === "invalid") {
      setError("Year, track and disc numbers must be whole numbers.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await writeTags(track.path, {
        title,
        artist: blankField(artist),
        album: blankField(album),
        albumArtist: blankField(albumArtist),
        genre: blankField(genre),
        year: y,
        trackNo: tn,
        discNo: dn,
      });
      onSaved();
    } catch (err) {
      setError(`Couldn't save tags — ${friendlyError(err)}`);
      setSaving(false);
    }
  };

  return (
    <div className="picker-backdrop" onClick={onCancel}>
      <div
        className="picker tag-editor"
        role="dialog"
        aria-modal="true"
        aria-label="Edit tags"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 className="tag-editor-title">Edit tags</h2>
        <p className="tag-editor-path" title={track.path}>
          {track.path}
        </p>
        <form onSubmit={submit}>
          <div className="tag-grid">
            <label className="tag-field tag-field-wide">
              <span>Title</span>
              <input
                autoFocus
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                aria-label="Title"
              />
            </label>
            <label className="tag-field">
              <span>Artist</span>
              <input value={artist} onChange={(e) => setArtist(e.target.value)} />
            </label>
            <label className="tag-field">
              <span>Album</span>
              <input value={album} onChange={(e) => setAlbum(e.target.value)} />
            </label>
            <label className="tag-field">
              <span>Album artist</span>
              <input value={albumArtist} onChange={(e) => setAlbumArtist(e.target.value)} />
            </label>
            <label className="tag-field">
              <span>Genre</span>
              <input value={genre} onChange={(e) => setGenre(e.target.value)} />
            </label>
          </div>
          <div className="tag-nums">
            <label className="tag-field">
              <span>Year</span>
              <input
                inputMode="numeric"
                placeholder="—"
                value={year}
                onChange={(e) => setYear(e.target.value)}
              />
            </label>
            <label className="tag-field">
              <span>Track #</span>
              <input
                inputMode="numeric"
                placeholder="—"
                value={trackNo}
                onChange={(e) => setTrackNo(e.target.value)}
              />
            </label>
            <label className="tag-field">
              <span>Disc #</span>
              <input
                inputMode="numeric"
                placeholder="—"
                value={discNo}
                onChange={(e) => setDiscNo(e.target.value)}
              />
            </label>
          </div>
          {error && (
            <p className="tag-editor-error" role="alert">
              {error}
            </p>
          )}
          <p className="tag-editor-note">
            A backup (<code>.bak</code>) of the original file is created before saving. Blank
            fields remove that tag.
          </p>
          <div className="tag-editor-actions">
            <button type="button" className="btn-ghost" onClick={onCancel} disabled={saving}>
              Cancel
            </button>
            <button type="submit" className="btn-primary" disabled={saving}>
              {saving ? "Saving…" : "Save tags"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
