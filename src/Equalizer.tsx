import { useBusy } from "./busy";
import { useCallback, useEffect, useState } from "react";
import { PencilSimple, Trash } from "@phosphor-icons/react";
import { getSoundPresets, importEqPreset, setSoundPresets } from "./api";
import { Dialog } from "./Dialog";
import {
  applyPreset,
  BANDS,
  builtinFor,
  BUILTIN_PRESETS,
  COUNTS,
  curveOf,
  dbLabel,
  filterText,
  freeName,
  hzLabel,
  importedKey,
  isPreset,
  presetFrom,
  withBands,
} from "./eq";
import { extensionError, friendlyError } from "./format";
import { Slider } from "./Slider";
import type { Shape, SoundPreset } from "./types";

type Change = (edit: (shape: Shape) => Shape) => void;

/** More bands than this do not fit in the panel. */
const MOST_IN_PANEL = 10;

/** Presets, bands, and presets from a file. */
export function Equalizer({
  shape,
  disabled,
  change,
}: {
  shape: Shape;
  disabled: boolean;
  change: Change;
}) {
  // Null until they were read. Saving replaces the whole list, so before that
  // it would erase what is stored.
  const [stored, setStored] = useState<SoundPreset[] | null>(null);
  const mine = stored ?? [];
  const [error, setError] = useState<string | null>(null);
  const [writing, setWriting] = useState(false);
  const [naming, setNaming] = useState<"save" | "rename" | null>(null);
  useBusy(naming !== null);
  const [name, setName] = useState("");
  const [wide, setWide] = useState(false);

  const builtin = BUILTIN_PRESETS.find((p) => isPreset(shape, builtinFor(p, shape.bands)));
  const custom = builtin ? undefined : mine.find((p) => isPreset(shape, p));
  const chosen = builtin ? `builtin:${builtin.name}` : custom ? `custom:${custom.name}` : "";
  const fits = shape.bands <= MOST_IN_PANEL;

  const load = useCallback(async () => {
    setError(null);
    try {
      setStored(await getSoundPresets());
    } catch (e) {
      setError(`Couldn't read your saved presets - ${friendlyError(e)}`);
    }
  }, []);
  useEffect(() => void load(), [load]);

  /** Whether it worked; the list only changes once it is stored. */
  const write = async (next: SoundPreset[]) => {
    setError(null);
    setWriting(true);
    try {
      await setSoundPresets(next);
      setStored(next);
      return true;
    } catch (e) {
      setError(`Couldn't save your presets - ${friendlyError(e)}`);
      return false;
    } finally {
      setWriting(false);
    }
  };

  const pick = (value: string) => {
    const at = value.indexOf(":");
    const [list, wanted] = [value.slice(0, at), value.slice(at + 1)];
    if (list === "custom") {
      const preset = mine.find((p) => p.name === wanted);
      if (preset) change((s) => applyPreset(s, preset));
    } else {
      const preset = BUILTIN_PRESETS.find((p) => p.name === wanted);
      if (preset) change((s) => applyPreset(s, builtinFor(preset, s.bands)));
    }
  };

  const submitName = async (e: React.FormEvent) => {
    e.preventDefault();
    const wanted = name.trim();
    if (!wanted || stored === null || writing) return;
    const other = mine.find((p) => p.name.toLowerCase() === wanted.toLowerCase());
    let next: SoundPreset[];
    if (naming === "rename") {
      if (!custom) return setNaming(null);
      if (other && other !== custom) return setError(`You already have a preset called “${other.name}”.`);
      next = mine.map((p) => (p === custom ? { ...p, name: wanted } : p));
    } else {
      const preset = presetFrom(shape, wanted);
      next = other ? mine.map((p) => (p === other ? preset : p)) : [...mine, preset];
    }
    if (await write(next)) setNaming(null);
  };

  const importFile = async () => {
    setError(null);
    try {
      const imported = await importEqPreset();
      if (!imported) return;
      // The same file again is the same preset.
      const known = mine.find((p) => "imported" in p && importedKey(p.imported) === importedKey(imported));
      const free = freeName(imported.name, mine);
      const preset = known ?? { name: free, imported: { ...imported, name: free } };
      change((s) => applyPreset(s, preset));
      if (!known) await write([...mine, preset]);
    } catch (e) {
      setError(`Couldn't import this preset. ${extensionError(e)}`);
    }
  };

  const ask = (what: "save" | "rename") => {
    setError(null);
    setName(custom?.name ?? "");
    setNaming(what);
  };

  const setBand = (i: number, gain: number) =>
    change((s) => ({
      ...s,
      gains: { ...s.gains, [s.bands]: curveOf(s).map((g, at) => (at === i ? gain : g)) },
    }));

  const bands = (
    <div className={`eq-bands${fits ? "" : " eq-bands-wide"}`}>
      {curveOf(shape).map((gain, i) => {
        const label = hzLabel(BANDS[shape.bands][i]);
        return (
          <div key={label} className="eq-band">
            <span className="eq-val">{dbLabel(gain)}</span>
            <Slider
              vertical
              label={`EQ ${label} Hz`}
              value={gain}
              text={`${dbLabel(gain)} dB`}
              onChange={(v) => setBand(i, v)}
            />
            <span className="eq-freq">{label}</span>
          </div>
        );
      })}
    </div>
  );

  return (
    <>
      <fieldset className="sound-group" disabled={disabled}>
        <div className="eq-head">
          <h3>Equalizer</h3>
          <button
            type="button"
            className="eq-reset"
            aria-label="Reset equalizer"
            onClick={() => change((s) => applyPreset(s, builtinFor(BUILTIN_PRESETS[0], s.bands)))}
          >
            Reset
          </button>
        </div>
        <label className="eq-preset">
          <span>Preset</span>
          <select value={chosen} aria-label="Equalizer preset" onChange={(e) => pick(e.target.value)}>
            <option value="" disabled={chosen !== ""}>
              Custom
            </option>
            <optgroup label="Presets">
              {BUILTIN_PRESETS.map((p) => (
                <option key={p.name} value={`builtin:${p.name}`}>
                  {p.name}
                </option>
              ))}
            </optgroup>
            {mine.length > 0 && (
              <optgroup label="My presets">
                {mine.map((p) => (
                  <option key={p.name} value={`custom:${p.name}`}>
                    {p.name}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
        </label>
        {naming ? (
          <form className="eq-save" onSubmit={(e) => void submitName(e)}>
            <input
              autoFocus
              className="eq-save-input"
              value={name}
              placeholder="Preset name…"
              aria-label="Preset name"
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setNaming(null);
              }}
            />
            <button type="submit" className="eq-save-btn" disabled={!name.trim() || writing}>
              {naming === "save" ? "Save" : "Rename"}
            </button>
            <button type="button" className="eq-save-btn" onClick={() => setNaming(null)}>
              Cancel
            </button>
          </form>
        ) : (
          <div className="eq-save-row">
            <button
              type="button"
              className="eq-save-btn"
              disabled={stored === null}
              onClick={() => ask("save")}
            >
              Save as…
            </button>
            <button
              type="button"
              className="eq-save-btn"
              disabled={stored === null || writing}
              title="Equalizer APO or AutoEq file with parametric filters"
              onClick={() => void importFile()}
            >
              Import…
            </button>
            {custom && (
              <>
                <button
                  type="button"
                  className="eq-icon-btn"
                  disabled={writing}
                  onClick={() => ask("rename")}
                  aria-label={`Rename preset ${custom.name}`}
                  title="Rename preset"
                >
                  <PencilSimple size={14} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="eq-icon-btn eq-delete"
                  disabled={writing}
                  onClick={() => void write(mine.filter((p) => p !== custom))}
                  aria-label={`Delete preset ${custom.name}`}
                  title="Delete preset"
                >
                  <Trash size={14} aria-hidden="true" />
                </button>
              </>
            )}
          </div>
        )}
        {error && (
          <p className="eq-error" role="alert">
            {error}
            {stored === null && (
              <button type="button" className="eq-save-btn" onClick={() => void load()}>
                Try again
              </button>
            )}
          </p>
        )}
        {shape.imported ? (
          <div className="eq-imported">
            <p>
              <strong>{custom?.name ?? shape.imported.name}</strong>
              <br />
              Preamp {dbLabel(shape.imported.preamp)} dB, {shape.imported.filters.length}{" "}
              {shape.imported.filters.length === 1 ? "filter" : "filters"}
            </p>
            <ul tabIndex={0} aria-label="Filters of this preset">
              {shape.imported.filters.map((f, i) => (
                <li key={i}>{filterText(f)}</li>
              ))}
            </ul>
            <button
              type="button"
              className="eq-save-btn"
              onClick={() => change((s) => ({ ...s, imported: null }))}
            >
              Back to bands
            </button>
          </div>
        ) : (
          <>
            <div className="segmented" role="group" aria-label="Number of bands">
              {COUNTS.map((count) => (
                <button
                  key={count}
                  type="button"
                  className={`segmented-btn${count === shape.bands ? " on" : ""}`}
                  aria-pressed={count === shape.bands}
                  onClick={() => {
                    if (count !== shape.bands) change((s) => withBands(s, count));
                    setWide(count > MOST_IN_PANEL);
                  }}
                >
                  {count} bands
                </button>
              ))}
            </div>
            {fits ? (
              bands
            ) : (
              <button type="button" className="eq-save-btn eq-open" onClick={() => setWide(true)}>
                Adjust {shape.bands} bands…
              </button>
            )}
          </>
        )}
      </fieldset>
      {wide && !fits && !disabled && !shape.imported && (
        <Dialog
          title={`Equalizer, ${shape.bands} bands`}
          className="dialog-wide"
          closedby="any"
          onClose={() => setWide(false)}
        >
          {bands}
          <div className="dialog-actions">
            <button type="button" className="btn-primary" onClick={() => setWide(false)}>
              Done
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}
