import { useCallback, useEffect, useState } from "react";
import { searchExtension, verifyExtension } from "./api";
import { byLine, extensionError, formatDuration } from "./format";
import { queryFor, sameSong } from "./sameSong";
import type { ExtensionManifest, FoundSong } from "./types";

type Answer =
  | { kind: "found"; song: FoundSong }
  | { kind: "none" }
  | { kind: "verify"; waiting: boolean; error: string | null }
  | { kind: "failed" };

/** The same song in other extensions, for the user to choose from. */
export function Elsewhere({
  song,
  sources,
  without,
  onPick,
}: {
  song: FoundSong;
  sources: ExtensionManifest[];
  /** Turned out to have nothing to download. */
  without: ExtensionManifest[];
  onPick: (source: ExtensionManifest, song: FoundSong) => void;
}) {
  // An extension that is not here yet is still being asked.
  const [answers, setAnswers] = useState<Record<string, Answer>>({});
  // What is asked does not change while the dialog is open.
  const [asked] = useState({ song, sources });

  const look = useCallback(
    async (id: string): Promise<Answer> => {
      try {
        const page = await searchExtension(id, queryFor(asked.song), 1);
        if (page.needsVerification) return { kind: "verify", waiting: false, error: null };
        const match = sameSong(asked.song, page.items);
        return match ? { kind: "found", song: match } : { kind: "none" };
      } catch (e) {
        console.error(e);
        return { kind: "failed" };
      }
    },
    [asked],
  );

  useEffect(() => {
    let alive = true;
    for (const { id } of asked.sources) {
      void look(id).then((answer) => {
        if (alive) setAnswers((all) => ({ ...all, [id]: answer }));
      });
    }
    return () => {
      alive = false;
    };
  }, [asked, look]);

  const verify = async (id: string) => {
    const say = (answer: Answer) => setAnswers((all) => ({ ...all, [id]: answer }));
    say({ kind: "verify", waiting: true, error: null });
    try {
      await verifyExtension(id);
    } catch (e) {
      say({ kind: "verify", waiting: false, error: extensionError(e) });
      return;
    }
    say(await look(id));
  };

  const left = asked.sources.filter((s) => !without.some((w) => w.id === s.id));
  const waiting = left.filter((s) => !answers[s.id]);
  const failed = left.filter((s) => answers[s.id]?.kind === "failed");
  const found = left.some((s) => answers[s.id]?.kind === "found");
  const status =
    left.length === 0
      ? "To download it, install an extension that can download, or switch one on."
      : waiting.length > 0
        ? `Looking for the same song in ${waiting.map((s) => s.name).join(", ")}.`
        : found
          ? "The same song is available from:"
          : "No other extension was found to have the same song.";
  return (
    <>
      <p className="dialog-note" role="status">
        {status}
      </p>
      <ul className="result-list">
        {left.map((source) => {
          const answer = answers[source.id];
          if (answer?.kind === "found") {
            const { title, artist, album, durationMs, qualities } = answer.song;
            return (
              <li key={source.id} className="elsewhere-row">
                <span className="track-main">
                  <span className="track-title">{source.name}</span>
                  <span className="track-sub">
                    {title}, {byLine(artist, album)}
                  </span>
                </span>
                <span className="track-meta">
                  {qualities.map((q) => (
                    <span className="track-badge" key={q}>
                      {q}
                    </span>
                  ))}
                  <span className="track-dur">
                    {durationMs === null ? "" : formatDuration(durationMs)}
                  </span>
                </span>
                <button
                  type="button"
                  className="btn-ghost"
                  aria-label={`Choose ${source.name}`}
                  onClick={() => onPick(source, answer.song)}
                >
                  Choose
                </button>
              </li>
            );
          }
          if (answer?.kind === "verify") {
            return (
              <li key={source.id} className="elsewhere-row">
                <span className="track-main">
                  <span className="track-title">{source.name}</span>
                  <span className="track-sub">
                    {answer.waiting
                      ? "Finish the verification in your browser."
                      : (answer.error ?? "Wants to know that you are human first.")}
                  </span>
                </span>
                <span />
                <button
                  type="button"
                  className="btn-ghost"
                  aria-label={`Verify ${source.name} in browser`}
                  disabled={answer.waiting}
                  onClick={() => void verify(source.id)}
                >
                  Verify
                </button>
              </li>
            );
          }
          return null;
        })}
      </ul>
      {failed.length > 0 && (
        <p className="dialog-note">Could not be searched: {failed.map((s) => s.name).join(", ")}.</p>
      )}
    </>
  );
}