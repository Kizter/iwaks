import { useState } from "react";
import { playerSeek } from "./api";
import { formatDuration } from "./format";
import type { PlayerState } from "./types";

/** Elapsed time, seek slider and length; shared by both player windows. */
export function SeekBar({
  state,
  className,
  remaining = false,
}: {
  state: PlayerState | null;
  className: string;
  /** Show the time that is left instead of the length. */
  remaining?: boolean;
}) {
  // While dragging, the thumb follows the pointer; one seek lands on release.
  const [drag, setDrag] = useState<number | null>(null);
  const duration = state?.duration ?? 0;
  const shown = drag ?? Math.min(state?.position ?? 0, duration);

  const commit = () => {
    if (drag !== null) {
      void playerSeek(drag);
      setDrag(null);
    }
  };

  return (
    <div className={className}>
      <span>{formatDuration(shown * 1000)}</span>
      <input
        type="range"
        className="seek"
        min={0}
        max={Math.max(1, Math.floor(duration))}
        step={1}
        value={shown}
        disabled={!state?.current}
        aria-label="Seek"
        aria-valuetext={`${formatDuration(shown * 1000)} of ${formatDuration(duration * 1000)}`}
        onChange={(e) => setDrag(Number(e.target.value))}
        onPointerUp={commit}
        onKeyUp={commit}
        // Commit a pending seek when focus leaves or the pointer is cancelled,
        // instead of silently discarding the dragged value.
        onBlur={commit}
        onPointerCancel={commit}
      />
      <span>
        {remaining
          ? `-${formatDuration((Math.floor(duration) - Math.floor(shown)) * 1000)}`
          : formatDuration(duration * 1000)}
      </span>
    </div>
  );
}
