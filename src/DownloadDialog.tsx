import { useCallback, useEffect, useState, type FormEvent } from "react";
import { addDownload, getDownloadOptions, verifyExtension } from "./api";
import { Dialog } from "./Dialog";
import { byLine, extensionError, formatBytes, formatRate } from "./format";
import type { DownloadOption, ExtensionManifest, FoundSong } from "./types";

const remembered = (extension: string) => `iwaks.quality.${extension}`;

/** Choose a quality; the one chosen last is selected already (issue #50). */
export function DownloadDialog({
  source,
  song,
  onClose,
}: {
  source: ExtensionManifest;
  song: FoundSong;
  onClose: () => void;
}) {
  const [options, setOptions] = useState<DownloadOption[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [verify, setVerify] = useState<"needed" | "waiting" | null>(null);

  useEffect(() => {
    let alive = true;
    getDownloadOptions(source.id, song.id)
      .then((list) => {
        if (!alive) return;
        if (list === null) {
          setVerify("needed");
          return;
        }
        const last = localStorage.getItem(remembered(source.id));
        setOptions(list);
        setChosen((list.find((o) => o.id === last) ?? list[0])?.id ?? null);
      })
      .catch((e: unknown) => {
        if (alive) setError(extensionError(e));
      });
    return () => {
      alive = false;
    };
  }, [source.id, song.id, attempt]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const option = options?.find((o) => o.id === chosen);
    if (!option) return;
    setAdding(true);
    setError(null);
    try {
      await addDownload({
        extensionId: source.id,
        songId: song.id,
        optionId: option.id,
        quality: option.label,
        title: song.title,
        artist: song.artist,
        album: song.album,
        coverUrl: song.coverUrl,
      });
      localStorage.setItem(remembered(source.id), option.id);
      onClose();
    } catch (e) {
      setError(extensionError(e));
      setAdding(false);
    }
  };

  const openPage = async () => {
    setError(null);
    setVerify("waiting");
    try {
      await verifyExtension(source.id);
      setVerify(null);
      setAttempt((n) => n + 1);
    } catch (e) {
      setError(extensionError(e));
      setVerify("needed");
    }
  };

  // Once there is something to choose, Enter is enough to go on.
  const focus = useCallback((button: HTMLButtonElement | null) => button?.focus(), []);

  const failed = error !== null && options === null && verify === null;
  return (
    <Dialog title={song.title} onClose={onClose}>
      <p className="dialog-note">{byLine(song.artist, song.album)}</p>
      {song.license && <p className="dialog-note">{song.license}</p>}
      <form onSubmit={(e) => void submit(e)}>
        {verify && (
          <p className="download-wait" role="status">
            {verify === "waiting"
              ? "Finish the verification in your browser."
              : `${source.name} wants to know that you are human first.`}
          </p>
        )}
        {options === null && !failed && !verify && (
          <p className="download-wait" role="status">
            Asking {source.name} what it has. This can take a few seconds.
          </p>
        )}
        {options?.length === 0 && (
          <p className="download-wait" role="status">
            {source.name} has nothing to download for this song.
          </p>
        )}
        {options && options.length > 0 && (
          <fieldset className="quality-list">
            <legend>Quality</legend>
            {options.map((o) => (
              <label key={o.id} className="quality">
                <input
                  type="radio"
                  name="quality"
                  value={o.id}
                  checked={o.id === chosen}
                  onChange={() => setChosen(o.id)}
                />
                <span>{o.label}</span>
                <span className="quality-size">
                  {[
                    o.sampleRate === null ? "" : formatRate(o.sampleRate),
                    o.sizeBytes === null ? "" : formatBytes(o.sizeBytes),
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </label>
            ))}
          </fieldset>
        )}
        {error && (
          <p className="set-error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="btn-ghost" onClick={onClose}>
            {options?.length === 0 ? "Close" : "Cancel"}
          </button>
          {verify ? (
            <button
              type="button"
              className="btn-primary"
              disabled={verify === "waiting"}
              onClick={() => void openPage()}
            >
              Verify in browser
            </button>
          ) : failed ? (
            <button
              type="button"
              className="btn-primary"
              onClick={() => {
                setError(null);
                setAttempt(attempt + 1);
              }}
            >
              Retry
            </button>
          ) : (
            chosen !== null && (
              <button ref={focus} type="submit" className="btn-primary" disabled={adding}>
                {adding ? "Adding…" : "Download"}
              </button>
            )
          )}
        </div>
      </form>
    </Dialog>
  );
}
