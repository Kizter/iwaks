import { useCallback, useEffect, useRef, useState } from "react";
import { Cover } from "./Cover";
import { LyricsPanel } from "./LyricsPanel";
import { Panel } from "./Panel";
import { QueuePanel } from "./QueuePanel";
import { SoundPanel, soundSummary } from "./SoundPanel";
import { formatDuration } from "./format";
import {
  playerNext,
  playerPrev,
  playerSeek,
  playerSetRepeat,
  playerSetShuffle,
  playerSetVolume,
  playerToggleMute,
  playerTogglePlay,
  toggleMiniPlayer,
} from "./api";
import type { PlayerState, RepeatMode } from "./types";
import {
  ListBullets,
  MusicNotes,
  Pause,
  PictureInPicture,
  Play,
  Repeat,
  RepeatOnce,
  Shuffle,
  SkipBack,
  SkipForward,
  SlidersHorizontal,
  SpeakerHigh,
  SpeakerSlash,
  type Icon,
} from "@phosphor-icons/react";

type PanelId = "queue" | "sound" | "lyrics";

/** Panels above the bar; only one is open at a time (issue #37). */
const PANELS: Array<{ id: PanelId; label: string; icon: Icon }> = [
  { id: "queue", label: "Queue", icon: ListBullets },
  { id: "sound", label: "Sound", icon: SlidersHorizontal },
  { id: "lyrics", label: "Lyrics", icon: MusicNotes },
];

const REPEAT_ORDER: RepeatMode[] = ["off", "all", "one"];
const REPEAT_TITLE: Record<RepeatMode, string> = {
  off: "Repeat: off",
  all: "Repeat: all",
  one: "Repeat: one",
};

/** Always-visible bottom bar: now-playing, transport, seek, repeat, volume. */
export default function PlayerBar({
  state,
  nowPlaying,
  onToggleNowPlaying,
  onQueueSaved,
}: {
  state: PlayerState | null;
  nowPlaying?: boolean;
  onToggleNowPlaying?: () => void;
  /** A playlist was created from the queue panel. */
  onQueueSaved: () => void;
}) {
  const [drag, setDrag] = useState<number | null>(null);
  const [volDraft, setVolDraft] = useState<number | null>(null);
  const [panel, setPanel] = useState<PanelId | null>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const cur = state?.current ?? null;
  const hasTrack = cur !== null;
  const playing = hasTrack && !state!.paused && !state!.stopped;
  const duration = state?.duration ?? 0;
  const position = state?.position ?? 0;
  const shownPos = drag !== null ? drag : Math.min(position, duration || 0);
  const volume = state?.volume ?? 0;
  const shownVolume = volDraft ?? volume;
  const repeat = state?.repeat ?? "off";
  const shuffle = state?.shuffle ?? false;
  const mute = state?.mute ?? false;

  const closePanel = useCallback(() => {
    // Keep the keyboard where it was before the panel took it.
    if (document.activeElement?.closest(".panel")) opener.current?.focus();
    setPanel(null);
  }, []);

  // Escape closes the panel before anything behind it (Now Playing listens for
  // it too), but a dialog on top or a text field being edited goes first.
  useEffect(() => {
    if (!panel) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector('[aria-modal="true"]')) return;
      if ((e.target as Element).closest?.("input:not([type='range']), textarea, select")) return;
      e.stopPropagation();
      closePanel();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [panel, closePanel]);

  const commitSeek = () => {
    if (drag !== null) {
      void playerSeek(drag);
      setDrag(null);
    }
  };

  const cycleRepeat = () => {
    if (!state) return;
    const i = Math.max(0, REPEAT_ORDER.indexOf(state.repeat));
    void playerSetRepeat(REPEAT_ORDER[(i + 1) % REPEAT_ORDER.length]);
  };

  /** Fire the pending volume change once, on release (pointer/key) or blur. */
  const commitVolume = () => {
    if (volDraft !== null) {
      void playerSetVolume(volDraft);
      setVolDraft(null);
    }
  };

  return (
    <>
      <footer className="player-bar" aria-label="Player">
        <div className="pb-left">
          {cur ? (
            onToggleNowPlaying ? (
              <button
                type="button"
                className="pb-open"
                onClick={onToggleNowPlaying}
                aria-label={nowPlaying ? "Close Now Playing" : "Open Now Playing"}
                aria-pressed={nowPlaying}
                title={nowPlaying ? "Close Now Playing" : "Open Now Playing"}
              >
                <span className="pb-art">
                  <Cover track={cur} />
                </span>
                <span className="pb-meta">
                  <span className="pb-title">{cur.title}</span>
                  <span className="pb-sub">{cur.artist ?? "Unknown artist"}</span>
                </span>
              </button>
            ) : (
              <>
                <span className="pb-art">
                  <Cover track={cur} />
                </span>
                <span className="pb-meta">
                  <span className="pb-title">{cur.title}</span>
                  <span className="pb-sub">{cur.artist ?? "Unknown artist"}</span>
                </span>
              </>
            )
          ) : (
            <span className="pb-empty">{state ? "Nothing playing" : "Playback unavailable"}</span>
          )}
        </div>

        <div className="pb-center">
          <div className="pb-controls">
            <button
              className="icon-btn"
              onClick={() => void playerPrev()}
              disabled={!state}
              aria-label="Previous track"
              title="Previous track"
            >
              <SkipBack size={18} aria-hidden="true" />
            </button>
            <button
              className="icon-btn play-main"
              onClick={() => void playerTogglePlay()}
              disabled={!state}
              aria-label={playing ? "Pause" : "Play"}
              title={playing ? "Pause" : "Play"}
            >
              {playing ? (
                <Pause size={20} aria-hidden="true" />
              ) : (
                <Play size={20} aria-hidden="true" />
              )}
            </button>
            <button
              className="icon-btn"
              onClick={() => void playerNext()}
              disabled={!state}
              aria-label="Next track"
              title="Next track"
            >
              <SkipForward size={18} aria-hidden="true" />
            </button>
          </div>
          <div className="pb-time">
            <span>{formatDuration(shownPos * 1000)}</span>
            <input
              type="range"
              className="seek"
              min={0}
              max={Math.max(1, Math.floor(duration))}
              step={1}
              value={shownPos}
              disabled={!hasTrack}
              aria-label="Seek"
              onChange={(e) => setDrag(Number(e.target.value))}
              onPointerUp={commitSeek}
              onKeyUp={commitSeek}
              // Commit a pending seek when focus leaves or the pointer is
              // cancelled, instead of silently discarding the dragged value.
              onBlur={commitSeek}
              onPointerCancel={commitSeek}
            />
            <span>{formatDuration(duration * 1000)}</span>
          </div>
        </div>

        <div className="pb-right">
          <button
            className={`icon-btn${shuffle ? " repeat-on" : ""}`}
            onClick={() => void playerSetShuffle(!shuffle)}
            disabled={!state}
            title={shuffle ? "Shuffle on — click to turn off" : "Shuffle — randomize the rest of the list"}
            aria-label="Shuffle"
            aria-pressed={shuffle}
          >
            <Shuffle size={18} aria-hidden="true" />
          </button>
          <button
            className={`icon-btn${repeat !== "off" ? " repeat-on" : ""}`}
            onClick={cycleRepeat}
            disabled={!state}
            title={REPEAT_TITLE[repeat]}
            aria-label={REPEAT_TITLE[repeat]}
            aria-pressed={repeat !== "off"}
          >
            {repeat === "one" ? (
              <RepeatOnce size={18} aria-hidden="true" />
            ) : (
              <Repeat size={18} aria-hidden="true" />
            )}
          </button>
          {PANELS.map(({ id, label, icon: PanelIcon }) => {
            const active = id === "sound" && state ? soundSummary(state) : [];
            return (
              <button
                key={id}
                type="button"
                className={`icon-btn panel-btn${active.length > 0 ? " repeat-on" : ""}`}
                onClick={(e) => {
                  opener.current = e.currentTarget;
                  setPanel((p) => (p === id ? null : id));
                }}
                disabled={!state}
                title={[label, ...active].join(" · ")}
                aria-label={label}
                aria-expanded={panel === id}
              >
                <PanelIcon size={18} aria-hidden="true" />
              </button>
            );
          })}
          <button
            className="icon-btn"
            onClick={() => void toggleMiniPlayer()}
            disabled={!state}
            title="Always-on-top mini player window"
            aria-label="Open mini player window"
          >
            <PictureInPicture size={18} aria-hidden="true" />
          </button>
          <button
            className="icon-btn"
            onClick={() => void playerToggleMute()}
            disabled={!state}
            aria-label={mute ? "Unmute" : "Mute"}
            title={mute ? "Unmute" : "Mute"}
          >
            {mute ? (
              <SpeakerSlash size={18} aria-hidden="true" />
            ) : (
              <SpeakerHigh size={18} aria-hidden="true" />
            )}
          </button>
          <input
            type="range"
            className="vol"
            min={0}
            max={100}
            step={1}
            value={shownVolume}
            disabled={!state}
            aria-label="Volume"
            // Draft-then-commit (mirrors the EQ/seek sliders): the thumb follows
            // the local value during a drag, one IPC invoke lands on release.
            onChange={(e) => setVolDraft(Number(e.target.value))}
            onPointerUp={commitVolume}
            onKeyUp={commitVolume}
            onBlur={commitVolume}
          />
        </div>
      </footer>
      {state && (
        <>
          <Panel open={panel === "queue"} title="Queue" className="panel-queue" onClose={closePanel}>
            <QueuePanel state={state} onSaved={onQueueSaved} />
          </Panel>
          <Panel open={panel === "sound"} title="Sound" className="panel-sound" onClose={closePanel}>
            <SoundPanel state={state} />
          </Panel>
          <Panel
            open={panel === "lyrics"}
            title="Lyrics"
            className="panel-lyrics"
            onClose={closePanel}
          >
            <div className="panel-body">
              <LyricsPanel path={cur?.path ?? null} position={position} />
            </div>
          </Panel>
        </>
      )}
    </>
  );
}