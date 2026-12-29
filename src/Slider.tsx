/**
 * A slider of the sound panel. Double-click or Delete puts it back to `reset`.
 */
export function Slider({
  label,
  value,
  text,
  min = -12,
  max = 12,
  step = 0.5,
  reset = 0,
  vertical = false,
  onChange,
}: {
  label: string;
  value: number;
  /** The value with its unit, for screen readers and beside the slider. */
  text: string;
  min?: number;
  max?: number;
  step?: number;
  reset?: number;
  vertical?: boolean;
  onChange: (value: number) => void;
}) {
  const back = () => value !== reset && onChange(reset);
  return (
    <input
      type="range"
      className={`eq-slider${vertical ? "" : " eq-flat-slider"}`}
      min={min}
      max={max}
      step={step}
      value={value}
      aria-label={label}
      aria-valuetext={text}
      title="Double-click or press Delete to reset"
      onChange={(e) => onChange(Number(e.target.value))}
      onDoubleClick={back}
      onKeyDown={(e) => {
        if (e.key === "Delete") back();
      }}
    />
  );
}

/** A horizontal one with its name and value. */
export function SliderRow(props: Omit<Parameters<typeof Slider>[0], "vertical"> & { name: string }) {
  const { name, ...slider } = props;
  return (
    <div className="eq-row">
      <span>{name}</span>
      <Slider {...slider} />
      <span className="eq-val">{props.text}</span>
    </div>
  );
}
