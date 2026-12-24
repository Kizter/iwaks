export function Switch({
  labelledBy,
  label,
  on,
  disabled = false,
  onChange,
}: {
  /** Id of the visible name; use `label` where there is none. */
  labelledBy?: string;
  label?: string;
  /** `null` until the stored value is known. */
  on: boolean | null;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on ?? false}
      aria-labelledby={labelledBy}
      aria-label={label}
      className={`switch${on ? " on" : ""}`}
      disabled={on === null || disabled}
      onClick={() => onChange(!on)}
    >
      <span className="switch-knob" aria-hidden="true" />
    </button>
  );
}
