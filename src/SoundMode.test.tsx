import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as realApi from "./api";
import { signalText, SoundMode } from "./SoundMode";
import { SoundPanel, soundSummary } from "./SoundPanel";
import type { OriginalPreview, PlayerState } from "./types";
import { VolumeSlider } from "./VolumeSlider";

vi.mock("./api");
const api = vi.mocked(realApi);

const adjusted = {
  current: null,
  volume: 40,
  speed: 1.25,
  sleepRemaining: null,
  shape: {
    bands: 10,
    gains: { 10: Array(10).fill(1) },
    imported: null,
    preamp: -2,
    bass: 0,
    treble: 0,
    balance: 0,
    headroom: true,
    limiter: false,
    compressor: { on: false, threshold: -18, ratio: 3, attack: 20, release: 250 },
  },
  headroomDb: 0,
  shapeFailed: false,
  replaygain: "track",
  audioDevice: "wasapi/{dac}",
  soundMode: "adjusted",
  signal: null,
} as unknown as PlayerState;
const original: PlayerState = { ...adjusted, soundMode: "original" };
const dac: OriginalPreview = { device: "wasapi/{dac}", refusal: null, bus: "usb", hardwareVolume: true, louderDb: 0 };

beforeEach(() => {
  vi.resetAllMocks();
  api.getSoundPresets.mockResolvedValue([]);
  api.setSoundMode.mockResolvedValue();
  api.playerSetVolume.mockResolvedValue();
  api.setDeviceVolume.mockResolvedValue();
});
afterEach(() => vi.useRealTimers());

const button = (name: string) => screen.getByRole("button", { name });
const askFor = async (preview: OriginalPreview) => {
  api.previewOriginal.mockResolvedValue(preview);
  const view = render(<SoundMode state={adjusted} />);
  await userEvent.click(button("Original"));
  return view;
};

describe("Sound mode", () => {
  it("asks before switching, and cancelling changes nothing", async () => {
    await askFor(dac);
    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.getByText(/lowers the volume of your device first/)).toBeInTheDocument();
    expect(dialog.getByText(/Other apps are silent/)).toBeInTheDocument();
    expect(dialog.getByText(/wireless dongle/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(api.setSoundMode).not.toHaveBeenCalled();

    await userEvent.click(button("Original"));
    await userEvent.click(await screen.findByRole("button", { name: "Switch, paused" }));
    expect(api.setSoundMode).toHaveBeenCalledExactlyOnceWith("original", "wasapi/{dac}");
  });

  it("says how much louder it can get when the device can't make up for it", async () => {
    const { unmount } = await askFor({ ...dac, bus: "other", hardwareVolume: false, louderDb: 28 });
    const text = (await screen.findByRole("dialog")).textContent;
    expect(text).toContain("about 28 dB louder");
    expect(text).toContain("DAC or amplifier");
    expect(text).not.toContain("dongle");
    unmount();
    await askFor({ ...dac, louderDb: 4 });
    expect((await screen.findByRole("dialog")).textContent).toContain("about 4 dB louder");
  });

  it.each([
    ["noDevice", /in Settings to use Original/],
    ["bluetooth", /Bluetooth always changes the sound/],
    ["notConnected", /not connected/],
    ["muted", /muted in Windows/],
  ] as const)("explains why Original is not possible: %s", async (refusal, why) => {
    await askFor({ ...dac, refusal });
    expect(await screen.findByRole("alert")).toHaveTextContent(why);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("goes back to Adjusted without a question, and reports a failure", async () => {
    api.setSoundMode.mockRejectedValue("mpv refused a setting");
    render(<SoundMode state={original} />);
    expect(button("Original")).toHaveAttribute("aria-pressed", "true");
    await userEvent.click(button("Adjusted"));
    expect(api.setSoundMode).toHaveBeenCalledWith("adjusted", "wasapi/{dac}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't switch");
    expect(button("Adjusted")).toBeEnabled();
  });

  it("claims bit-perfect only for that verdict", () => {
    expect(signalText({ kind: "bitPerfect", rate: 96000, bits: 24 })).toBe(
      "Bit-perfect · 24-bit/96 kHz",
    );
    expect(signalText({ kind: "converted", rate: 48000, bits: 16, channels: 2 })).toBe(
      "Converted to 16-bit/48 kHz",
    );
    expect(signalText({ kind: "lossy" })).toMatch(/^Compressed file/);
    expect(signalText({ kind: "unconfirmed" })).toMatch(/^Could not confirm/);
  });
});

describe("Sound panel in Original", () => {
  it("locks what has no effect, shows the kept settings, and leaves the sleep timer", () => {
    render(<SoundPanel state={original} />);
    for (const name of ["1.25×", "Reset equalizer", "Import…"]) expect(button(name)).toBeDisabled();
    for (const slider of screen.getAllByRole("slider")) expect(slider).toBeDisabled();
    expect(screen.getByLabelText("ReplayGain mode")).toBeDisabled();
    expect(button("1.25×")).toHaveAttribute("aria-pressed", "true");
    expect(button("30 min")).toBeEnabled();
    expect(screen.getByText(/your settings are kept/)).toBeInTheDocument();
    expect(soundSummary(original)).toEqual(["Original"]);
    expect(soundSummary(adjusted)).toEqual(["1.25×", "equalizer on"]);
  });
});

describe("Volume slider", () => {
  const move = (to: number) => {
    fireEvent.change(screen.getByRole("slider"), { target: { value: String(to) } });
    fireEvent.pointerUp(screen.getByRole("slider"));
  };

  it("sets the volume of Iwaks in Adjusted", () => {
    render(<VolumeSlider state={adjusted} />);
    expect(screen.getByRole("slider", { name: "Volume" })).toHaveValue("40");
    move(55);
    expect(api.playerSetVolume).toHaveBeenCalledWith(55);
    expect(api.getDeviceVolume).not.toHaveBeenCalled();
  });

  it("sets the volume of the device in Original, never that of Iwaks", async () => {
    api.getDeviceVolume.mockResolvedValue(12);
    render(<VolumeSlider state={original} />);
    await waitFor(() => expect(screen.getByRole("slider")).toHaveValue("12"));
    move(15);
    expect(api.setDeviceVolume).toHaveBeenCalledWith(15, "wasapi/{dac}");
    expect(api.playerSetVolume).not.toHaveBeenCalled();
  });

  it("follows a change made in Windows", async () => {
    vi.useFakeTimers();
    api.getDeviceVolume.mockResolvedValue(12);
    render(<VolumeSlider state={original} />);
    await act(async () => {});
    api.getDeviceVolume.mockResolvedValue(30);
    await act(async () => void vi.advanceTimersByTime(1100));
    expect(screen.getByRole("slider")).toHaveValue("30");
  });

  it("is locked, with the reason, when the device has no volume", async () => {
    api.getDeviceVolume.mockResolvedValue(null);
    render(<VolumeSlider state={original} />);
    await act(async () => {});
    const slider = screen.getByRole("slider", { name: "Set the volume on your DAC or amplifier" });
    expect(slider).toBeDisabled();
  });
});
