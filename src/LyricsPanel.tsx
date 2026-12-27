import { useEffect, useMemo, useRef, useState } from "react";
import { getLyrics, setOnlineLyrics } from "./api";
import { friendlyError } from "./format";
import { LyricsSearch } from "./LyricsSearch";
import type { Lyrics, LyricsReply, Track } from "./types";

type Shown = LyricsReply | "loading" | "failed";
type Action = "turnOn" | "search" | "retry";

const LABEL: Record<Action, string> = {
  turnOn: "Turn on online lyrics",
  search: "Search by hand",
  retry: "Try again",
};

/** Why there are no lyrics, and what can be done about it. */
function explain(shown: Exclude<Shown, "loading">): { text: string; action: Action } {
  if (shown === "failed") return { text: "The lyrics could not be loaded.", action: "retry" };
  const search: Action = shown.online ? "search" : "turnOn";
  switch (shown.kind) {
    case "off":
      return {
        text: "No lyrics in this file. Iwaks can look online, which sends the title, artist and length to LRCLIB.",
        action: "turnOn",
      };
    case "needsTags":
      return {
        text: "This file has no title or artist tag, so Iwaks can't look it up.",
        action: search,
      };
    case "tooLong":
      return { text: "This is too long to look up automatically.", action: search };
    case "instrumental":
      return { text: "This song is instrumental.", action: search };
    case "offline":
      return { text: "LRCLIB could not be reached.", action: "retry" };
    case "busy":
      return {
        text: `LRCLIB is busy. Try again in ${shown.seconds} seconds.`,
        action: "retry",
      };
    case "fileError":
      return { text: "The lyrics in this file could not be read.", action: search };
    default:
      return { text: "No lyrics found for this song.", action: search };
  }
}

/**
 * Lyrics for one track: timed lines (auto-scrolled to the active line) when
 * available, else the plain text, else why there are none.
 *
 * Shared by the player-bar popover and the Now Playing view — the parent owns
 * sizing and framing; this component only renders the content. Lyrics are only
 * looked up while it is on screen.
 */
export function LyricsPanel({ track, position }: { track: Track | null; position: number }) {
  const [shown, setShown] = useState<Shown>("loading");
  const [attempt, setAttempt] = useState(0);
  // The song the search was opened for, which may be over by now.
  const [searching, setSearching] = useState<{ track: Track; tagged: boolean } | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const path = track?.path;
  const title = track?.title;
  const artist = track?.artist;
  useEffect(() => {
    setShown("loading");
    setError(null);
    if (!path) return;
    let alive = true;
    // Nobody reads along in a minimized window, so nothing is sent for it.
    const look = () => {
      if (document.hidden) return;
      document.removeEventListener("visibilitychange", look);
      getLyrics(path)
        .then((reply) => {
          if (alive) setShown(reply);
        })
        .catch((e: unknown) => {
          console.error(e);
          if (alive) setShown("failed");
        });
    };
    document.addEventListener("visibilitychange", look);
    look();
    return () => {
      alive = false;
      document.removeEventListener("visibilitychange", look);
    };
    // Edited tags can make a song findable.
  }, [path, title, artist, attempt]);

  // LRCLIB says how long it wants to be left alone.
  const busy = typeof shown === "object" && shown.kind === "busy" ? shown : null;
  useEffect(() => {
    setWaiting(busy !== null);
    if (!busy) return;
    const t = setTimeout(() => setWaiting(false), busy.seconds * 1000);
    return () => clearTimeout(t);
  }, [busy]);

  const now = useRef(path);
  now.current = path;

  const run = (action: Action) => {
    if (action === "search") {
      if (track) setSearching({ track, tagged: typeof shown === "object" && shown.tagged });
      return;
    }
    setError(null);
    if (action === "retry") {
      setAttempt((n) => n + 1);
      return;
    }
    setOnlineLyrics(true)
      .then(() => setAttempt((n) => n + 1))
      .catch((e: unknown) => setError(`Couldn't save that setting - ${friendlyError(e)}`));
  };

  const found = typeof shown === "object" && shown.kind === "found" ? shown : null;
  const why = found || shown === "loading" ? null : explain(shown);
  return (
    <>
      {!track && <p className="lyr-empty">Play something to see its lyrics.</p>}
      {track && shown === "loading" && (
        <p className="lyr-empty" role="status">
          Looking for lyrics…
        </p>
      )}
      {found && <LyricsText lyrics={found.lyrics} position={position} />}
      {found && found.source !== "file" && (
        <p className="lyr-source">
          <span>Lyrics from LRCLIB</span>
          {found.online && (
            <button type="button" className="btn-ghost" onClick={() => run("search")}>
              Wrong lyrics?
            </button>
          )}
        </p>
      )}
      {why && (
        <div className="lyr-empty">
          <p role="status">{why.text}</p>
          <button
            type="button"
            className="btn-ghost"
            disabled={waiting && why.action === "retry"}
            onClick={() => run(why.action)}
          >
            {LABEL[why.action]}
          </button>
          {error && (
            <p className="set-error" role="alert">
              {error}
            </p>
          )}
        </div>
      )}
      {searching && (
        <LyricsSearch
          track={searching.track}
          tagged={searching.tagged}
          onPicked={(reply) => {
            setSearching(null);
            if (now.current === searching.track.path) setShown(reply);
          }}
          onClose={() => setSearching(null)}
        />
      )}
    </>
  );
}

function LyricsText({ lyrics, position }: { lyrics: Lyrics; position: number }) {
  // Active line = the last one whose timestamp is <= playback position.
  const activeIdx = useMemo(() => {
    let idx = -1;
    for (let i = 0; i < lyrics.timed.length; i++) {
      if (lyrics.timed[i].time <= position) idx = i;
      else break;
    }
    return idx;
  }, [lyrics, position]);

  const box = useRef<HTMLDivElement | null>(null);
  const activeLine = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const b = box.current;
    const el = activeLine.current;
    if (b && el) {
      const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      b.scrollTo({
        top: Math.max(0, el.offsetTop - b.clientHeight / 2),
        behavior: reduce ? "auto" : "smooth",
      });
    }
  }, [activeIdx]);

  if (lyrics.timed.length === 0) return <pre className="lyr-plain">{lyrics.plain}</pre>;
  return (
    <div className="lyr-list" ref={box}>
      {lyrics.timed.map((line, i) => (
        <div
          key={i}
          ref={i === activeIdx ? activeLine : undefined}
          className={`lyr-line${i === activeIdx ? " on" : ""}`}
        >
          {line.text}
        </div>
      ))}
    </div>
  );
}
