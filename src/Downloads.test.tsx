import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import { SearchPage } from "./SearchPage";
import type { DownloadItem, DownloadOption, DownloadProgress, FoundSong } from "./types";
import { useDownloads } from "./useDownloads";
import { useSearch } from "./useSearch";

vi.mock("./api", async (original) => {
  const real = await original<typeof import("./api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});

const m = vi.mocked(api);
const onSaved = vi.fn();
let changed: () => void;
let progressed: (p: DownloadProgress) => void;

function Host() {
  return (
    <SearchPage
      search={useSearch()}
      downloads={useDownloads(onSaved)}
      refreshKey={0}
      onOpenRepo={() => {}}
      onOpenLibrary={() => {}}
      onOpenGenre={() => {}}
      onMenu={() => {}}
    />
  );
}

const found: FoundSong = {
  id: "a/1.flac",
  title: "Dark Star",
  artist: "Ann",
  album: "Live",
  durationMs: 61_000,
  coverUrl: null,
  license: "CC0",
  qualities: ["FLAC 24-bit"],
};
const item = (id: number, over: Partial<DownloadItem> = {}): DownloadItem => ({
  id,
  extensionId: "one",
  songId: `${id}`,
  title: `Song ${id}`,
  artist: "Ann",
  album: null,
  coverUrl: null,
  quality: "FLAC",
  phase: "queued",
  error: null,
  received: 0,
  total: null,
  percent: null,
  trackId: null,
  ...over,
});
const option = (id: string, over: Partial<DownloadOption> = {}): DownloadOption => ({
  id,
  label: id.toUpperCase(),
  format: id,
  bitDepth: null,
  sampleRate: null,
  sizeBytes: null,
  ...over,
});
const MB = 1024 ** 2;

const list = async () => within(await screen.findByRole("region", { name: "Downloads" }));
const results = async () => within(await screen.findByRole("region", { name: "One" }));
/** The queue is different now, as the backend would say. */
const becomes = async (items: DownloadItem[], songs: Array<[string, string]> = []) => {
  m.getDownloads.mockResolvedValue(items);
  m.getDownloadedSongs.mockResolvedValue(songs);
  await act(async () => changed());
};
const searchFor = async (text: string) => {
  render(<Host />);
  await userEvent.type(screen.getByRole("searchbox"), `${text}{Enter}`);
};

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  m.getPicks.mockResolvedValue({ quick: [], mixes: [], recommended: [] });
  m.listGenres.mockResolvedValue([]);
  m.browseExtension.mockResolvedValue({ shelves: [], categories: [], needsVerification: false });
  localStorage.clear();
  vi.spyOn(console, "error").mockImplementation(() => {});
  m.searchTracks.mockResolvedValue([]);
  m.getExtensions.mockResolvedValue({
    repos: [],
    installed: [
      {
        manifest: {
          id: "one",
          name: "One",
          version: "1.0.0",
          domains: [],
          localNetwork: false,
          settings: [],
        },
        repoUrl: "https://example.org/registry.json",
        icon: null,
        enabled: true,
      },
    ],
  });
  m.searchExtension.mockResolvedValue({ items: [found], nextPage: null, needsVerification: false });
  m.getDownloads.mockResolvedValue([]);
  m.getDownloadedSongs.mockResolvedValue([]);
  m.listenDownloads.mockImplementation(async (on) => {
    changed = on;
    return () => {};
  });
  m.listenDownloadProgress.mockImplementation(async (on) => {
    progressed = on;
    return () => {};
  });
});

describe("choosing a quality (issue #50)", () => {
  const open = async () => {
    await userEvent.click((await results()).getByRole("button", { name: /^Download Dark Star/ }));
    return within(screen.getByRole("dialog"));
  };

  it("adds the chosen quality and remembers it for the next song", async () => {
    m.getDownloadOptions.mockResolvedValue([
      option("flac", { sizeBytes: 58.2 * MB, sampleRate: 96_000 }),
      option("mp3", { sizeBytes: 5 * MB }),
    ]);
    m.addDownload.mockResolvedValue(1);
    await searchFor("dark");
    let dialog = await open();
    expect(await dialog.findByText("96 kHz · 58.2 MB")).toBeInTheDocument();
    expect(m.getDownloadOptions).toHaveBeenCalledWith("one", "a/1.flac");
    expect(dialog.getByRole("radio", { name: /FLAC/ })).toBeChecked();
    expect(dialog.getByRole("button", { name: "Download" })).toHaveFocus();

    await userEvent.click(dialog.getByRole("radio", { name: /MP3/ }));
    await userEvent.click(dialog.getByRole("button", { name: "Download" }));
    expect(m.addDownload).toHaveBeenCalledWith({
      extensionId: "one",
      songId: "a/1.flac",
      optionId: "mp3",
      quality: "MP3",
      title: "Dark Star",
      artist: "Ann",
      album: "Live",
      coverUrl: null,
    });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    dialog = await open();
    expect(await dialog.findByRole("radio", { name: /MP3/ })).toBeChecked();
  });

  it("says why there is nothing to choose, and can ask again", async () => {
    m.getDownloadOptions.mockRejectedValueOnce("this recording is gone").mockResolvedValue([]);
    await searchFor("dark");
    const dialog = await open();
    expect(await dialog.findByRole("alert")).toHaveTextContent("this recording is gone");
    expect(dialog.queryByRole("button", { name: "Download" })).toBeNull();
    await userEvent.click(dialog.getByRole("button", { name: "Retry" }));
    expect(await dialog.findByText(/has nothing to download/)).toBeInTheDocument();
    await userEvent.click(dialog.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("stays open when it could not be added", async () => {
    m.getDownloadOptions.mockResolvedValue([option("flac")]);
    m.addDownload.mockRejectedValue("Windows has no Music folder for this user.");
    await searchFor("dark");
    const dialog = await open();
    await userEvent.click(await dialog.findByRole("button", { name: "Download" }));
    expect(await dialog.findByRole("alert")).toHaveTextContent("no Music folder");
    expect(dialog.getByRole("button", { name: "Download" })).toBeEnabled();
  });

  it("lets the user verify before choosing a quality", async () => {
    m.getDownloadOptions.mockResolvedValueOnce(null).mockResolvedValue([option("flac")]);
    m.verifyExtension.mockRejectedValueOnce("nobody finished it").mockResolvedValue(undefined);
    await searchFor("dark");
    const dialog = await open();
    await userEvent.click(await dialog.findByRole("button", { name: "Verify in browser" }));
    expect(await dialog.findByRole("alert")).toHaveTextContent("nobody finished it");
    await userEvent.click(dialog.getByRole("button", { name: "Verify in browser" }));
    expect(await dialog.findByRole("button", { name: "Download" })).toBeEnabled();
    expect(m.verifyExtension).toHaveBeenCalledWith("one");
  });
});

describe("a song from an extension that can only search", () => {
  const extension = (id: string, name: string) => ({
    manifest: { id, name, version: "1.0.0", domains: [], localNetwork: false, settings: [] },
    repoUrl: "https://example.org/registry.json",
    icon: null,
    enabled: true,
  });
  const page = (items: FoundSong[], needsVerification = false) => ({
    items,
    nextPage: null,
    needsVerification,
  });
  const twin: FoundSong = { ...found, id: "twin", durationMs: 62_000 };
  const open = async (...others: Array<[string, string]>) => {
    m.getExtensions.mockResolvedValue({
      repos: [],
      installed: [extension("one", "One"), ...others.map(([id, name]) => extension(id, name))],
    });
    await searchFor("dark");
    await userEvent.click((await results()).getByRole("button", { name: "Download Dark Star" }));
    return within(screen.getByRole("dialog"));
  };

  it("is downloaded from another one the user chooses", async () => {
    m.searchExtension.mockImplementation(async (id) =>
      page(id === "two" ? [{ ...twin, id: "live", title: "Dark Star (Live)" }, twin] : [found]),
    );
    m.getDownloadOptions.mockImplementation(async (id) => (id === "two" ? [option("flac")] : []));
    m.addDownload.mockResolvedValue(1);
    const dialog = await open(["two", "Two"]);
    await userEvent.click(await dialog.findByRole("button", { name: "Choose Two" }));
    expect(m.searchExtension).toHaveBeenLastCalledWith("two", "Dark Star Ann", 1);
    expect(dialog.getByText(/From Two: Dark Star/)).toBeInTheDocument();

    await userEvent.click(dialog.getByRole("button", { name: "Back" }));
    await userEvent.click(dialog.getByRole("button", { name: "Choose Two" }));
    await userEvent.click(await dialog.findByRole("button", { name: "Download" }));
    expect(m.addDownload).toHaveBeenCalledWith(
      expect.objectContaining({ extensionId: "two", songId: "twin", optionId: "flac" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    await becomes([item(1, { extensionId: "two", songId: "twin" })]);
    expect((await results()).getByText("Waiting")).toBeInTheDocument();
  });

  it("leaves out others that can only search, and says when none is left", async () => {
    m.searchExtension.mockImplementation(async (id) => {
      if (id === "three") throw "the server is down";
      return page([id === "two" ? twin : found]);
    });
    m.getDownloadOptions.mockResolvedValue([]);
    const dialog = await open(["two", "Two"], ["three", "Three"]);
    await userEvent.click(await dialog.findByRole("button", { name: "Choose Two" }));
    expect(await dialog.findByText(/^Two has nothing to download/)).toBeVisible();
    expect(dialog.queryByRole("button", { name: "Choose Two" })).toBeNull();
    expect(dialog.getByText(/No other extension was found/)).toBeVisible();
    expect(dialog.getByText("Could not be searched: Three.")).toBeVisible();
  });

  it("lets the user verify, and says what to do without other extensions", async () => {
    let verified = false;
    m.searchExtension.mockImplementation(async (id) =>
      id === "two" ? page(verified ? [twin] : [], !verified) : page([found]),
    );
    m.verifyExtension.mockImplementation(async () => {
      verified = true;
    });
    m.getDownloadOptions.mockResolvedValue([]);
    const dialog = await open(["two", "Two"]);
    await userEvent.click(await dialog.findByRole("button", { name: "Verify Two in browser" }));
    await userEvent.click(await dialog.findByRole("button", { name: "Choose Two" }));
    expect(await dialog.findByText(/install an extension that can download/)).toBeVisible();
  });
});

describe("the download list (issue #50)", () => {
  it("is not there without downloads", async () => {
    await searchFor("dark");
    await results();
    expect(screen.queryByRole("region", { name: "Downloads" })).toBeNull();
  });

  it("follows a song from waiting to the library, also in the results", async () => {
    await searchFor("dark");
    await results();
    const song = { songId: found.id, title: found.title };
    await becomes([item(1, song)]);
    expect((await list()).getByText("Waiting")).toBeInTheDocument();
    expect((await results()).getByText("Waiting")).toBeInTheDocument();

    await becomes([item(1, { ...song, phase: "downloading" })]);
    const bar = async () =>
      (await list()).getByRole("progressbar", { name: "Downloading Dark Star" });
    expect((await list()).getByText("Preparing…")).toBeInTheDocument();
    expect(await bar()).not.toHaveAttribute("aria-valuenow");
    act(() => progressed({ id: 1, received: 12.5 * MB, total: 50 * MB, percent: null }));
    expect(await bar()).toHaveAttribute("aria-valuenow", "25");
    expect((await list()).getByText("12.5 MB of 50.0 MB")).toBeInTheDocument();
    act(() => progressed({ id: 1, received: 13 * MB, total: null, percent: 40 }));
    expect(await bar()).toHaveAttribute("aria-valuenow", "40");
    act(() => progressed({ id: 1, received: 13 * MB, total: null, percent: null }));
    expect(await bar()).not.toHaveAttribute("aria-valuenow");
    expect((await list()).getByText("13.0 MB")).toBeInTheDocument();

    expect(onSaved).not.toHaveBeenCalled();
    await becomes([item(1, { ...song, phase: "saved", trackId: 9 })], [["one", found.id]]);
    expect((await list()).getByText("Saved to your library")).toBeInTheDocument();
    expect((await results()).getByText("In library")).toBeInTheDocument();
    expect(onSaved).toHaveBeenCalledOnce();
    const again = (await results()).getByRole("button", { name: "Download Dark Star again" });
    expect(again).toBeEnabled();

    await becomes([item(1, { ...song, phase: "saved" })]);
    expect((await list()).getByText("Not in your library any more")).toBeInTheDocument();
    expect(onSaved).toHaveBeenCalledOnce();
  });

  it("cancels, tries again, removes, and shows what went wrong", async () => {
    m.getDownloads.mockResolvedValue([
      item(1, { phase: "saved", trackId: 4 }),
      item(2, { phase: "failed", error: "The disk is full." }),
      item(3, { phase: "cancelled" }),
      item(4),
    ]);
    render(<Host />);
    const downloads = await list();
    expect(downloads.getByRole("status")).toHaveTextContent(
      "1 waiting · 1 failed · 1 saved · 1 cancelled",
    );
    expect(onSaved, "saved before Iwaks was started").not.toHaveBeenCalled();
    const titles = downloads.getAllByRole("listitem").map((l) => l.textContent);
    expect(titles.map((t) => t?.slice(0, 6))).toEqual(["Song 4", "Song 2", "Song 3", "Song 1"]);
    expect(downloads.getByText("The disk is full.")).toBeInTheDocument();

    const press = (name: string) => userEvent.click(downloads.getByRole("button", { name }));
    await press("Cancel Song 4");
    expect(m.cancelDownload).toHaveBeenCalledWith(4);
    await press("Try Song 2 again");
    expect(m.retryDownload).toHaveBeenCalledWith(2);
    await press("Remove Song 2 from this list");
    expect(m.dismissDownload.mock.calls).toEqual([[2]]);
    await press("Clear finished");
    expect(m.dismissDownload.mock.calls, "a failure stays until it was seen").toEqual([
      [2],
      [1],
      [3],
    ]);

    m.cancelDownload.mockRejectedValue("database error");
    await press("Cancel Song 4");
    expect(await downloads.findByRole("alert")).toHaveTextContent("database error");
  });

  it("does not bury the results under a long queue", async () => {
    m.getDownloads.mockResolvedValue(Array.from({ length: 9 }, (_, i) => item(i + 1)));
    render(<Host />);
    const downloads = await list();
    expect(downloads.getAllByRole("listitem")).toHaveLength(4);
    await userEvent.click(downloads.getByRole("button", { name: "Show all 9" }));
    expect(downloads.getAllByRole("listitem")).toHaveLength(9);
    await userEvent.click(downloads.getByRole("button", { name: "Show fewer" }));
    expect(downloads.getAllByRole("listitem")).toHaveLength(4);
  });
});
