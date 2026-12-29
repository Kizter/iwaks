import { useEffect, useRef, useState } from "react";
import { getDeviceVolume, playerSetVolume, setDeviceVolume } from "./api";
import type { PlayerState } from "./types";

/** How often the device is asked: its volume also changes outside Iwaks. */
const REFRESH_MS = 1000;

/**
 * The volume of Iwaks, or in Original the volume of the device itself, which
 * leaves the file untouched.
 */
export function VolumeSlider({
  state,
  takeFocus = false,
}: {
  state: PlayerState | null;
  /** Focus it as soon as it can be used; the device answers a moment later. */
  takeFocus?: boolean;
}) {
  const slider = useRef<HTMLInputElement>(null);
  const original = state?.soundMode === "original";
  const device = state?.audioDevice ?? "";
  const [draft, setDraft] = useState<number | null>(null);
  // `null`: the device has no volume of its own, or is not known yet.
  const [level, setLevel] = useState<number | null>(null);
  const writes = useRef(0);

  useEffect(() => {
    setDraft(null);
    setLevel(null);
    if (!original) return;
    let alive = true;
    const read = () => {
      const before = writes.current;
      getDeviceVolume()
        .catch(() => null)
        // An answer from before the user moved the slider is out of date.
        .then((now) => alive && before === writes.current && setLevel(now));
    };
    read();
    const timer = setInterval(read, REFRESH_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [original, device]);

  /** Fire the pending change once, on release (pointer/key) or blur. */
  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    if (!original) return void playerSetVolume(draft);
    writes.current++;
    setLevel(draft);
    void setDeviceVolume(draft, device).catch(() => setLevel(null));
  };

  const locked = original && level === null;
  const usable = !!state && !locked;
  useEffect(() => {
    if (takeFocus && usable) slider.current?.focus();
  }, [takeFocus, usable]);

  const title = locked
    ? "Set the volume on your DAC or amplifier"
    : original
      ? "Volume of your device"
      : undefined;
  return (
    <input
      ref={slider}
      type="range"
      className="vol"
      min={0}
      max={100}
      step={1}
      value={draft ?? (original ? (level ?? 100) : (state?.volume ?? 0))}
      disabled={!usable}
      title={title}
      aria-label={title ?? "Volume"}
      // The thumb follows the local value during a drag; one call on release.
      onChange={(e) => setDraft(Number(e.target.value))}
      onPointerUp={commit}
      onKeyUp={commit}
      onBlur={commit}
    />
  );
}
