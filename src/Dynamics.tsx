import { dbLabel } from "./eq";
import { SliderRow } from "./Slider";
import { Switch } from "./Switch";
import type { Compressor, Shape } from "./types";

type Change = (edit: (shape: Shape) => Shape) => void;

const sideText = (balance: number) => {
  const percent = Math.round(Math.abs(balance) * 100);
  return percent === 0 ? "Center" : `${percent}% ${balance < 0 ? "left" : "right"}`;
};

/** Bass, treble and balance. */
export function Tone({ shape, change }: { shape: Shape; change: Change }) {
  return (
    <>
      <div className="eq-head">
        <h3>Tone and balance</h3>
        <button
          type="button"
          className="eq-reset"
          aria-label="Reset tone and balance"
          onClick={() => change((s) => ({ ...s, bass: 0, treble: 0, balance: 0 }))}
        >
          Reset
        </button>
      </div>
      <SliderRow
        name="Bass"
        label="Bass"
        value={shape.bass}
        text={`${dbLabel(shape.bass)} dB`}
        onChange={(bass) => change((s) => ({ ...s, bass }))}
      />
      <SliderRow
        name="Treble"
        label="Treble"
        value={shape.treble}
        text={`${dbLabel(shape.treble)} dB`}
        onChange={(treble) => change((s) => ({ ...s, treble }))}
      />
      <SliderRow
        name="Balance"
        label="Balance"
        min={-1}
        max={1}
        step={0.05}
        value={shape.balance}
        text={sideText(shape.balance)}
        onChange={(balance) => change((s) => ({ ...s, balance }))}
      />
    </>
  );
}

const COMPRESSOR: {
  key: Exclude<keyof Compressor, "on">;
  name: string;
  min: number;
  max: number;
  step: number;
  reset: number;
  text: (v: number) => string;
}[] = [
  { key: "threshold", name: "Threshold", min: -60, max: 0, step: 1, reset: -18, text: (v) => `${v} dB` },
  { key: "ratio", name: "Ratio", min: 1, max: 20, step: 0.5, reset: 3, text: (v) => `${v}:1` },
  { key: "attack", name: "Attack", min: 1, max: 200, step: 1, reset: 20, text: (v) => `${v} ms` },
  { key: "release", name: "Release", min: 20, max: 2000, step: 10, reset: 250, text: (v) => `${v} ms` },
];

/** Preamp, headroom, limiter and compressor: what most people never need. */
export function Dynamics({
  shape,
  headroomDb,
  change,
}: {
  shape: Shape;
  headroomDb: number;
  change: Change;
}) {
  const taken = Math.round(headroomDb * 10) / 10;
  const { compressor } = shape;
  return (
    <div className="sound-more">
      <SliderRow
        name="Preamp"
        label="EQ preamp"
        value={shape.preamp}
        text={`${dbLabel(shape.preamp)} dB`}
        onChange={(preamp) => change((s) => ({ ...s, preamp }))}
      />
      <div className="sound-switch">
        <div>
          <h3 id="sound-headroom">Automatic headroom</h3>
          <p className="set-note">
            {!shape.headroom
              ? "Off. Boosts can distort loud songs."
              : taken > 0
                ? `Lowers this song by ${taken} dB to make room for your boosts. Turning it off makes it ${taken} dB louder.`
                : "Lowers the sound when you boost something. Nothing to lower now."}
          </p>
        </div>
        <Switch
          labelledBy="sound-headroom"
          on={shape.headroom}
          onChange={(headroom) => change((s) => ({ ...s, headroom }))}
        />
      </div>
      <div className="sound-switch">
        <div>
          <h3 id="sound-limiter">Limiter</h3>
          <p className="set-note">Catches peaks before they distort. Quiet parts stay as they are.</p>
        </div>
        <Switch
          labelledBy="sound-limiter"
          on={shape.limiter}
          onChange={(limiter) => change((s) => ({ ...s, limiter }))}
        />
      </div>
      <div className="sound-switch">
        <div>
          <h3 id="sound-compressor">Compressor</h3>
          <p className="set-note">Makes loud parts quieter, for listening at night or in noise.</p>
        </div>
        <Switch
          labelledBy="sound-compressor"
          on={compressor.on}
          onChange={(on) => change((s) => ({ ...s, compressor: { ...s.compressor, on } }))}
        />
      </div>
      {compressor.on &&
        COMPRESSOR.map(({ key, name, text, ...range }) => (
          <SliderRow
            key={key}
            name={name}
            label={`Compressor ${name.toLowerCase()}`}
            {...range}
            value={compressor[key]}
            text={text(compressor[key])}
            onChange={(v) => change((s) => ({ ...s, compressor: { ...s.compressor, [key]: v } }))}
          />
        ))}
    </div>
  );
}
