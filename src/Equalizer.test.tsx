import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as realApi from "./api";
import { applyPreset, BANDS, builtinFor, BUILTIN_PRESETS, isPreset, resample, withBands } from "./eq";
import { SoundPanel, soundSummary } from "./SoundPanel";
import type { ImportedPreset, PlayerState, Shape, SoundPreset } from "./types";

vi.mock("./api");
const api = vi.mocked(realApi);

const flat: Shape = {
  bands: 10,
  gains: {},
  imported: null,
  preamp: 0,
  bass: 0,
  treble: 0,
  balance: 0,
  headroom: true,
  limiter: false,
  compressor: { on: false, threshold: -18, ratio: 3, attack: 20, release: 250 },
};
const base = {
  current: null,
  volume: 40,
  speed: 1,
  sleepRemaining: null,
  shape: flat,
  headroomDb: 0,
  shapeFailed: false,
  replaygain: "off",
  audioDevice: "",
  soundMode: "adjusted",
  signal: null,
} as unknown as PlayerState;
const hd650: ImportedPreset = {
  name: "HD 650",
  preamp: -6.1,
  filters: [
    { kind: "lowShelf", freq: 105, gain: 6.4, width: { q: 0.7 } },
    { kind: "peak", freq: 8800, gain: -5, width: { octaves: 0.5 } },
  ],
};

let report: (state: Partial<PlayerState>) => void;
/** Takes over what the page sends, like the player. */
function Player({ start }: { start: Partial<PlayerState> }) {
  const [state, setState] = useState({ ...base, ...start });
  report = (next) => setState((s) => ({ ...s, ...next }));
  return <SoundPanel state={state} />;
}
const open = async (start: Partial<PlayerState> = {}) => {
  render(<Player start={start} />);
  await waitFor(() => expect(button("Save as…")).toBeEnabled());
};
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const slider = (name: string) => screen.getByLabelText<HTMLInputElement>(name);
const move = (name: string, to: number) =>
  fireEvent.change(slider(name), { target: { value: String(to) } });
const sent = () => api.playerSetShape.mock.lastCall![0];
const soon = (check: () => void) => waitFor(check);
const preset = () => screen.getByLabelText<HTMLSelectElement>("Equalizer preset");

beforeEach(() => {
  vi.resetAllMocks();
  api.getSoundPresets.mockResolvedValue([]);
  api.setSoundPresets.mockResolvedValue();
  api.playerSetShape.mockImplementation(async (shape) => report({ shape }));
});
afterEach(() => vi.useRealTimers());

describe("curves", () => {
  it("reads a curve along the frequencies for another number of bands", () => {
    const rising = BANDS[10].map((_, i) => i);
    expect(resample(rising, 10)).toEqual(rising);
    const fine = resample(rising, 31);
    expect(fine).toHaveLength(31);
    expect([fine[0], fine[17], fine[30]]).toEqual([0, 5, 9]);
    expect(fine.every((g, i) => i === 0 || g >= fine[i - 1])).toBe(true);
  });

  it("starts a new number of bands with the curve in use, and keeps each one", () => {
    const boosted: Shape = { ...flat, gains: { 10: Array(10).fill(-6) } };
    const wide = withBands(boosted, 31);
    expect(wide.gains[31]).toEqual(Array(31).fill(-6));
    wide.gains[31][0] = 3;
    expect(withBands(withBands(wide, 10), 31).gains[31][0]).toBe(3);
  });

  it("recognises every built-in preset with every number of bands", () => {
    for (const count of [5, 10, 15, 31]) {
      for (const p of BUILTIN_PRESETS) {
        const shape = applyPreset({ ...flat, bands: count }, builtinFor(p, count));
        const found = BUILTIN_PRESETS.find((other) => isPreset(shape, builtinFor(other, count)));
        expect(found?.name).toBe(p.name);
      }
    }
  });
});

describe("Sliders", () => {
  it("are heard while they move, but not with every pixel", async () => {
    await open();
    for (let v = 1; v <= 8; v++) move("Bass", v);
    expect(api.playerSetShape).toHaveBeenCalledTimes(1);
    expect(slider("Bass")).toHaveValue("8");
    await soon(() => expect(sent().bass).toBe(8));
    expect(api.playerSetShape).toHaveBeenCalledTimes(2);
  });

  it("go back with a double-click or Delete", async () => {
    await open({ shape: { ...flat, treble: 4, balance: -0.5 } });
    expect(slider("Balance")).toHaveAttribute("aria-valuetext", "50% left");
    fireEvent.doubleClick(slider("Treble"));
    fireEvent.keyDown(slider("Balance"), { key: "Delete" });
    await soon(() => expect([sent().treble, sent().balance]).toEqual([0, 0]));
  });

  it("follow the player when it did not take a change", async () => {
    vi.useFakeTimers();
    api.playerSetShape.mockResolvedValue();
    render(<Player start={{}} />);
    await act(async () => {});
    move("Bass", 5);
    await act(async () => void vi.advanceTimersByTime(1100));
    expect(slider("Bass")).toHaveValue("0");
  });

  it("say so when a change failed", async () => {
    api.playerSetShape.mockRejectedValue("The player is not available");
    await open();
    move("Bass", 5);
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't change the sound");
    expect(slider("Bass")).toHaveValue("0");
  });

  it("do not carry a change over to another device", async () => {
    await open();
    move("Bass", 5);
    move("Bass", 6);
    act(() => report({ audioDevice: "wasapi/{dac}", shape: { ...flat, bass: -3 } }));
    expect(slider("Bass")).toHaveValue("-3");
    await new Promise((r) => setTimeout(r, 200));
    expect(api.playerSetShape).toHaveBeenCalledTimes(1);
  });
});

describe("Bands", () => {
  it("opens 31 bands in a dialog and 5 in the panel", async () => {
    await open();
    await userEvent.click(button("31 bands"));
    const dialog = within(await screen.findByRole("dialog", { name: "Equalizer, 31 bands" }));
    expect(dialog.getAllByRole("slider")).toHaveLength(31);
    move("EQ 12.5k Hz", 2);
    await soon(() => expect(sent().gains[31][28]).toBe(2));
    await userEvent.click(dialog.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(button("Adjust 31 bands…")).toBeInTheDocument();
    await userEvent.click(button("5 bands"));
    expect(slider("EQ 3.6k Hz")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("resets the equalizer alone", async () => {
    await open({ shape: { ...flat, bass: 3, preamp: -2, gains: { 10: Array(10).fill(2) } } });
    expect(preset()).toHaveDisplayValue("Custom");
    await userEvent.click(button("Reset equalizer"));
    expect(sent()).toEqual({ ...flat, bass: 3, gains: { 10: Array(10).fill(0) } });
    expect(preset()).toHaveDisplayValue("Flat");
  });
});

describe("Presets", () => {
  const mine: SoundPreset[] = [
    { name: "Mine", preamp: -1, gains: [1, 2, 3, 4, 5] },
    { name: "HD 650", imported: hd650 },
  ];

  it("applies a saved one with its own number of bands", async () => {
    api.getSoundPresets.mockResolvedValue(mine);
    await open();
    await userEvent.selectOptions(preset(), "Mine");
    expect(sent()).toMatchObject({ bands: 5, preamp: -1, gains: { 5: [1, 2, 3, 4, 5] } });
    expect(preset()).toHaveDisplayValue("Mine");
  });

  it("renames and deletes, and refuses a name twice", async () => {
    api.getSoundPresets.mockResolvedValue(mine);
    await open();
    await userEvent.selectOptions(preset(), "Mine");
    await userEvent.click(button("Rename preset Mine"));
    const field = screen.getByLabelText("Preset name");
    await userEvent.clear(field);
    await userEvent.type(field, "hd 650{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("already have a preset called “HD 650”");
    await userEvent.clear(field);
    await userEvent.type(field, "Yours{Enter}");
    await soon(() => expect(preset()).toHaveDisplayValue("Yours"));
    expect(api.setSoundPresets.mock.lastCall![0].map((p) => p.name)).toEqual(["Yours", "HD 650"]);
    await userEvent.click(button("Delete preset Yours"));
    expect(api.setSoundPresets.mock.lastCall![0]).toEqual([mine[1]]);
    await soon(() => expect(preset()).toHaveDisplayValue("Custom"));
  });

  it("imports a file, uses and saves it, and goes back to the bands", async () => {
    const curve = { 10: Array(10).fill(2) };
    api.importEqPreset.mockResolvedValue(hd650);
    await open({ shape: { ...flat, headroom: false, preamp: 3, gains: curve } });
    await userEvent.click(button("Import…"));
    await soon(() => expect(preset()).toHaveDisplayValue("HD 650"));
    expect(sent()).toMatchObject({ imported: hd650, preamp: 0, headroom: true, gains: curve });
    expect(api.setSoundPresets).toHaveBeenCalledWith([{ name: "HD 650", imported: hd650 }]);
    const filters = within(screen.getByRole("list", { name: "Filters of this preset" }));
    expect(filters.getByText("Low shelf · 105 Hz · +6.4 dB · Q 0.7")).toBeInTheDocument();
    expect(filters.getByText("Peak · 8800 Hz · -5 dB · 0.5 oct")).toBeInTheDocument();
    expect(screen.queryByLabelText("EQ 1k Hz")).toBeNull();

    // Again: nothing new to save.
    await userEvent.click(button("Import…"));
    expect(api.setSoundPresets).toHaveBeenCalledTimes(1);
    await userEvent.click(button("Back to bands"));
    expect(slider("EQ 1k Hz")).toHaveValue("2");
  });

  it("does not overwrite another preset with the same name", async () => {
    api.getSoundPresets.mockResolvedValue([{ name: "HD 650", preamp: 0, gains: Array(10).fill(1) }]);
    api.importEqPreset.mockResolvedValue(hd650);
    await open();
    await userEvent.click(button("Import…"));
    await soon(() => expect(preset()).toHaveDisplayValue("HD 650 (2)"));
  });

  it("shows why a file was refused, and changes nothing", async () => {
    api.importEqPreset.mockRejectedValue("Line 2: Iwaks can't run GraphicEQ.");
    await open();
    await userEvent.click(button("Import…"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Line 2: Iwaks can't run GraphicEQ.");
    api.importEqPreset.mockResolvedValue(null);
    await userEvent.click(button("Import…"));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(api.playerSetShape).not.toHaveBeenCalled();
  });
});

describe("Dynamics", () => {
  it("says how much louder it gets without headroom", async () => {
    await open({ shape: { ...flat, bass: 6 }, headroomDb: 6.04 });
    expect(screen.getByText(/makes it 6 dB louder/)).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText("Automatic headroom"));
    expect(sent().headroom).toBe(false);
    expect(screen.getByText(/can distort/)).toBeInTheDocument();
  });

  it("shows the compressor's controls once it is on", async () => {
    await open();
    expect(screen.queryByLabelText("Compressor ratio")).toBeNull();
    await userEvent.click(screen.getByLabelText("Compressor"));
    move("Compressor ratio", 4.5);
    await soon(() => expect(sent().compressor).toMatchObject({ on: true, ratio: 4.5 }));
    expect(slider("Compressor ratio")).toHaveAttribute("aria-valuetext", "4.5:1");
    fireEvent.doubleClick(slider("Compressor ratio"));
    await soon(() => expect(sent().compressor.ratio).toBe(3));
  });

  it("tells when the player could not use the settings, and what is in use", async () => {
    const shape = { ...flat, bass: 1, limiter: true };
    await open({ shape, shapeFailed: true });
    expect(screen.getByRole("alert")).toHaveTextContent("could not use the settings below");
    expect(soundSummary({ ...base, shape })).toEqual(["tone changed", "limiter on"]);
    expect(soundSummary(base)).toEqual([]);
  });
});
