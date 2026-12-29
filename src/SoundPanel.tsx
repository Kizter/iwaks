import { playerSetReplayGain, playerSetSleepTimer, playerSetSpeed } from "./api";
import { Dynamics, Tone } from "./Dynamics";
import { shapeSummary } from "./eq";
import { Equalizer } from "./Equalizer";
import { formatDuration } from "./format";
import { SoundMode } from "./SoundMode";
import type { PlayerState, ReplayGainMode } from "./types";
import { useShape } from "./useShape";

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];

const SLEEP_MINUTES = [15, 30, 60, 90];

/** What differs from plain playback, for the player bar button. */
export function soundSummary(state: PlayerState): string[] {
  const active: string[] = [];
  if (state.soundMode === "original") {
    active.push("Original");
  } else {
    if (state.speed !== 1) active.push(`${state.speed}×`);
    active.push(...shapeSummary(state.shape));
  }
  if (state.sleepRemaining !== null) active.push("sleep timer on");
  return active;
}

/** Everything that changes the sound in one place (issue #37). */
export function SoundPanel({ state }: { state: PlayerState }) {
  const { speed, sleepRemaining } = state;
  // Kept and shown, but without effect.
  const original = state.soundMode === "original";
  const { shape, change, error } = useShape(state);

  return (
    <div className="panel-body sound">
      <SoundMode state={state} />
      <fieldset className="sound-group" disabled={original}>
        <h3 id="sound-speed">Speed</h3>
        <div className="segmented" role="group" aria-labelledby="sound-speed">
          {SPEEDS.map((s) => (
            <button
              key={s}
              type="button"
              className={`segmented-btn${s === speed ? " on" : ""}`}
              aria-pressed={s === speed}
              onClick={() => void playerSetSpeed(s)}
            >
              {s}×
            </button>
          ))}
        </div>
      </fieldset>

      <section className="sound-group">
        <h3 id="sound-sleep">
          Sleep timer
          {sleepRemaining !== null && (
            <span className="sound-left">
              Stops in {formatDuration(Math.round(sleepRemaining * 1000))}
            </span>
          )}
        </h3>
        <div className="segmented" role="group" aria-labelledby="sound-sleep">
          <button
            type="button"
            className={`segmented-btn${sleepRemaining === null ? " on" : ""}`}
            aria-pressed={sleepRemaining === null}
            onClick={() => void playerSetSleepTimer(null)}
          >
            Off
          </button>
          {SLEEP_MINUTES.map((m) => (
            <button
              key={m}
              type="button"
              className="segmented-btn"
              onClick={() => void playerSetSleepTimer(m * 60)}
            >
              {m} min
            </button>
          ))}
        </div>
      </section>

      {(error || (state.shapeFailed && !original)) && (
        <p className="eq-error" role="alert">
          {error ?? "The player could not use the settings below for this song. It was paused, because it plays without them and may be louder."}
        </p>
      )}
      <Equalizer shape={shape} disabled={original} change={change} />

      <fieldset className="sound-group" disabled={original}>
        <Tone shape={shape} change={change} />
      </fieldset>

      <details className="sound-details">
        <summary>Preamp, limiter and compressor</summary>
        <fieldset className="sound-group" disabled={original}>
          <Dynamics shape={shape} headroomDb={state.headroomDb} change={change} />
        </fieldset>
      </details>

      <fieldset className="sound-group" disabled={original}>
        <label className="rg-ctl">
          <h3>ReplayGain</h3>
          <select
            value={state.replaygain}
            aria-label="ReplayGain mode"
            onChange={(e) =>
              void playerSetReplayGain(e.target.value as ReplayGainMode)
            }
          >
            <option value="off">Off</option>
            <option value="track">Track</option>
            <option value="album">Album</option>
          </select>
        </label>
      </fieldset>
    </div>
  );
}
