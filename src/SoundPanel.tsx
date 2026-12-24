import { useEffect, useState } from "react";
import { Trash } from "@phosphor-icons/react";
import {
  getEqPresets,
  playerSetEq,
  playerSetReplayGain,
  playerSetSleepTimer,
  playerSetSpeed,
  setEqPresets,
} from "./api";
import { BUILTIN_PRESETS, EQ_LABELS, EQ_ZERO, matchPreset } from "./eq";
import { formatDuration } from "./format";
import type { EqPreset, PlayerState, ReplayGainMode } from "./types";

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];

const SLEEP_MINUTES = [15, 30, 60, 90];

/** Compact dB label: "0", "-3.5", "+6". */
function fmtDb(v: number): string {
  const s = Math.round(v * 10) / 10;
  return `${s > 0 ? "+" : ""}${s}`;
}

/** What differs from plain playback, for the player bar button. */
export function soundSummary(state: PlayerState): string[] {
  const active: string[] = [];
  if (state.speed !== 1) active.push(`${state.speed}×`);
  if (state.eqPreamp !== 0 || state.eq.some((g) => g !== 0)) active.push("equalizer on");
  if (state.sleepRemaining !== null) active.push("sleep timer on");
  return active;
}

/** Speed, sleep timer, equalizer and ReplayGain in one place (issue #37). */
export function SoundPanel({ state }: { state: PlayerState }) {
  const { speed, sleepRemaining, eqPreamp, eq: eqGains } = state;
  const [eqDraft, setEqDraft] = useState<{ preamp: number; gains: number[] } | null>(null);
  const [customPresets, setCustomPresets] = useState<EqPreset[]>([]);
  const [saveOpen, setSaveOpen] = useState(false);
  const [saveName, setSaveName] = useState("");
  const shownPreamp = eqDraft ? eqDraft.preamp : eqPreamp;
  const shownGain = (i: number) => (eqDraft ? eqDraft.gains[i] : eqGains[i]);

  // The dropdown highlights the preset whose curve matches the live one.
  const activePreset = matchPreset(eqPreamp, eqGains, [...BUILTIN_PRESETS, ...customPresets]);
  const presetsMatch = (p: EqPreset) => p.name === activePreset?.name;
  const activeCustom = activePreset && customPresets.some(presetsMatch) ? activePreset.name : null;
  const presetValue = activePreset
    ? `${customPresets.some(presetsMatch) ? "custom" : "builtin"}:${activePreset.name}`
    : "";

  // Load the user's saved EQ presets once; failures just leave the menu with
  // the built-in templates (the dropdown degrades gracefully offline).
  useEffect(() => {
    let alive = true;
    getEqPresets()
      .then((presets) => {
        if (alive) setCustomPresets(presets);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  // ---- EQ draft: sliders edit locally, one commit on release ----
  const eqBase = () => (eqDraft ?? { preamp: eqPreamp, gains: [...eqGains] });

  const setEqBand = (i: number, v: number) => {
    const base = eqBase();
    const gains = [...base.gains];
    gains[i] = v;
    setEqDraft({ preamp: base.preamp, gains });
  };

  const setEqPreamp = (v: number) => {
    const base = eqBase();
    setEqDraft({ preamp: v, gains: base.gains });
  };

  const commitEq = () => {
    if (eqDraft) {
      void playerSetEq(eqDraft.preamp, eqDraft.gains);
      setEqDraft(null);
    }
  };

  const resetEq = () => {
    setEqDraft(null);
    void playerSetEq(0, [...EQ_ZERO]);
  };

  /** Apply a preset from the dropdown (built-in or saved custom one). */
  const onPickPreset = (value: string) => {
    if (!value) return;
    const preset = value.startsWith("custom:")
      ? customPresets.find((p) => p.name === value.slice("custom:".length))
      : BUILTIN_PRESETS.find((p) => p.name === value.slice("builtin:".length));
    if (!preset) return;
    setEqDraft(null);
    void playerSetEq(preset.preamp, [...preset.gains]);
  };

  /** Persist the current curve (draft included) under a new or reused name. */
  const savePreset = (e: React.FormEvent) => {
    e.preventDefault();
    const name = saveName.trim();
    if (!name) return;
    const base = eqBase();
    const preset: EqPreset = { name, preamp: base.preamp, gains: [...base.gains] };
    const i = customPresets.findIndex((p) => p.name.toLowerCase() === name.toLowerCase());
    const next =
      i >= 0
        ? customPresets.map((p, idx) => (idx === i ? preset : p))
        : [...customPresets, preset];
    setCustomPresets(next);
    setSaveOpen(false);
    setSaveName("");
    void setEqPresets(next);
  };

  /** Remove one saved preset and persist the remaining list. */
  const deleteCustomPreset = (name: string) => {
    const next = customPresets.filter((p) => p.name !== name);
    setCustomPresets(next);
    void setEqPresets(next);
  };

  return (
    <div className="panel-body sound">
      <section className="sound-group">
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
      </section>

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

      <section className="sound-group">
        <div className="eq-head">
          <h3>Equalizer</h3>
          <button className="eq-reset" onClick={resetEq}>
            Reset
          </button>
        </div>
        <div className="eq-presets">
          <label className="eq-preset">
            <span>Preset</span>
            <select
              value={presetValue}
              aria-label="Equalizer preset"
              onChange={(e) => onPickPreset(e.target.value)}
            >
              <option value="">Custom</option>
              <optgroup label="Presets">
                {BUILTIN_PRESETS.map((p) => (
                  <option key={p.name} value={`builtin:${p.name}`}>
                    {p.name}
                  </option>
                ))}
              </optgroup>
              {customPresets.length > 0 && (
                <optgroup label="My presets">
                  {customPresets.map((p) => (
                    <option key={p.name} value={`custom:${p.name}`}>
                      {p.name}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          </label>
          {saveOpen ? (
            <form className="eq-save" onSubmit={savePreset}>
              <input
                autoFocus
                className="eq-save-input"
                value={saveName}
                placeholder="Preset name…"
                aria-label="Preset name"
                onChange={(e) => setSaveName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setSaveOpen(false);
                    setSaveName("");
                  }
                }}
              />
              <button type="submit" className="eq-save-btn" disabled={!saveName.trim()}>
                Save
              </button>
              <button
                type="button"
                className="eq-save-btn"
                onClick={() => {
                  setSaveOpen(false);
                  setSaveName("");
                }}
              >
                Cancel
              </button>
            </form>
          ) : (
            <div className="eq-save-row">
              <button
                type="button"
                className="eq-save-btn"
                onClick={() => {
                  setSaveName(activeCustom ?? "");
                  setSaveOpen(true);
                }}
              >
                Save as…
              </button>
              {activeCustom && (
                <button
                  type="button"
                  className="eq-delete"
                  onClick={() => deleteCustomPreset(activeCustom)}
                  aria-label={`Delete preset ${activeCustom}`}
                  title="Delete preset"
                >
                  <Trash size={14} aria-hidden="true" />
                </button>
              )}
            </div>
          )}
        </div>
        <div className="eq-bands">
          {EQ_LABELS.map((label, i) => (
            <label key={label} className="eq-band">
              <span className="eq-val">{fmtDb(shownGain(i))}</span>
              <input
                type="range"
                className="eq-slider"
                min={-12}
                max={12}
                step={0.5}
                value={shownGain(i)}
                aria-label={`EQ ${label} Hz`}
                onChange={(e) => setEqBand(i, Number(e.target.value))}
                onPointerUp={commitEq}
                onKeyUp={commitEq}
                onBlur={commitEq}
              />
              <span className="eq-freq">{label}</span>
            </label>
          ))}
        </div>
        <label className="eq-preamp">
          <span className="eq-val">{fmtDb(shownPreamp)}</span>
          <input
            type="range"
            className="eq-slider eq-preamp-slider"
            min={-12}
            max={12}
            step={0.5}
            value={shownPreamp}
            aria-label="EQ preamp"
            onChange={(e) => setEqPreamp(Number(e.target.value))}
            onPointerUp={commitEq}
            onKeyUp={commitEq}
            onBlur={commitEq}
          />
          <span>Preamp</span>
        </label>
      </section>

      <section className="sound-group">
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
      </section>
    </div>
  );
}
