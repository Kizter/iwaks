import { useCallback, useEffect, useState, type FormEvent } from "react";
import { addDownload, getDownloadOptions, verifyExtension } from "./api";
import { Dialog } from "./Dialog";
import { Elsewhere } from "./Elsewhere";
import { byLine, extensionError, formatBytes, formatRate } from "./format";
import type { DownloadOption, ExtensionManifest, FoundSong } from "./types";

const remembered = (extension: string) => `iwaks.quality.${extension}`;

/**
 * Choose a quality; the one chosen last is selected already (issue #50). When
 * the extension has nothing to download, as one made to search only, the same
 * song is looked for in the others, and the user chooses from which it comes.
 */
export function DownloadDialog({
  source: asked,
  song: wanted,
  others,
  onStandIn,
  onClose,
}: {
  source: ExtensionManifest;
  song: FoundSong;
  /** Other extensions that are switched on. */
  others: ExtensionManifest[];
  /** The song will come from this extension instead. */
  onStandIn: (source: ExtensionManifest, song: FoundSong) => void;
  onClose: () => void;
}) {
  const [picked, setPicked] = useState<{ source: ExtensionManifest; song: FoundSong } | null>(null);
  const { source, song } = picked ?? { source: asked, song: wanted };
  // Extensions that had nothing for this song.
  const [empty, setEmpty] = useState<ExtensionManifest[]>([]);
  const looking = empty.length > 0 && picked === null;
  const [options, setOptions] = useState<DownloadOption[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [verify, setVerify] = useState<"needed" | "waiting" | null>(null);

  useEffect(() => {
    if (looking) return;
    let alive = true;
    getDownloadOptions(source.id, song.id)
      .then((list) => {
        if (!alive) return;
        if (list === null) {
          setVerify("needed");
          return;
        }
        if (list.length === 0) {
          setEmpty((all) => [...all, source]);
          setPicked(null);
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
  }, [source, song.id, attempt, looking]);

  const pick = (next: { source: ExtensionManifest; song: FoundSong } | null) => {
    setPicked(next);
    setOptions(null);
    setChosen(null);
    setError(null);
    setVerify(null);
  };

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
      if (picked) onStandIn(source, song);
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
    <Dialog title={wanted.title} onClose={onClose}>
      <p className="dialog-note">{byLine(wanted.artist, wanted.album)}</p>
      {picked && (
        <p className="dialog-note">
          From {source.name}: {song.title}, {byLine(song.artist, song.album)}
        </p>
      )}
      {song.license && <p className="dialog-note">{song.license}</p>}
      <form onSubmit={(e) => void submit(e)}>
        {verify && (
          <p className="download-wait" role="status">
            {verify === "waiting"
              ? "Finish the verification in your browser."
              : `${source.name} wants to know that you are human first.`}
          </p>
        )}
        {options === null && !failed && !verify && !looking && (
          <p className="download-wait" role="status">
            Asking {source.name} what it has. This can take a few seconds.
          </p>
        )}
        {empty.length > 0 && (
          // Kept while a quality is chosen, so that going back does not search again.
          <div hidden={!looking}>
            <p className="download-wait" role="status">
              {empty[empty.length - 1].name} has nothing to download for this song.
            </p>
            <Elsewhere
              song={wanted}
              sources={others}
              without={empty}
              onPick={(source, song) => pick({ source, song })}
            />
          </div>
        )}
        {options && (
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
            {looking ? "Close" : "Cancel"}
          </button>
          {picked && (
            <button
              type="button"
              className="btn-ghost"
              disabled={adding || verify === "waiting"}
              onClick={() => pick(null)}
            >
              Back
            </button>
          )}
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
