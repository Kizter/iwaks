// The always-on-top mini player window (`#mini` in the URL). Player state comes
// through the same app-wide events as in the main window. The backend owns the
// size and place of the window; this only asks for a shape or for a panel.

import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { CaretDown } from "@phosphor-icons/react";
import {
  getPlayerState,
  listenMiniAbove,
  listenPlayer,
  miniOpensAbove,
  miniRescaled,
  setMiniPanel,
  setMiniShape,
} from "../api";
import { attempt, onFailedAttempt } from "../attempt";
import { Cover, NoteIcon } from "../Cover";
import { byLine, formatBadge, friendlyError, playFailure } from "../format";
import { LyricsPanel } from "../LyricsPanel";
import { QueuePanel } from "../QueuePanel";
import { SeekBar } from "../SeekBar";
import type { MiniShape, PlayerState } from "../types";
import { useTransportKeys } from "../useTransportKeys";
import { Controls, WindowButtons, type PanelId } from "./controls";
import { Marquee } from "./Marquee";
import { Sources, type Source } from "./Sources";
import "./mini.css";

const TITLES: Record<PanelId, string> = {
  lyrics: "Lyrics",
  queue: "Queue",
  sources: "Choose what to play",
};
/** How long a failed action stays in the place of the artist. */
const ERROR_MS = 6000;

const KEEPS_THE_MOUSE =
  "button, input, select, textarea, a, dialog, .mini-flyout, .mini-panel-body";

export function MiniPlayer({ initial = "compact" }: { initial?: MiniShape }) {
  const [state, setState] = useState<PlayerState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [shape, setShape] = useState(initial);
  const [panel, setPanel] = useState<PanelId | null>(null);
  /** The panel is above the player, because there was no room below. */
  const [above, setAbove] = useState(false);
  const [source, setSource] = useState<Source | null>(null);

  useEffect(() => {
    let alive = true;
    let unlisten = () => {};
    getPlayerState()
      // A newer one may have arrived as an event already.
      .then((s) => alive && setState((now) => now ?? s))
      .catch((e) => alive && setError(friendlyError(e)));
    void listenPlayer(
      (s) => alive && setState(s),
      (message) => alive && setError(friendlyError(message)),
    ).then((un) => {
      if (alive) unlisten = un;
      else un();
    });
    return () => {
      alive = false;
      unlisten();
    };
  }, []);

  useEffect(() => {
    const listening = listenMiniAbove(setAbove);
    return () => void listening.then((stop) => stop());
  }, []);

  useEffect(() => onFailedAttempt(setError), []);
  useEffect(() => {
    if (!error) return;
    const timer = setTimeout(() => setError(null), ERROR_MS);
    return () => clearTimeout(timer);
  }, [error]);

  useTransportKeys();

  // One change of the window after the other, however fast the clicks come.
  const last = useRef<Promise<void>>(Promise.resolve());
  const shown = useRef<PanelId | null>(null);
  const change = useCallback((step: () => Promise<void>) => {
    last.current = last.current.then(() => attempt(step));
  }, []);

  // The keyboard goes back to the button that opened the panel.
  const opener = useRef<HTMLElement | null>(null);

  /** `next` gets the panel shown by then, after all clicks before this one. */
  const show = useCallback(
    (next: (now: PanelId | null) => PanelId | null) =>
      change(async () => {
        const wanted = next(shown.current);
        if (wanted === shown.current) return;
        const focused = document.activeElement as HTMLElement | null;
        if (wanted && !focused?.closest(".mini-panel")) opener.current = focused;
        if (!wanted) {
          await setMiniPanel(false);
          if (document.activeElement?.closest(".mini-panel")) opener.current?.focus();
        } else if (!shown.current) {
          // Known before the window grows, so the player does not jump.
          setAbove(await miniOpensAbove());
          await setMiniPanel(true);
        }
        shown.current = wanted;
        setPanel(wanted);
      }),
    [change],
  );

  const toShape = (wanted: MiniShape) =>
    change(async () => {
      setAbove(await setMiniShape(wanted));
      setShape(wanted);
      // For when the page is loaded again.
      history.replaceState(null, "", wanted === "square" ? "#mini-square" : "#mini");
    });

  // A page that was loaded again shows no panel.
  useEffect(() => change(async () => void (await setMiniPanel(false))), [change]);

  useEffect(() => {
    let query: MediaQueryList;
    const watch = () => {
      query = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      query.addEventListener?.("change", onScale, { once: true });
    };
    const onScale = () => {
      void attempt(miniRescaled);
      watch();
    };
    watch();
    return () => query.removeEventListener?.("change", onScale);
  }, []);

  useEffect(() => {
    if (!panel) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector("dialog[open]")) return;
      show(() => null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [panel, show]);

  const cur = state?.current ?? null;
  const playing = !!cur && !state!.paused && !state!.stopped;
  const problem = error ?? (state?.failure ? playFailure(state.failure) : null);
  const square = shape === "square";

  // The window has no frame: it moves with whatever is not a control.
  const startDrag = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest(KEEPS_THE_MOUSE)) return;
    void getCurrentWindow().startDragging();
  };

  return (
    <div
      className="mini"
      data-shape={shape}
      data-above={above}
      data-panel={panel !== null}
      onMouseDown={startDrag}
    >
      <main className="mini-player" aria-label="Mini player">
        <span className="mini-art">
          {cur ? <Cover track={cur} size={square ? 72 : 32} full={square} /> : <NoteIcon size={32} />}
        </span>
        {square && (
          <span className="mini-blur" aria-hidden="true">
            {cur && <Cover track={cur} />}
          </span>
        )}
        <WindowButtons shape={shape} onShape={toShape} />
        <div className="mini-info">
          <div className="mini-song">
            <span className="mini-title-line">
              <span className="mini-title" title={cur?.title}>
                {cur ? cur.title : "Iwaks"}
              </span>
              {cur && <span className="track-badge">{formatBadge(cur.format)}</span>}
            </span>
            {problem ? (
              <span className="mini-sub mini-error" role="alert">
                <Marquee text={problem} running />
              </span>
            ) : (
              <span className="mini-sub">
                <Marquee
                  text={
                    cur
                      ? byLine(cur.artist, cur.album)
                      : state
                        ? "Nothing playing"
                        : "Playback unavailable"
                  }
                  running={playing}
                />
              </span>
            )}
          </div>
          <SeekBar state={state} className="mini-time" remaining />
          <Controls
            state={state}
            panel={panel}
            onPanel={(id) => show((now) => (now === id ? null : id))}
          />
        </div>
      </main>
      {panel && state && (
        <section className={`mini-panel mini-${panel}`} aria-label={TITLES[panel]}>
          <div className="mini-panel-head">
            <button
              type="button"
              className="icon-btn"
              aria-label={`Close ${TITLES[panel].toLowerCase()}`}
              title="Close"
              onClick={() => show(() => null)}
            >
              <CaretDown size={14} aria-hidden="true" />
            </button>
            <h2>{TITLES[panel]}</h2>
          </div>
          <div className="mini-panel-body">
            {panel === "lyrics" && (
              <div className="panel-body">
                <LyricsPanel track={cur} position={state.position} />
              </div>
            )}
            {panel === "queue" && <QueuePanel state={state} />}
            {panel === "sources" && (
              <Sources
                chosen={source}
                onPlayed={(chosen) => {
                  setSource(chosen);
                  // Unless another panel was opened meanwhile.
                  show((now) => (now === "sources" ? null : now));
                }}
              />
            )}
          </div>
        </section>
      )}
    </div>
  );
}
