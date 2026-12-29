import type { EqFilter, ImportedPreset, Shape, SoundPreset } from "./types";

/** Band frequencies in Hz by number of bands. Matches shape.rs. */
export const BANDS: Record<number, number[]> = {
  5: [60, 230, 910, 3600, 14000],
  10: [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000],
  15: [25, 40, 63, 100, 160, 250, 400, 630, 1000, 1600, 2500, 4000, 6300, 10000, 16000],
  31: [
    20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250,
    1600, 2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000,
  ],
};
export const COUNTS = [5, 10, 15, 31];

/** "250", "1k", "12.5k" */
export const hzLabel = (hz: number) => (hz < 1000 ? String(hz) : `${hz / 1000}k`);

/** Compact dB label: "0", "-3.5", "+6". */
export function dbLabel(v: number): string {
  const s = Math.round(v * 10) / 10;
  return `${s > 0 ? "+" : ""}${s}`;
}

/** The gains in use for this many bands. */
export const curveOf = (shape: Shape, count = shape.bands): number[] =>
  shape.gains[count] ?? BANDS[count].map(() => 0);

/** The same curve for another number of bands, in steps of 0.5 dB. */
export function resample(gains: number[], count: number): number[] {
  const from = BANDS[gains.length];
  if (!from || gains.length === count) return [...gains];
  return BANDS[count].map((hz) => {
    const above = from.findIndex((f) => f >= hz);
    if (above === 0) return gains[0];
    if (above < 0) return gains[gains.length - 1];
    const [low, high] = [from[above - 1], from[above]];
    // Halfway between two frequencies is halfway on the ear's scale.
    const part = Math.log(hz / low) / Math.log(high / low);
    const gain = gains[above - 1] + (gains[above] - gains[above - 1]) * part;
    return Math.round(gain * 2) / 2 || 0;
  });
}

/** Another number of bands. One never used before starts with the curve in use. */
export function withBands(shape: Shape, count: number): Shape {
  const gains = shape.gains[count] ?? resample(curveOf(shape), count);
  return { ...shape, bands: count, gains: { ...shape.gains, [count]: gains } };
}

/**
 * Built-in template curves (dB per band, 31 Hz → 16 kHz). Other numbers of
 * bands read them along the frequencies.
 */
export const BUILTIN_PRESETS: { name: string; preamp: number; gains: number[] }[] = [
  { name: "Flat", preamp: 0, gains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  { name: "Acoustic", preamp: 0, gains: [3, 3, 2, 1, 1, 1, 2, 2, 3, 3] },
  { name: "Bass Boost", preamp: -2, gains: [7, 6, 5, 3, 1, 0, 0, 0, 0, 0] },
  { name: "Classical", preamp: 0, gains: [4, 3, 2, 1, -1, -1, 0, 2, 3, 4] },
  { name: "Electronic", preamp: -1, gains: [4, 3, 1, 0, -2, -1, 0, 1, 4, 5] },
  { name: "Jazz", preamp: 0, gains: [3, 2, 1, 2, -1, -1, 0, 1, 2, 3] },
  { name: "Pop", preamp: -1, gains: [-1, 0, 1, 3, 3, 1, 0, -1, -1, -1] },
  { name: "Rock", preamp: -1, gains: [4, 3, 1, -1, -2, -1, 1, 3, 4, 4] },
  { name: "Treble Boost", preamp: -2, gains: [0, 0, 0, 0, 0, 0, 3, 5, 6, 7] },
  { name: "Vocal", preamp: -1, gains: [-3, -2, -1, 1, 3, 4, 3, 1, 0, -1] },
];

/** A built-in preset for the number of bands in use. */
export const builtinFor = (preset: (typeof BUILTIN_PRESETS)[number], count: number): SoundPreset => ({
  ...preset,
  gains: resample(preset.gains, count),
});

/** The equalizer of a preset. Bass, treble and the rest stay as they are. */
export function applyPreset(shape: Shape, preset: SoundPreset): Shape {
  if ("imported" in preset) {
    // Its own preamp is in the preset; the one on top starts at 0. Headroom
    // takes nothing from one that leaves room, and a file without a preamp
    // could be very loud.
    return { ...shape, preamp: 0, headroom: true, imported: preset.imported };
  }
  const count = preset.gains.length;
  return {
    ...shape,
    imported: null,
    preamp: preset.preamp,
    bands: count,
    gains: { ...shape.gains, [count]: [...preset.gains] },
  };
}

export function presetFrom(shape: Shape, name: string): SoundPreset {
  return shape.imported
    ? { name, imported: { ...shape.imported, name } }
    : { name, preamp: shape.preamp, gains: [...curveOf(shape)] };
}

const filterKey = (f: EqFilter) => [f.kind, f.freq, f.gain, f.width.q ?? null, f.width.octaves ?? null];
/** The same for two imported presets that sound the same. */
export const importedKey = (p: ImportedPreset) => JSON.stringify([p.preamp, p.filters.map(filterKey)]);

/** Whether the equalizer is this preset: sliders are compared to 0.1 dB. */
export function isPreset(shape: Shape, preset: SoundPreset): boolean {
  if ("imported" in preset) {
    return (
      shape.imported !== null &&
      shape.preamp === 0 &&
      importedKey(shape.imported) === importedKey(preset.imported)
    );
  }
  const same = (a: number, b: number) => Math.round(a * 10) === Math.round(b * 10);
  const gains = curveOf(shape);
  return (
    shape.imported === null &&
    same(shape.preamp, preset.preamp) &&
    gains.length === preset.gains.length &&
    gains.every((g, i) => same(g, preset.gains[i]))
  );
}

/** A name no other preset has. */
export function freeName(name: string, taken: SoundPreset[]): string {
  const used = new Set(taken.map((p) => p.name.toLowerCase()));
  let free = name;
  for (let n = 2; used.has(free.toLowerCase()); n++) free = `${name} (${n})`;
  return free;
}

const KINDS = { peak: "Peak", lowShelf: "Low shelf", highShelf: "High shelf" };

/** "Low shelf · 105 Hz · +6.4 dB · Q 0.7" */
export function filterText({ kind, freq, gain, width }: EqFilter): string {
  const wide = width.q !== undefined ? `Q ${width.q}` : `${width.octaves} oct`;
  return [KINDS[kind], `${freq} Hz`, `${dbLabel(gain)} dB`, wide].join(" · ");
}

/** What of the shape is in use, for the player bar button. */
export function shapeSummary(shape: Shape): string[] {
  const used: string[] = [];
  if (shape.imported || shape.preamp !== 0 || curveOf(shape).some((g) => g !== 0)) {
    used.push("equalizer on");
  }
  if (shape.bass !== 0 || shape.treble !== 0) used.push("tone changed");
  if (shape.balance !== 0) used.push("balance changed");
  if (shape.compressor.on) used.push("compressor on");
  if (shape.limiter) used.push("limiter on");
  return used;
}
