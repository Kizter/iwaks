import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import { MiniPlayer } from "./MiniPlayer";
import type { PlayerState, Track } from "./types";

const win = vi.hoisted(() => ({ startDragging: vi.fn(), close: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("./api", async (original) => {
  const real = await original<typeof import("./api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});

const track = {
  id: 1,
  path: "C:\\Music\\a.flac",
  title: "Surabaya",
  artist: "Crayon Case",
  format: "flac",
} as Track;
const playing = {
  current: track,
  position: 83,
  duration: 238,
  paused: false,
  stopped: false,
  shuffle: false,
} as PlayerState;

beforeEach(() => {
  vi.clearAllMocks();
  const m = vi.mocked(api);
  m.getPlayerState.mockResolvedValue(playing);
  m.listenPlayer.mockResolvedValue(() => {});
  m.readCover.mockResolvedValue(null);
  m.getQueue.mockResolvedValue([track]);
  m.listPlaylists.mockResolvedValue([{ id: 4, name: "Night", trackCount: 1, coverPath: null }]);
  m.getPlaylistTracks.mockResolvedValue([track]);
});

const push = (state: PlayerState) =>
  act(() => vi.mocked(api).listenPlayer.mock.lastCall![0](state));

describe("mini player (issue #39)", () => {
  it("keeps the title while paused", async () => {
    render(<MiniPlayer />);
    await screen.findByText("Surabaya");
    push({ ...playing, paused: true });
    expect(screen.getByText("Surabaya")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play" })).toBeInTheDocument();
  });

  it("falls back to the app name only when nothing is loaded", async () => {
    vi.mocked(api).getPlayerState.mockResolvedValue({ ...playing, current: null });
    render(<MiniPlayer />);
    expect(await screen.findByText("Nothing playing")).toBeInTheDocument();
    expect(screen.getByText("Iwaks")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Play" })).toBeInTheDocument();
    expect(screen.getByRole("slider", { name: "Seek" })).toBeDisabled();
  });

  it("shows progress, and seeks once on release without moving the window", async () => {
    render(<MiniPlayer />);
    await screen.findByText("1:23");
    expect(screen.getByText("3:58")).toBeInTheDocument();
    const seek = screen.getByRole("slider", { name: "Seek" });
    fireEvent.mouseDown(seek);
    fireEvent.change(seek, { target: { value: "120" } });
    fireEvent.change(seek, { target: { value: "150" } });
    expect(screen.getByText("2:30")).toBeInTheDocument();
    expect(api.playerSeek).not.toHaveBeenCalled();
    fireEvent.pointerUp(seek);
    expect(vi.mocked(api).playerSeek.mock.calls).toEqual([[150]]);
    expect(win.startDragging).not.toHaveBeenCalled();
  });

  it("still drags from anywhere that is not a control", async () => {
    render(<MiniPlayer />);
    fireEvent.mouseDown(await screen.findByText("Surabaya"));
    expect(win.startDragging).toHaveBeenCalled();
  });

  it("keeps the transport, shuffle, close and playlist choices", async () => {
    render(<MiniPlayer />);
    await screen.findByText("Surabaya");
    for (const [name, call] of [
      ["Previous track", api.playerPrev],
      ["Pause", api.playerTogglePlay],
      ["Next track", api.playerNext],
      ["Close mini player", win.close],
    ] as const) {
      await userEvent.click(screen.getByRole("button", { name }));
      expect(call, name).toHaveBeenCalledOnce();
    }
    await userEvent.click(screen.getByRole("button", { name: "Shuffle" }));
    expect(api.playerSetShuffle).toHaveBeenCalledWith(true);

    await userEvent.click(screen.getByRole("button", { name: "Choose what to play" }));
    await userEvent.click(await screen.findByRole("option", { name: /Night/ }));
    expect(api.getPlaylistTracks).toHaveBeenCalledWith(4);
    expect(api.playTracks).toHaveBeenCalledWith([track], 0);
  });
});
