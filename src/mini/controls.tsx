import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  ArrowsOutSimple,
  DotsThree,
  ListBullets,
  Minus,
  Pause,
  Play,
  Playlist,
  Rectangle,
  Repeat,
  RepeatOnce,
  Shuffle,
  SkipBack,
  SkipForward,
  SpeakerHigh,
  SpeakerSlash,
  Square,
  MusicNotes,
  X,
  type Icon,
} from "@phosphor-icons/react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  openMain,
  playerNext,
  playerPrev,
  playerSetRepeat,
  playerSetShuffle,
  playerToggleMute,
  playerTogglePlay,
} from "../api";
import { attempt } from "../attempt";
import type { MiniShape, PlayerState, RepeatMode } from "../types";
import { VolumeSlider } from "../VolumeSlider";

export type PanelId = "lyrics" | "queue" | "sources";

function IconButton({
  label,
  icon: Glyph,
  on,
  size = 18,
  ...rest
}: {
  label: string;
  icon: Icon;
  /** Shown as switched on. */
  on?: boolean;
  size?: number;
} & Omit<React.ComponentProps<"button">, "aria-label" | "title" | "children">) {
  return (
    <button
      type="button"
      {...rest}
      className={["icon-btn", on && "repeat-on", rest.className].filter(Boolean).join(" ")}
      aria-label={label}
      title={label}
    >
      <Glyph size={size} aria-hidden="true" />
    </button>
  );
}

/** A button that shows more controls over the row it is in. */
function Flyout({
  label,
  icon,
  on,
  disabled,
  children,
}: {
  label: string;
  icon: Icon;
  on?: boolean;
  disabled: boolean;
  children: (close: () => void) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);

  const close = () => {
    // Keep the keyboard where it was before.
    if (box.current?.contains(document.activeElement)) button.current?.focus();
    setOpen(false);
  };

  useEffect(() => {
    if (!open) return;
    // The volume takes it itself.
    if (!box.current?.contains(document.activeElement)) {
      box.current?.querySelector<HTMLElement>("button")?.focus();
    }
    const onPress = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    // Before the panel, which Escape closes too.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      close();
    };
    window.addEventListener("pointerdown", onPress, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onPress, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  return (
    <span className="mini-flyout-anchor">
      <button
        ref={button}
        type="button"
        className={`icon-btn${on ? " repeat-on" : ""}`}
        aria-label={label}
        title={label}
        aria-haspopup="true"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => setOpen(true)}
      >
        <IconFor icon={icon} />
      </button>
      {open && (
        <div
          ref={box}
          className="mini-flyout"
          role="group"
          aria-label={label}
          onBlur={(e) => {
            // `null`: the window lost the focus, not this.
            if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) setOpen(false);
          }}
        >
          {children(close)}
        </div>
      )}
    </span>
  );
}

const IconFor = ({ icon: Glyph }: { icon: Icon }) => <Glyph size={18} aria-hidden="true" />;

const REPEAT_ORDER: RepeatMode[] = ["off", "all", "one"];

function Options({ state, onSources }: { state: PlayerState | null; onSources: () => void }) {
  const shuffle = state?.shuffle ?? false;
  const repeat = state?.repeat ?? "off";
  // What is on in there is not seen otherwise.
  const active = [shuffle && "shuffle on", repeat !== "off" && `repeat ${repeat}`].filter(Boolean);
  const next = REPEAT_ORDER[(REPEAT_ORDER.indexOf(repeat) + 1) % REPEAT_ORDER.length];
  return (
    <Flyout
      label={active.length > 0 ? `Options (${active.join(", ")})` : "Options"}
      icon={DotsThree}
      on={active.length > 0}
      disabled={!state}
    >
      {(close) => (
        <>
          <IconButton
            label="Shuffle"
            icon={Shuffle}
            on={shuffle}
            aria-pressed={shuffle}
            onClick={() => void attempt(() => playerSetShuffle(!shuffle))}
          />
          <IconButton
            label={`Repeat: ${repeat}`}
            icon={repeat === "one" ? RepeatOnce : Repeat}
            on={repeat !== "off"}
            onClick={() => void attempt(() => playerSetRepeat(next))}
          />
          <IconButton
            label="Choose what to play"
            icon={Playlist}
            onClick={() => {
              close();
              onSources();
            }}
          />
        </>
      )}
    </Flyout>
  );
}

function Volume({ state }: { state: PlayerState | null }) {
  const mute = state?.mute ?? false;
  const icon = mute ? SpeakerSlash : SpeakerHigh;
  return (
    <Flyout label={mute ? "Volume (muted)" : "Volume"} icon={icon} disabled={!state}>
      {() => (
        <>
          {/* Where the button was, so pressing it again mutes. */}
          <IconButton
            label={mute ? "Unmute" : "Mute"}
            icon={icon}
            onClick={() => void attempt(playerToggleMute)}
          />
          <VolumeSlider state={state} takeFocus />
        </>
      )}
    </Flyout>
  );
}

/** Everything in the lower row. */
export function Controls({
  state,
  panel,
  onPanel,
}: {
  state: PlayerState | null;
  panel: PanelId | null;
  onPanel: (panel: PanelId) => void;
}) {
  const playing = !!state?.current && !state.paused && !state.stopped;
  return (
    <div className="mini-controls">
      <span className="mini-side">
        <Volume state={state} />
        <Options state={state} onSources={() => onPanel("sources")} />
      </span>
      <span className="mini-transport">
        <IconButton
          label="Previous track"
          icon={SkipBack}
          disabled={!state}
          onClick={() => void attempt(playerPrev)}
        />
        <IconButton
          label={playing ? "Pause" : "Play"}
          icon={playing ? Pause : Play}
          size={20}
          className="play-main"
          disabled={!state}
          onClick={() => void attempt(playerTogglePlay)}
        />
        <IconButton
          label="Next track"
          icon={SkipForward}
          disabled={!state}
          onClick={() => void attempt(playerNext)}
        />
      </span>
      <span className="mini-side end">
        <IconButton
          label="Lyrics"
          icon={MusicNotes}
          on={panel === "lyrics"}
          aria-expanded={panel === "lyrics"}
          disabled={!state}
          onClick={() => onPanel("lyrics")}
        />
        <IconButton
          label="Queue"
          icon={ListBullets}
          on={panel === "queue"}
          aria-expanded={panel === "queue"}
          disabled={!state}
          onClick={() => onPanel("queue")}
        />
      </span>
    </div>
  );
}

/** What the window has no frame for. */
export function WindowButtons({
  shape,
  onShape,
}: {
  shape: MiniShape;
  onShape: (shape: MiniShape) => void;
}) {
  const other = shape === "compact" ? "square" : "compact";
  return (
    <div className="mini-window">
      <IconButton
        label={`Switch to ${other}`}
        icon={other === "square" ? Square : Rectangle}
        size={14}
        onClick={() => onShape(other)}
      />
      <IconButton
        label="Open Iwaks"
        icon={ArrowsOutSimple}
        size={14}
        onClick={() => void attempt(openMain)}
      />
      <IconButton
        label="Minimize"
        icon={Minus}
        size={14}
        onClick={() => void attempt(() => getCurrentWindow().minimize())}
      />
      <IconButton
        label="Close mini player"
        icon={X}
        size={14}
        onClick={() => void attempt(() => getCurrentWindow().close())}
      />
    </div>
  );
}
