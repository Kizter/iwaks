import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import App from "./App";
import type { PlayerState, Track } from "./types";

vi.mock("./api", async (original) => {
  const real = await original<typeof import("./api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});

const tracks: Track[] = Array.from({ length: 40 }, (_, i) => ({
  id: i + 1,
  path: `C:\\Music\\${i < 20 ? "Blue" : "Red"}\\${i}.flac`,
  title: `Song ${i}`,
  artist: "Ann",
  album: i < 20 ? "Blue" : "Red",
  albumArtist: "Ann",
  genre: null,
  year: null,
  trackNo: i,
  discNo: 1,
  durationMs: 200_000,
  sampleRate: 96_000,
  bitDepth: 24,
  bitrate: 1_800,
  format: "flac",
  fileSize: 1,
  modifiedAt: 1,
}));

const player = {
  current: tracks[0],
  index: 0,
  listLen: 40,
  position: 5,
  duration: 200,
  paused: false,
  stopped: false,
  volume: 70,
  mute: false,
  repeat: "off",
  shuffle: false,
  queueVersion: 1,
  speed: 1,
  sleepRemaining: null,
  eqPreamp: 0,
  eq: Array(10).fill(0),
  replaygain: "off",
  audioDevice: "",
  prefetched: false,
} as PlayerState;

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const m = vi.mocked(api);
  for (const list of [m.getTracks, m.searchTracks, m.getQueue]) list.mockResolvedValue(tracks);
  for (const none of [m.listGenres, m.listDecades, m.getEqPresets, m.listAudioDevices]) {
    none.mockResolvedValue([]);
  }
  m.listPlaylists.mockResolvedValue([{ id: 1, name: "Night", trackCount: 2 }]);
  m.getPlaylistTracks.mockResolvedValue(tracks.slice(0, 2));
  m.getPlayerState.mockResolvedValue(player);
  m.readCover.mockResolvedValue(null);
  m.getLyrics.mockResolvedValue(null);
  m.getAudioDevice.mockResolvedValue("");
  m.getAudioExclusive.mockResolvedValue(false);
  m.getCrossfade.mockResolvedValue({ enabled: false, seconds: 3 });
  m.getOnlineCover.mockResolvedValue(false);
  m.getLogPath.mockResolvedValue(null);
  m.getTheme.mockResolvedValue("system");
  for (const listen of [m.listenPlayer, m.listenScan, m.listenTheme]) {
    listen.mockResolvedValue(() => {});
  }
});

const menu = (name: string) =>
  userEvent.click(
    within(document.querySelector<HTMLElement>(".sidebar")!).getByRole("button", { name }),
  );
const tab = (name: string) =>
  userEvent.click(
    within(screen.getByRole("navigation", { name: "Library sections" })).getByRole("button", {
      name,
    }),
  );
const heading = (name: string) => screen.findByRole("heading", { level: 1, name });

async function open() {
  render(<App />);
  await screen.findByText("Song 0", { selector: ".track-title" });
}

describe("navigation (issue #36)", () => {
  it("has five menus, with the queue no longer among them", async () => {
    await open();
    const items = [...document.querySelectorAll(".sidebar .nav-item")].map((b) => b.textContent);
    expect(items).toEqual(["Home", "Library", "Repo", "Search", "Settings"]);
  });

  it("opens every menu and marks it as the current page", async () => {
    await open();
    for (const name of ["Home", "Repo", "Search", "Settings", "Library"]) {
      await menu(name);
      await heading(name);
      expect(document.querySelector(".nav-item[aria-current='page']")).toHaveTextContent(name);
    }
  });

  it("keeps all five library sections one click away", async () => {
    await open();
    for (const [name, content] of [
      ["Albums", "Red"],
      ["Artists", "Ann"],
      ["Folders", "Blue"],
      ["Playlists", "Night"],
    ]) {
      await tab(name);
      expect(await screen.findByText(content, { selector: ".group-name" })).toBeInTheDocument();
    }
    await tab("Songs");
    expect(await screen.findByText("Song 0", { selector: ".track-title" })).toBeInTheDocument();
  });

  it("returns to the album it was showing, and a second click goes up to the tab", async () => {
    await open();
    await tab("Albums");
    await userEvent.click(await screen.findByText("Red", { selector: ".group-name" }));
    await heading("Red");

    await menu("Settings");
    await menu("Library");
    await heading("Red");

    await menu("Library");
    await heading("Library");
    expect(screen.getByRole("button", { name: "Albums" })).toHaveAttribute("aria-current", "page");
  });

  it("closing Now Playing from the menu keeps the library where it was", async () => {
    await open();
    await tab("Albums");
    await userEvent.keyboard("n");
    expect(screen.queryByRole("navigation", { name: "Library sections" })).toBeNull();
    await menu("Library");
    expect(await screen.findByText("Red", { selector: ".group-name" })).toBeInTheDocument();
  });

  it("restores the scroll position of a list and starts a new one at the top", async () => {
    await open();
    const list = () => document.querySelector<HTMLElement>(".track-scroll")!;
    list().scrollTop = 900;
    fireEvent.scroll(list());

    await tab("Albums");
    await userEvent.click(await screen.findByText("Red", { selector: ".group-name" }));
    await heading("Red");
    expect(list().scrollTop).toBe(0);

    await menu("Library");
    await tab("Songs");
    expect(list().scrollTop).toBe(900);
    // The virtualised rows have to follow, or the list would come back blank.
    expect(screen.getByText("Song 16", { selector: ".track-title" })).toBeInTheDocument();
    expect(screen.queryByText("Song 0", { selector: ".track-title" })).toBeNull();

    // Positions outlive the component, so leave none behind for the next test.
    list().scrollTop = 0;
    fireEvent.scroll(list());
  });

  it("reaches the queue from the player bar, and goes back the same way", async () => {
    await open();
    await tab("Playlists");
    const button = screen.getByRole("button", { name: "Queue" });
    await userEvent.click(button);
    await heading("Queue");
    expect(screen.getByRole("button", { name: "Clear queue" })).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Queue" }));
    expect(await screen.findByText("Night", { selector: ".group-name" })).toBeInTheDocument();
  });
});
