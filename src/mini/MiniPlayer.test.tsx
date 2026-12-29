import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api";
import type { PlayerState, Track } from "../types";
import { MiniPlayer } from "./MiniPlayer";

const win = vi.hoisted(() => ({ startDragging: vi.fn(), close: vi.fn(), minimize: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("../api", async (original) => {
  const real = await original<typeof import("../api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});
const scale = new EventTarget();
window.matchMedia ??= () => scale as MediaQueryList;
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const track = {
  id: 1,
  path: "C:\\Music\\a.flac",
  title: "Surabaya",
  artist: "Crayon Case",
  album: "Kota",
  format: "flac",
  durationMs: 238_000,
} as Track;
const playing = {
  current: track,
  position: 83,
  duration: 238,
  paused: false,
  stopped: false,
  shuffle: false,
  repeat: "off",
  mute: false,
  volume: 60,
  soundMode: "adjusted",
  audioDevice: "",
  failure: null,
} as PlayerState;

const m = vi.mocked(api);
beforeEach(() => {
  vi.clearAllMocks();
  for (const call of [m.playerPrev, m.playerNext, m.playerTogglePlay, m.playQueueAt, m.playTracks])
    call.mockResolvedValue();
  m.getPlayerState.mockResolvedValue(playing);
  m.listenPlayer.mockResolvedValue(() => {});
  m.listenMiniAbove.mockResolvedValue(() => {});
  m.readCover.mockResolvedValue(null);
  m.getQueue.mockResolvedValue([track]);
  m.listPlaylists.mockResolvedValue([{ id: 4, name: "Night", trackCount: 1, coverPath: null }]);
  m.getPlaylistTracks.mockResolvedValue([track]);
  m.miniOpensAbove.mockResolvedValue(false);
  m.setMiniPanel.mockResolvedValue(false);
  m.setMiniShape.mockResolvedValue(false);
  m.whenOnScreen.mockImplementation((run) => {
    run();
    return () => {};
  });
  m.getLyrics.mockResolvedValue({ kind: "notFound", online: true, tagged: true });
});

const push = (state: PlayerState) => act(() => m.listenPlayer.mock.lastCall![0](state));
const panelCalls = () => m.setMiniPanel.mock.calls.slice(1); // the first is from the start
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const click = (name: string | RegExp) => userEvent.click(button(name));
async function start(shape: "compact" | "square" = "compact") {
  render(<MiniPlayer initial={shape} />);
  await screen.findByText("Surabaya");
}

describe.each(["compact", "square"] as const)("mini player, %s", (shape) => {
  it("shows the song, its real format and the time that is left", async () => {
    await start(shape);
    expect(screen.getByText("Crayon Case · Kota")).toBeInTheDocument();
    expect(screen.getByText("FLAC")).toBeInTheDocument();
    expect(screen.getByText("1:23")).toBeInTheDocument();
    expect(screen.getByText("-2:35")).toBeInTheDocument();
    push({ ...playing, paused: true });
    expect(screen.getByText("Surabaya")).toBeInTheDocument();
    expect(button("Play")).toBeInTheDocument();
  });

  it("has every control", async () => {
    await start(shape);
    for (const [name, call] of [
      ["Previous track", api.playerPrev],
      ["Pause", api.playerTogglePlay],
      ["Next track", api.playerNext],
      ["Open Iwaks", api.openMain],
      ["Minimize", win.minimize],
      ["Close mini player", win.close],
    ] as const) {
      await click(name);
      expect(call, name).toHaveBeenCalledOnce();
    }
    await click("Options");
    await click("Shuffle");
    expect(api.playerSetShuffle).toHaveBeenCalledWith(true);
    await click("Repeat: off");
    expect(api.playerSetRepeat).toHaveBeenCalledWith("all");
  });

  it("asks for the other shape and then shows it", async () => {
    const other = shape === "compact" ? "square" : "compact";
    await start(shape);
    await click(`Switch to ${other}`);
    expect(api.setMiniShape).toHaveBeenCalledWith(other);
    expect(await screen.findByRole("button", { name: `Switch to ${shape}` })).toBeInTheDocument();
  });
});

describe("mini player", () => {
  it("falls back to the app name only when nothing is loaded", async () => {
    m.getPlayerState.mockResolvedValue({ ...playing, current: null });
    render(<MiniPlayer />);
    expect(await screen.findByText("Nothing playing")).toBeInTheDocument();
    expect(screen.getByText("Iwaks")).toBeInTheDocument();
    expect(screen.getByRole("slider", { name: "Seek" })).toBeDisabled();
  });

  it("scrolls the artist and album only when they do not fit", async () => {
    const width = vi.spyOn(Element.prototype, "getBoundingClientRect");
    width.mockImplementation(function (this: Element) {
      return { width: this.className === "marquee-text" ? 300 : 200 } as DOMRect;
    });
    await start();
    const line = () => document.querySelector<HTMLElement>(".marquee")!;
    expect(line().dataset).toMatchObject({ moving: "true", running: "true" });
    push({ ...playing, paused: true });
    expect(line().dataset.running).toBe("false");
    width.mockReturnValue({ width: 200 } as DOMRect);
    push({ ...playing, current: { ...track, album: null } });
    expect(line().dataset.moving).toBe("false");
    expect(line()).toHaveTextContent(/^Crayon Case$/);
  });

  it("seeks once on release without moving the window", async () => {
    await start();
    const seek = screen.getByRole("slider", { name: "Seek" });
    fireEvent.mouseDown(seek);
    fireEvent.change(seek, { target: { value: "120" } });
    fireEvent.change(seek, { target: { value: "150" } });
    expect(screen.getByText("2:30")).toBeInTheDocument();
    expect(screen.getByText("-1:28")).toBeInTheDocument();
    expect(api.playerSeek).not.toHaveBeenCalled();
    fireEvent.pointerUp(seek);
    expect(m.playerSeek.mock.calls).toEqual([[150]]);
    expect(win.startDragging).not.toHaveBeenCalled();
  });

  it("drags from anywhere that is not a control", async () => {
    await start();
    fireEvent.mouseDown(screen.getByText("Surabaya"), { button: 2 });
    expect(win.startDragging).not.toHaveBeenCalled();
    fireEvent.mouseDown(screen.getByText("Surabaya"));
    expect(win.startDragging).toHaveBeenCalledOnce();
  });

  it("sets the volume of Iwaks, and mutes with a second press", async () => {
    await start();
    await click("Volume");
    const volume = screen.getByRole("slider", { name: "Volume" });
    expect(volume).toHaveFocus();
    fireEvent.change(volume, { target: { value: "30" } });
    fireEvent.pointerUp(volume);
    expect(api.playerSetVolume).toHaveBeenCalledWith(30);
    await click("Mute");
    expect(api.playerToggleMute).toHaveBeenCalledOnce();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("slider", { name: "Volume" })).toBeNull();
    expect(button("Volume")).toHaveFocus();
  });

  it("sets the volume of the device in Original", async () => {
    m.getPlayerState.mockResolvedValue({ ...playing, soundMode: "original", audioDevice: "dac" });
    m.getDeviceVolume.mockResolvedValue(40);
    m.setDeviceVolume.mockResolvedValue();
    await start();
    await click("Volume");
    const volume = await screen.findByRole("slider", { name: "Volume of your device" });
    await waitFor(() => expect(volume).toHaveValue("40"));
    expect(volume).toHaveFocus();
    fireEvent.change(volume, { target: { value: "35" } });
    fireEvent.pointerUp(volume);
    expect(api.setDeviceVolume).toHaveBeenCalledWith(35, "dac");
    expect(api.playerSetVolume).not.toHaveBeenCalled();
  });

  it("opens one panel at a time and makes room for it once", async () => {
    await start();
    await click("Lyrics");
    expect(await screen.findByRole("region", { name: "Lyrics" })).toBeInTheDocument();
    await click("Queue");
    const queue = await screen.findByRole("region", { name: "Queue" });
    expect(screen.queryByRole("region", { name: "Lyrics" })).toBeNull();
    expect(panelCalls()).toEqual([[true]]);
    // The list only; saving and clearing are for the main window.
    expect(within(queue).queryByRole("button", { name: "Clear queue" })).toBeNull();
    await click("Queue");
    await waitFor(() => expect(screen.queryByRole("region", { name: "Queue" })).toBeNull());
    expect(panelCalls()).toEqual([[true], [false]]);
  });

  it("closes again with a second click, however fast", async () => {
    await start();
    const lyrics = button("Lyrics");
    fireEvent.click(lyrics);
    fireEvent.click(lyrics);
    await waitFor(() => expect(panelCalls()).toEqual([[true], [false]]));
    expect(screen.queryByRole("region", { name: "Lyrics" })).toBeNull();
  });

  it("gives the keyboard back when a panel closes", async () => {
    await start();
    await click("Lyrics");
    await click("Queue");
    await screen.findByRole("region", { name: "Queue" });
    button("Close queue").focus();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(button("Queue")).toHaveFocus());
  });

  it("keeps a panel opened while a playlist was loading", async () => {
    let load = (_: Track[]) => {};
    m.getPlaylistTracks.mockReturnValue(new Promise((done) => (load = done)));
    await start();
    await click("Options");
    await click("Choose what to play");
    await userEvent.click(await screen.findByRole("button", { name: /Night/ }));
    await click("Queue");
    await screen.findByRole("region", { name: "Queue" });
    await act(async () => load([track]));
    expect(api.playTracks).toHaveBeenCalled();
    expect(screen.getByRole("region", { name: "Queue" })).toBeInTheDocument();
    await click("Options");
    await click("Choose what to play");
    expect(await screen.findByRole("button", { name: /Night/ })).toHaveAttribute("aria-current");
  });

  it("puts the panel above when there is no room below", async () => {
    m.miniOpensAbove.mockResolvedValue(true);
    await start();
    await click("Lyrics");
    const panel = await screen.findByRole("region", { name: "Lyrics" });
    expect(panel.parentElement).toHaveAttribute("data-above", "true");
  });

  it("plays a chosen song of the queue", async () => {
    await start();
    await click("Queue");
    const queue = await screen.findByRole("region", { name: "Queue" });
    // jsdom has no layout, so rows count as on screen because of the overscan.
    await userEvent.click(await within(queue).findByText("Surabaya"));
    expect(api.playQueueAt).toHaveBeenCalledWith(0);
    expect(win.startDragging).not.toHaveBeenCalled();
  });

  it("plays a playlist and closes the list", async () => {
    await start();
    await click("Options");
    await click("Choose what to play");
    await userEvent.click(await screen.findByRole("button", { name: /Night/ }));
    expect(api.getPlaylistTracks).toHaveBeenCalledWith(4);
    expect(api.playTracks).toHaveBeenCalledWith([track], 0);
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Choose what to play" })).toBeNull(),
    );
  });

  it("closes with Escape what is on top, and never the window", async () => {
    await start();
    await click("Lyrics");
    await screen.findByRole("region", { name: "Lyrics" });
    await click("Options");
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("button", { name: "Shuffle" })).toBeNull();
    expect(screen.getByRole("region", { name: "Lyrics" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("region", { name: "Lyrics" })).toBeNull());
    await userEvent.keyboard("{Escape}");
    expect(win.close).not.toHaveBeenCalled();
  });

  it("has the shortcuts of the main window", async () => {
    m.playerSeekRelative.mockResolvedValue();
    await start();
    fireEvent.keyDown(document.body, { code: "Space" });
    fireEvent.keyDown(document.body, { code: "ArrowRight" });
    fireEvent.keyDown(document.body, { code: "ArrowLeft", shiftKey: true });
    fireEvent.keyDown(document.body, { code: "ArrowRight", altKey: true });
    expect(api.playerTogglePlay).toHaveBeenCalledOnce();
    expect(m.playerSeekRelative.mock.calls).toEqual([[10]]);
    expect(api.playerPrev).toHaveBeenCalledOnce();
  });

  it("tells the window when the text size of Windows changes, every time", async () => {
    m.miniRescaled.mockResolvedValue();
    await start();
    scale.dispatchEvent(new Event("change"));
    scale.dispatchEvent(new Event("change"));
    expect(api.miniRescaled).toHaveBeenCalledTimes(2);
  });

  it("says so when something does not work", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    m.playerNext.mockRejectedValue("libmpv is gone");
    await start();
    await click("Next track");
    expect(await screen.findByRole("alert")).toHaveTextContent(/Playback is unavailable/);
    push({ ...playing, failure: { title: "B", count: 1, output: false, position: 0 } });
    expect(screen.getByRole("alert")).toBeInTheDocument();
  });
});