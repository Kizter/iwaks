import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import App from "./App";
import type { Kept } from "./kept";
import { restoreScroll } from "./scrollMemory";
import { viewKey } from "./views";
import type { PlayerState, Shape, Track } from "./types";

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

const flatShape: Shape = {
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
  shape: flatShape,
  headroomDb: 0,
  shapeFailed: false,
  replaygain: "off",
  audioDevice: "",
  prefetched: false,
  failure: null,
  soundMode: "adjusted",
  signal: null,
} as PlayerState;

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  const m = vi.mocked(api);
  for (const list of [m.getTracks, m.searchTracks, m.getQueue, m.getRecentlyAdded]) list.mockResolvedValue(tracks);
  for (const none of [
    m.listGenres,
    m.listDecades,
    m.getSoundPresets,
    m.listAudioDevices,
    m.getDownloads,
    m.getDownloadedSongs,
  ]) {
    none.mockResolvedValue([]);
  }
  m.playerSetShape.mockResolvedValue();
  m.listenMainLeaving.mockResolvedValue(() => {});
  m.mainLeft.mockResolvedValue();
  m.listPlaylists.mockResolvedValue([{ id: 1, name: "Night", trackCount: 2, coverPath: null }]);
  m.getPlaylistTracks.mockResolvedValue(tracks.slice(0, 2));
  m.getPlayerState.mockResolvedValue(player);
  m.getRecentlyPlayed.mockResolvedValue([tracks[3], tracks[25]]);
  m.getPicks.mockResolvedValue({
    quick: [tracks[3], tracks[0]],
    mixes: [{ name: "Ann", tracks: tracks.slice(5, 9) }],
    recommended: [tracks[30]],
  });
  m.browseExtension.mockResolvedValue({ shelves: [], categories: [], needsVerification: false });
  m.readCover.mockResolvedValue(null);
  m.getLyrics.mockResolvedValue({ online: false, tagged: true, kind: "off" });
  m.whenOnScreen.mockImplementation((run) => (run(), () => {}));
  m.getOnlineLyrics.mockResolvedValue(false);
  m.getSongDetails.mockResolvedValue({ composer: null, releaseDate: null });
  m.getAudioDevice.mockResolvedValue("");
  m.getDeviceVolume.mockResolvedValue(null);
  m.getAudioExclusive.mockResolvedValue(false);
  m.getCrossfade.mockResolvedValue({ enabled: false, seconds: 3 });
  m.getOnlineCover.mockResolvedValue(false);
  m.getLogPath.mockResolvedValue(null);
  m.getTheme.mockResolvedValue("system");
  m.getExtensions.mockResolvedValue({ repos: [], installed: [] });
  m.getDownloadFolder.mockResolvedValue({ path: "C:\\Music\\Iwaks", isDefault: true });
  for (const listen of [
    m.listenPlayer,
    m.listenScan,
    m.listenTheme,
    m.listenHistory,
    m.listenDownloads,
    m.listenDownloadProgress,
  ]) {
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

/** Start the app and go to Library > Songs. */
async function open() {
  render(<App />);
  await menu("Library");
  await screen.findByText("Song 0", { selector: ".track-title" });
}

describe("navigation (issue #36)", () => {
  it("has five menus, with the queue no longer among them", async () => {
    await open();
    const items = [...document.querySelectorAll(".sidebar .nav-item")].map((b) => b.textContent);
    expect(items).toEqual(["Home", "Search", "Library", "Repo", "Settings"]);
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
});

describe("player bar panels (issue #37)", () => {
  const openPanel = async (name: string) => {
    await userEvent.click(screen.getByRole("button", { name }));
    return within(await screen.findByRole("dialog", { name }));
  };
  const gone = (name: string) =>
    waitFor(() => expect(screen.queryByRole("dialog", { name })).toBeNull());

  it("opens the queue over the page, on the playing track, and closes it again", async () => {
    vi.mocked(api).getPlayerState.mockResolvedValue({ ...player, current: tracks[30], index: 30 });
    await open();
    await tab("Albums");
    const queue = await openPanel("Queue");
    expect(await queue.findByText("Song 30")).toBeInTheDocument();
    expect(queue.queryByText("Song 0")).toBeNull();
    expect(screen.getByText("Red", { selector: ".group-name" })).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Queue" }));
    await gone("Queue");
  });

  it("keeps every queue action", async () => {
    await open();
    const queue = await openPanel("Queue");
    await userEvent.click(await queue.findByRole("button", { name: "Remove Song 1 from the queue" }));
    expect(api.removeFromQueue).toHaveBeenCalledWith(1);

    fireEvent.click(queue.getByText("Song 2"));
    await waitFor(() => expect(api.playQueueAt).toHaveBeenCalledWith(2));
    fireEvent.keyDown(queue.getByText("Song 2").closest("li")!, { key: "ArrowUp", altKey: true });
    await waitFor(() => expect(api.reorderQueue).toHaveBeenCalledWith(2, 1));

    await userEvent.click(queue.getByRole("button", { name: "Reshuffle" }));
    expect(api.playerReshuffle).toHaveBeenCalled();

    await userEvent.click(queue.getByRole("button", { name: "Save as playlist" }));
    await userEvent.type(queue.getByRole("textbox", { name: "Playlist name" }), "Mine{Enter}");
    expect(await queue.findByText("Saved as “Mine”")).toBeInTheDocument();
    expect(api.saveQueueAsPlaylist).toHaveBeenCalledWith("Mine");

    vi.mocked(api).getQueue.mockResolvedValue([]);
    await userEvent.click(queue.getByRole("button", { name: "Clear queue" }));
    expect(await queue.findByText("The queue is empty")).toBeInTheDocument();
    expect(api.clearQueue).toHaveBeenCalled();
  });

  it("says so in the panel when a queue action fails", async () => {
    await open();
    vi.mocked(api).clearQueue.mockRejectedValueOnce(new Error("boom"));
    const queue = await openPanel("Queue");
    await userEvent.click(await queue.findByRole("button", { name: "Clear queue" }));
    expect(await queue.findByRole("alert")).toHaveTextContent("Couldn't clear the queue");
  });

  it("keeps every sound control, and applies it", async () => {
    await open();
    const sound = await openPanel("Sound");
    await userEvent.click(sound.getByRole("button", { name: "1.5×" }));
    expect(api.playerSetSpeed).toHaveBeenCalledWith(1.5);
    await userEvent.click(sound.getByRole("button", { name: "30 min" }));
    expect(api.playerSetSleepTimer).toHaveBeenCalledWith(1800);
    await userEvent.selectOptions(sound.getByLabelText("Equalizer preset"), "Jazz");
    expect(api.playerSetShape).toHaveBeenCalledWith({
      ...flatShape,
      gains: { 10: [3, 2, 1, 2, -1, -1, 0, 1, 2, 3] },
    }, "");
    await userEvent.selectOptions(sound.getByLabelText("ReplayGain mode"), "album");
    expect(api.playerSetReplayGain).toHaveBeenCalledWith("album");
    expect(sound.getAllByRole("slider")).toHaveLength(14); // bands, tone, balance, preamp

    fireEvent.change(sound.getByLabelText("EQ 1k Hz"), { target: { value: "4" } });
    await waitFor(() =>
      expect(vi.mocked(api).playerSetShape.mock.lastCall![0].gains[10][5]).toBe(4),
    );
  });

  it("shows what the player reports: time left, and what is switched on", async () => {
    vi.mocked(api).getPlayerState.mockResolvedValue({ ...player, speed: 1.25, sleepRemaining: 90 });
    await open();
    expect(screen.getByRole("button", { name: "Sound" })).toHaveAttribute(
      "title",
      "Sound · 1.25× · sleep timer on",
    );
    const sound = await openPanel("Sound");
    expect(sound.getByText("Stops in 1:30")).toBeInTheDocument();
    expect(sound.getByRole("button", { name: "Off" })).toHaveAttribute("aria-pressed", "false");
    expect(sound.getByRole("button", { name: "1.25×" })).toHaveAttribute("aria-pressed", "true");
  });

  it("shows one panel at a time", async () => {
    await open();
    await openPanel("Queue");
    await openPanel("Lyrics");
    await gone("Queue");
    expect(screen.getByRole("dialog", { name: "Lyrics" })).toBeInTheDocument();
  });

  it("closes the panel before Now Playing on Escape, and hands focus back", async () => {
    await open();
    await userEvent.keyboard("n");
    await openPanel("Queue");
    await userEvent.keyboard("{Escape}");
    await gone("Queue");
    expect(screen.getByRole("button", { name: "Queue" })).toHaveFocus();
    expect(screen.queryByRole("navigation", { name: "Library sections" })).toBeNull();
    await userEvent.keyboard("{Escape}");
    expect(await screen.findByRole("navigation", { name: "Library sections" })).toBeInTheDocument();
  });

  it("lets Escape cancel naming a playlist without closing the queue", async () => {
    await open();
    const queue = await openPanel("Queue");
    await userEvent.click(await queue.findByRole("button", { name: "Save as playlist" }));
    await userEvent.keyboard("{Escape}");
    expect(await queue.findByRole("button", { name: "Save as playlist" })).toBeInTheDocument();
  });
});

describe("failures are shown (issue #52)", () => {
  const presets = [{ name: "Mine", preamp: 0, gains: Array(10).fill(0.5) }];
  const openSound = async () => {
    await userEvent.click(screen.getByRole("button", { name: "Sound" }));
    return within(await screen.findByRole("dialog", { name: "Sound" }));
  };

  it("never replaces presets it could not read", async () => {
    vi.mocked(api).getSoundPresets.mockRejectedValueOnce("database is locked");
    vi.mocked(api).getSoundPresets.mockResolvedValueOnce(presets);
    vi.mocked(api).setSoundPresets.mockClear();
    await open();
    const sound = await openSound();
    expect(await sound.findByRole("alert")).toHaveTextContent("Couldn't read your saved presets");
    expect(sound.getByRole("button", { name: "Save as…" })).toBeDisabled();

    await userEvent.click(sound.getByRole("button", { name: "Try again" }));
    await sound.findByRole("option", { name: "Mine" });
    await userEvent.click(sound.getByRole("button", { name: "Save as…" }));
    await userEvent.type(sound.getByLabelText("Preset name"), "Two{Enter}");
    await sound.findByRole("option", { name: "Two" });
    expect(vi.mocked(api).setSoundPresets.mock.lastCall![0].map((p) => p.name)).toEqual([
      "Mine",
      "Two",
    ]);
  });

  it("keeps the name of a preset that could not be saved", async () => {
    vi.mocked(api).setSoundPresets.mockRejectedValueOnce("database is locked");
    await open();
    const sound = await openSound();
    await waitFor(() => expect(sound.getByRole("button", { name: "Save as…" })).toBeEnabled());
    await userEvent.click(sound.getByRole("button", { name: "Save as…" }));
    await userEvent.type(sound.getByLabelText("Preset name"), "Two{Enter}");
    expect(await sound.findByRole("alert")).toHaveTextContent("Couldn't save your presets");
    expect(sound.getByLabelText("Preset name")).toHaveValue("Two");
    expect(sound.queryByRole("option", { name: "Two" })).toBeNull();
  });

  it("shows the library after trying again", async () => {
    vi.mocked(api).getTracks.mockRejectedValueOnce("database is locked");
    render(<App />);
    await menu("Library");
    await screen.findByRole("heading", { name: "Couldn't load your library" });
    await tab("Playlists");
    expect(await screen.findByText("Night", { selector: ".group-name" })).toBeInTheDocument();
    await tab("Songs");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await screen.findByText("Song 0", { selector: ".track-title" });
  });

  it("says so when a play button does nothing", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.mocked(api).playTracks.mockRejectedValueOnce("playback is unavailable");
    let tick = (_: PlayerState) => {};
    vi.mocked(api).listenPlayer.mockImplementation(async (on) => {
      tick = on;
      return () => {};
    });
    await open();
    await tab("Albums");
    await userEvent.click(await screen.findByRole("button", { name: "Play Red" }));
    await screen.findByRole("alert");
    // The player reports its state ten times a second.
    act(() => tick(player));
    expect(screen.getByRole("alert")).toHaveTextContent("Playback is unavailable");
  });

  it("says so when a search fails and the old rows stay", async () => {
    await open();
    vi.mocked(api).searchTracks.mockRejectedValueOnce("database is locked");
    await userEvent.type(screen.getByRole("searchbox"), "z");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Couldn't refresh this list");
    await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("counts what an imported playlist left out", async () => {
    const m = vi.mocked(api);
    m.pickM3uFile.mockResolvedValue("C:\\mix.m3u");
    m.importM3u.mockResolvedValueOnce({ id: 1, matched: 1, skipped: 2 });
    await open();
    await tab("Playlists");
    await userEvent.click(screen.getByRole("button", { name: "Import .m3u" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Imported 1 song. Left out 2 songs that are not in your library.",
    );
  });

  it("says what could not be played, on every page, until it is dismissed", async () => {
    let tell = (_: PlayerState) => {};
    vi.mocked(api).listenPlayer.mockImplementation(async (on) => {
      tell = on;
      return () => {};
    });
    await open();
    const fail = (title: string, count: number, output = false) =>
      act(() => tell({ ...player, failure: { title, count, output, position: 0 } }));
    fail("Song 1", 1);
    expect(screen.getByRole("alert")).toHaveTextContent("Couldn't play “Song 1”");
    await menu("Repo");
    expect(screen.getByRole("alert")).toHaveTextContent("Couldn't play “Song 1”");
    await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    fail("Song 1", 1);
    expect(screen.queryByRole("alert")).toBeNull();
    fail("Song 2", 2);
    expect(screen.getByRole("alert")).toHaveTextContent("Couldn't play 2 songs");

    // Chosen again after a dismissal: a new failure.
    await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    act(() => tell(player));
    fail("Song 2", 2);
    expect(screen.getByRole("alert")).toBeInTheDocument();
    fail("Song 3", 1, true);
    expect(screen.getByRole("alert")).toHaveTextContent("audio output");
    vi.mocked(api).retryOutput.mockResolvedValue();
    vi.mocked(api).setSoundMode.mockResolvedValue();
    expect(screen.queryByRole("button", { name: "Use Adjusted" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(api.retryOutput).toHaveBeenCalledOnce();
    act(() =>
      tell({
        ...player,
        soundMode: "original",
        failure: { title: "Song 3", count: 1, output: true, position: 9 },
      }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Use Adjusted" }));
    expect(api.setSoundMode).toHaveBeenCalledWith("adjusted", player.audioDevice);
  });
});

describe("home (issue #38)", () => {
  const section = async (name: string) => within(await screen.findByRole("region", { name }));

  it("is where the app opens, with quick play first", async () => {
    vi.mocked(api).playTracks.mockClear();
    render(<App />);
    await heading("Home");
    const quick = await section("Quick play");
    await userEvent.click(quick.getByRole("button", { name: "Play Song 3" }));
    expect(api.playTracks).toHaveBeenCalledWith([tracks[3], tracks[0]], 0);
    // Already loaded: it goes on instead of starting over.
    await userEvent.click(quick.getByRole("button", { name: "Pause Song 0" }));
    expect(api.playerTogglePlay).toHaveBeenCalled();
    expect(api.playTracks).toHaveBeenCalledTimes(1);
  });

  it("opens a mix, and plays recommendations", async () => {
    render(<App />);
    const recommended = await section("Recommended for you");
    await userEvent.click(recommended.getByRole("button", { name: "Play Song 30" }));
    expect(api.playTracks).toHaveBeenLastCalledWith([tracks[30]], 0);

    await userEvent.click((await section("Mixes for you")).getByText("Ann mix"));
    await heading("Ann mix");
    expect(document.querySelector(".nav-item[aria-current='page']")).toHaveTextContent("Home");
    await userEvent.click(screen.getByText("Song 6", { selector: ".track-title" }));
    expect(api.playTracks).toHaveBeenLastCalledWith(tracks.slice(5, 9), 1);
    await userEvent.click(screen.getByRole("button", { name: "Back to Home" }));
    await heading("Home");
  });

  it("follows the history while it is open", async () => {
    render(<App />);
    await section("Recently played");
    vi.mocked(api).getRecentlyPlayed.mockResolvedValue([tracks[7]]);
    vi.mocked(api).listenHistory.mock.lastCall![0]();
    const played = await section("Recently played");
    expect(await played.findByText("Song 7")).toBeInTheDocument();
  });

  it("shows new music once per album, and opens it even if a search was left on", async () => {
    await open();
    await userEvent.type(screen.getByRole("searchbox"), "zzz");
    await menu("Home");
    const added = await section("Recently added");
    expect(added.getAllByText(/^(Blue|Red)$/)).toHaveLength(2);
    await userEvent.click(added.getByText("Red"));
    await heading("Red");
    expect(screen.getByRole("searchbox")).toHaveValue("");
  });

  it("opens a playlist", async () => {
    render(<App />);
    await userEvent.click((await section("Playlists")).getByText("Night"));
    await heading("Night");
  });

  it("leaves out what does not exist yet", async () => {
    vi.mocked(api).getRecentlyPlayed.mockResolvedValue([]);
    vi.mocked(api).listPlaylists.mockResolvedValue([]);
    render(<App />);
    await section("Recently added");
    expect(screen.queryByRole("region", { name: "Recently played" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Playlists" })).toBeNull();
  });

  it("asks for a folder when the library is empty, and reports problems there", async () => {
    vi.mocked(api).getRecentlyAdded.mockResolvedValue([]);
    vi.mocked(api).pickFolder.mockResolvedValue("C:\\Music");
    vi.mocked(api).scanFolder.mockRejectedValueOnce(new Error("boom"));
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Add music folder" }));
    expect(api.scanFolder).toHaveBeenCalledWith("C:\\Music");
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn't start a scan");
  });

  it("says so when the lists cannot be read, and can try again", async () => {
    vi.mocked(api).getRecentlyAdded.mockRejectedValueOnce(new Error("boom"));
    render(<App />);
    await userEvent.click(await screen.findByRole("button", { name: "Try again" }));
    await section("Recently added");
  });
});

describe("library order and layout", () => {
  const names = (selector: string) =>
    [...document.querySelectorAll(selector)].map((e) => e.textContent);

  it("sorts each section on its own, and remembers it", async () => {
    await open();
    await userEvent.selectOptions(screen.getByLabelText("Sort by"), "album");
    expect(names(".track-row .track-album")[0]).toBe("Blue");
    await userEvent.click(screen.getByRole("button", { name: "Reverse the order" }));
    expect(names(".track-row .track-album")[0]).toBe("Red");
    await userEvent.click(screen.getByRole("button", { name: "Reverse the order" }));
    await tab("Albums");
    await waitFor(() => expect(names(".group-name")).toEqual(["Blue", "Red"]));
    await userEvent.click(screen.getByRole("button", { name: "Reverse the order" }));
    expect(names(".group-name")).toEqual(["Red", "Blue"]);
    await tab("Songs");
    expect(screen.getByLabelText("Sort by")).toHaveValue("album");
    expect(screen.getByRole("button", { name: "Reverse the order" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  it("shows songs as a grid and albums as a list", async () => {
    vi.mocked(api).playTracks.mockClear();
    await open();
    await userEvent.click(screen.getByRole("button", { name: "Grid" }));
    expect(document.querySelector(".track-row")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Play Song 2" }));
    expect(api.playTracks).toHaveBeenCalledWith(tracks, 2);
    await tab("Albums");
    await userEvent.click(screen.getByRole("button", { name: "List" }));
    expect(document.querySelectorAll(".card-row")).toHaveLength(2);
  });

  it("only lets a playlist be reordered in its own order", async () => {
    await open();
    await tab("Playlists");
    await userEvent.click(await screen.findByText("Night", { selector: ".group-name" }));
    await heading("Night");
    await waitFor(() => expect(document.querySelector("[data-track-index]")).not.toBeNull());
    await userEvent.selectOptions(screen.getByLabelText("Sort by"), "name");
    expect(document.querySelector("[data-track-index]")).toBeNull();
    expect(document.querySelectorAll(".track-row")).toHaveLength(2);
    // Only for this playlist.
    expect(Object.keys(JSON.parse(localStorage.getItem("iwaks.library")!))).toEqual(["playlist:1"]);
  });
});

describe("deleting a song", () => {
  const askToDelete = async () => {
    await userEvent.click(screen.getByRole("button", { name: "More for Song 0" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete song" }));
    return within(await screen.findByRole("dialog", { name: "Delete “Song 0”?" }));
  };

  it("asks first, then deletes and reads the library again", async () => {
    const m = vi.mocked(api);
    m.deleteTrack.mockClear();
    m.playTracks.mockClear();
    await open();
    const dialog = await askToDelete();
    expect(dialog.getByText(tracks[0].path)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(m.deleteTrack).not.toHaveBeenCalled();

    const again = await askToDelete();
    m.getTracks.mockResolvedValue(tracks.slice(1));
    await userEvent.click(again.getByRole("button", { name: "Move to Recycle Bin" }));
    expect(m.deleteTrack).toHaveBeenCalledWith(1);
    await waitFor(() =>
      expect(screen.queryByText("Song 0", { selector: ".track-title" })).toBeNull(),
    );
    expect(m.playTracks).not.toHaveBeenCalled();
  });

  it("does nothing when Windows asked too and the answer was no", async () => {
    vi.mocked(api).deleteTrack.mockResolvedValueOnce(false);
    await open();
    const dialog = await askToDelete();
    await userEvent.click(dialog.getByRole("button", { name: "Move to Recycle Bin" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByText(/is in the Recycle Bin/)).toBeNull();
  });

  it("keeps the song and says why when its file cannot be moved", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.mocked(api).deleteTrack.mockRejectedValueOnce(
      "The file could not be moved to the Recycle Bin. It may be open in another app.",
    );
    await open();
    const dialog = await askToDelete();
    await userEvent.click(dialog.getByRole("button", { name: "Move to Recycle Bin" }));
    expect(await dialog.findByRole("alert")).toHaveTextContent("open in another app");
    expect(screen.getByText("Song 0", { selector: ".track-title" })).toBeInTheDocument();
  });
});

describe("keyboard and screen readers", () => {
  it("leaves keys to the lists that use them", async () => {
    vi.mocked(api).playerSeekRelative.mockClear();
    vi.mocked(api).playerTogglePlay.mockClear();
    await open();
    for (const key of [" ", "ArrowRight", "n"]) {
      fireEvent.keyDown(screen.getByLabelText("Sort by"), { key, code: key === " " ? "Space" : key });
    }
    expect(api.playerSeekRelative).not.toHaveBeenCalled();
    expect(api.playerTogglePlay).not.toHaveBeenCalled();
    await heading("Library");
  });

  it("moves the focus to the title of a page that replaced what was clicked", async () => {
    await open();
    await tab("Albums");
    await userEvent.click(await screen.findByText("Red", { selector: ".group-name" }));
    expect(await heading("Red")).toHaveFocus();
    await userEvent.click(screen.getByRole("button", { name: "Back to Albums" }));
    expect(await heading("Library")).toHaveFocus();
  });

  it("plays a row from the keyboard, and says which one is playing", async () => {
    vi.mocked(api).playTracks.mockClear();
    await open();
    const row = screen.getByRole("button", { name: "Play Song 0, Ann" });
    expect(row).toHaveAttribute("aria-current", "true");
    screen.getByRole("button", { name: "Play Song 2, Ann" }).focus();
    await userEvent.keyboard("{Enter}");
    expect(api.playTracks).toHaveBeenCalledTimes(1);
    expect(api.playTracks).toHaveBeenCalledWith(tracks, 2);
  });

  it("goes on with the next row after deleting one", async () => {
    await open();
    await userEvent.click(screen.getByRole("button", { name: "More for Song 3" }));
    await userEvent.keyboard("{End}{Enter}");
    vi.mocked(api).getTracks.mockResolvedValue(tracks.filter((t) => t.id !== 4));
    await userEvent.click(await screen.findByRole("button", { name: "Move to Recycle Bin" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Play Song 4, Ann" })).toHaveFocus(),
    );
    expect(document.querySelector(".main > [role='status']")).toHaveTextContent(
      "“Song 3” is in the Recycle Bin",
    );
  });

  it("says inside the dialog why a playlist could not be created", async () => {
    vi.mocked(api).createPlaylist.mockRejectedValueOnce("database is locked");
    await open();
    await userEvent.click(screen.getByRole("button", { name: "Create a playlist" }));
    const dialog = within(await screen.findByRole("dialog", { name: "New playlist" }));
    await userEvent.type(dialog.getByRole("textbox"), "Mine{Enter}");
    expect(await dialog.findByRole("alert")).toHaveTextContent("Couldn't create the playlist");
  });
});

describe("downloads outside the Search page (issue #50)", () => {
  it("counts them in the sidebar, and brings a saved song into the library", async () => {
    const m = vi.mocked(api);
    let changed = () => {};
    m.listenDownloads.mockImplementation(async (on) => {
      changed = on;
      return () => {};
    });
    const item = {
      id: 1,
      extensionId: "one",
      songId: "a",
      title: "New",
      artist: null,
      album: null,
      coverUrl: null,
      quality: "FLAC",
      phase: "downloading",
      error: null,
      received: 0,
      total: null,
      percent: null,
      trackId: null,
    } as const;
    m.getDownloads.mockResolvedValue([item]);
    render(<App />);
    expect(
      await screen.findByRole("button", { name: "Search, 1 download in progress" }),
    ).toBeInTheDocument();

    m.getTracks.mockClear();
    m.getDownloads.mockResolvedValue([{ ...item, phase: "saved", trackId: 41 }]);
    act(() => changed());
    expect(await screen.findByRole("button", { name: "Search" })).toBeInTheDocument();
    await waitFor(() => expect(m.getTracks).toHaveBeenCalled());
  });
});

describe("making room for the mini player", () => {
  const start: Kept = {
    view: { kind: "home" },
    lastTab: "songs",
    lastLibrary: { kind: "songs" },
    banner: null,
    query: "",
    genre: null,
    decade: null,
    nowPlaying: false,
    search: { text: "", trail: [] },
    scroll: [],
    cards: [],
  };
  const leaving = () => act(async () => vi.mocked(api.listenMainLeaving).mock.lastCall![0]());

  it("hands over the page, and shows it again", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<App />);
    await user.click(await screen.findByRole("button", { name: "Settings" }));
    await leaving();
    const page = vi.mocked(api.mainLeft).mock.lastCall![0];
    expect(JSON.parse(page)).toMatchObject({ view: { kind: "settings" }, query: "" });
    unmount();
    render(<App kept={JSON.parse(page)} />);
    expect(await screen.findByRole("heading", { name: "Settings" })).toBeInTheDocument();
  });

  it.each([
    ["a dialog", "New playlist", "Playlist name"],
    ["an address for a repo", "Repo", "Repo address"],
  ])("stays while there is %s", async (_, button, field) => {
    const user = userEvent.setup();
    vi.mocked(api.getExtensions).mockResolvedValue({ repos: [], installed: [] });
    render(<App kept={{ ...start, view: { kind: "playlists" } }} />);
    await user.click(await screen.findByRole("button", { name: button }));
    await user.type(await screen.findByLabelText(field), "Road trip");
    await leaving();
    expect(api.mainLeft).not.toHaveBeenCalled();
    await user.clear(screen.getByLabelText(field));
    if (button === "New playlist") await user.click(screen.getByRole("button", { name: "Cancel" }));
    await leaving();
    expect(api.mainLeft).toHaveBeenCalledTimes(1);
  });

  it("scrolls a grid back once its cards are there", async () => {
    let answer = (_: Track[]) => {};
    vi.mocked(api.getTracks).mockReturnValue(new Promise((r) => (answer = r)));
    restoreScroll([[viewKey({ kind: "albums" }), 420]]);
    const { container } = render(<App kept={{ ...start, view: { kind: "albums" } }} />);
    const area = () => container.querySelector(".list-wrap")!;
    await waitFor(() => expect(area()).toBeInTheDocument());
    expect(area().scrollTop).toBe(0);
    await act(async () => answer(tracks));
    await waitFor(() => expect(area().scrollTop).toBe(420));
  });
});