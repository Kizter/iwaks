import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import { SearchPage } from "./SearchPage";
import type { ExtensionOverview, FoundCard, FoundSong, SearchAnswer, Track } from "./types";
import { useSearch } from "./useSearch";

vi.mock("./api", async (original) => {
  const real = await original<typeof import("./api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});

const m = vi.mocked(api);
const onOpenRepo = vi.fn();
const onOpenLibrary = vi.fn();
const onOpenGenre = vi.fn();

/** The page, and a button that leaves it and comes back. */
function Host({ shown = true }: { shown?: boolean }) {
  const search = useSearch();
  if (!shown) return null;
  return (
    <SearchPage
      search={search}
      downloads={{ items: [], stateOf: () => null, standIn: () => {} }}
      refreshKey={0}
      onOpenRepo={onOpenRepo}
      onOpenLibrary={onOpenLibrary}
      onOpenGenre={onOpenGenre}
      onMenu={() => {}}
    />
  );
}

const installed = (...ids: string[]): ExtensionOverview => ({
  repos: [],
  installed: ids.map((id) => ({
    manifest: { id, name: id, version: "1.0.0", domains: [], localNetwork: false, settings: [] },
    repoUrl: "https://example.org/registry.json",
    icon: null,
    enabled: id !== "Off",
  })),
});
const song = (title: string, over: Partial<FoundSong> = {}): FoundSong => ({
  id: title,
  title,
  artist: "Ann",
  album: null,
  durationMs: 61_000,
  coverUrl: null,
  license: null,
  qualities: [],
  ...over,
});
const answer = (nextPage: number | null, ...songs: FoundSong[]): SearchAnswer => ({
  items: songs,
  nextPage,
  needsVerification: false,
});
const tracks = Array.from(
  { length: 7 },
  (_, i) => ({ id: i + 1, path: `${i}.flac`, title: `Local ${i}`, artist: "Ann", album: null, format: "flac", durationMs: 1000 }) as Track,
);

/** A promise to settle by hand. */
function later<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((a, b) => {
    resolve = a;
    reject = b;
  });
  return { promise, resolve, reject };
}

const box = () => screen.getByRole("searchbox");
const group = async (name: string) => within(await screen.findByRole("region", { name }));

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  m.getPicks.mockResolvedValue({ quick: [], mixes: [], recommended: [] });
  m.listGenres.mockResolvedValue([]);
  m.browseExtension.mockResolvedValue({ shelves: [], categories: [], needsVerification: false });
  vi.spyOn(console, "error").mockImplementation(() => {});
  m.searchTracks.mockResolvedValue([]);
  m.readCover.mockResolvedValue(null);
  m.getExtensionCover.mockResolvedValue(null);
  m.listenDownloadProgress.mockResolvedValue(() => {});
  m.getExtensions.mockResolvedValue(installed("One", "Two", "Off"));
});

describe("search page (issue #47)", () => {
  it("searches the library and extensions while typing, once typing pauses", async () => {
    m.searchTracks.mockResolvedValue(tracks);
    m.searchExtension.mockResolvedValue(answer(null));
    render(<Host />);
    await userEvent.type(box(), " blue ");
    expect(m.searchExtension).not.toHaveBeenCalled();
    const local = await group("In your library");
    expect(local.getAllByRole("listitem")).toHaveLength(5);

    await userEvent.click(local.getByRole("button", { name: "Play Local 1, Ann" }));
    expect(m.playTracks).toHaveBeenCalledWith(tracks, 1);
    await userEvent.click(local.getByRole("button", { name: "Show all 7" }));
    expect(onOpenLibrary).toHaveBeenCalledWith("blue");

    expect(await screen.findAllByText("Nothing found for “blue”.")).toHaveLength(2);
    expect(m.searchExtension.mock.calls).toEqual([
      ["One", "blue", 1],
      ["Two", "blue", 1],
    ]);
    await userEvent.type(box(), "{Enter}");
    expect(m.searchExtension).toHaveBeenCalledTimes(2);
  });

  it("searches one chosen extension, and remembers the choice", async () => {
    m.searchExtension.mockResolvedValue(answer(null, song("Found")));
    const { unmount } = render(<Host />);
    await userEvent.click(await screen.findByRole("button", { name: "Two" }));
    expect(screen.queryByRole("button", { name: "Off" })).toBeNull();
    await userEvent.type(box(), "x{Enter}");
    await screen.findByText("Found");
    expect(m.searchExtension.mock.calls).toEqual([["Two", "x", 1]]);

    await userEvent.click(screen.getByRole("button", { name: "Auto" }));
    await waitFor(() => expect(m.searchExtension).toHaveBeenCalledTimes(2));
    expect(m.searchExtension.mock.lastCall![0]).toBe("One");

    await userEvent.click(screen.getByRole("button", { name: "Two" }));
    unmount();
    render(<Host />);
    expect(await screen.findByRole("button", { name: "Two" })).toHaveAttribute("aria-pressed", "true");
  });

  it("asks no extension when only the library is chosen", async () => {
    m.searchTracks.mockResolvedValue(tracks);
    localStorage.setItem("iwaks.search-source", JSON.stringify("*library"));
    render(<Host />);
    expect(await screen.findByRole("button", { name: "Library" })).toHaveAttribute("aria-pressed", "true");
    await userEvent.type(box(), "blue{Enter}");
    await group("In your library");
    expect(m.browseExtension).not.toHaveBeenCalled();
    expect(m.searchExtension).not.toHaveBeenCalled();
  });

  it("asks a slow extension for the last thing typed, not for each one", async () => {
    m.getExtensions.mockResolvedValue(installed("One"));
    const slow = later<SearchAnswer>();
    m.searchExtension.mockReturnValue(slow.promise);
    render(<Host />);
    for (const text of ["a", "b", "c", "d"]) {
      await userEvent.clear(box());
      await userEvent.type(box(), `${text}{Enter}`);
    }
    await waitFor(() => expect(m.searchExtension).toHaveBeenCalledTimes(2));
    await act(async () => slow.resolve(answer(null)));
    expect(m.searchExtension.mock.calls.map((c) => c[1])).toEqual(["a", "b", "d"]);
  });

  it("suggests music before anything is typed, and opens what it suggests", async () => {
    m.getExtensions.mockResolvedValue(installed("Feed"));
    const card = (kind: FoundCard["kind"], title: string): FoundCard => ({ ...song(title), kind, note: null });
    m.browseExtension.mockImplementation(async (_, kind) =>
      kind === null
        ? { shelves: [{ title: "New today", items: [card("album", "Big album")] }], categories: [], needsVerification: false }
        : kind === "album"
          ? { shelves: [{ title: null, items: [card("track", "Inside song")] }], categories: [], needsVerification: false }
          : { shelves: [{ title: null, items: [card("playlist", "Pop hits")] }], categories: [], needsVerification: false },
    );
    m.getPicks.mockResolvedValue({ quick: [], mixes: [], recommended: tracks.slice(0, 2) });
    render(<Host />);
    expect(await (await group("From your library")).findByText("Local 0")).toBeInTheDocument();
    await userEvent.click(await (await group("New today, Feed")).findByText("Big album"));
    const album = await group("Big album");
    expect(await album.findByRole("button", { name: "Download Inside song" })).toBeInTheDocument();
    await userEvent.click(album.getByRole("button", { name: "Back" }));

    await userEvent.click((await group("Genres")).getByRole("button", { name: "Pop" }));
    expect(await screen.findByText("Pop hits")).toBeInTheDocument();
    expect(m.browseExtension).toHaveBeenLastCalledWith("Feed", "category", "Pop");
  });

  it("goes on without suggestions that fail, and can ask again", async () => {
    m.getExtensions.mockResolvedValue(installed("Broken"));
    m.browseExtension.mockRejectedValueOnce("offline");
    render(<Host />);
    expect(await screen.findByText(/No suggestions from Broken/)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    m.browseExtension.mockResolvedValueOnce({
      shelves: [{ title: "Back again", items: [{ ...song("S"), kind: "track", note: null }] }],
      categories: [],
      needsVerification: false,
    });
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await group("Back again, Broken");
  });

  it("searches for a genre no extension has playlists for", async () => {
    m.getExtensions.mockResolvedValue(installed("Plain"));
    render(<Host />);
    await userEvent.click(await screen.findByRole("button", { name: "Jazz" }));
    await waitFor(() => expect(box()).toHaveValue("Jazz"));
    await userEvent.clear(box());
    expect(await screen.findByRole("button", { name: "Jazz" })).toBeInTheDocument();
  });

  it("offers to verify for suggestions, and asks again afterwards", async () => {
    m.getExtensions.mockResolvedValue(installed("Guarded"));
    const empty = { shelves: [], categories: [] };
    m.browseExtension.mockResolvedValueOnce({ ...empty, needsVerification: true });
    m.browseExtension.mockResolvedValueOnce({
      ...empty,
      shelves: [{ title: "Open now", items: [{ ...song("S"), kind: "track", note: null }] }],
      needsVerification: false,
    });
    m.verifyExtension.mockResolvedValue(undefined);
    render(<Host />);
    await userEvent.click(await screen.findByRole("button", { name: "Verify in browser" }));
    expect(m.verifyExtension).toHaveBeenCalledWith("Guarded");
    await group("Open now, Guarded");
  });

  it("keeps searches that were meant, and forgets them on request", async () => {
    m.searchExtension.mockResolvedValue(answer(null));
    render(<Host />);
    await userEvent.type(box(), "ado{Enter}");
    await userEvent.clear(box());
    const recent = await group("Recent searches");
    await userEvent.click(recent.getByRole("button", { name: "ado" }));
    expect(box()).toHaveValue("ado");
    await userEvent.clear(box());
    await userEvent.click((await group("Recent searches")).getByRole("button", { name: "Clear" }));
    expect(screen.queryByRole("region", { name: "Recent searches" })).toBeNull();
  });

  it("points to Repo without extensions, and still searches the library", async () => {
    m.getExtensions.mockResolvedValue(installed("Off"));
    render(<Host />);
    await userEvent.click(await screen.findByRole("button", { name: "Open Repo" }));
    expect(onOpenRepo).toHaveBeenCalled();
    await userEvent.type(box(), "x{Enter}");
    expect(await (await group("In your library")).findByText("Nothing here matches “x”.")).toBeInTheDocument();
    expect(m.searchExtension).not.toHaveBeenCalled();
  });

  it("shows each extension as soon as it answers, and keeps errors apart", async () => {
    const slow = later<SearchAnswer>();
    const good = song("Found", { album: "Red", license: "CC0", qualities: ["FLAC 24-bit"], coverUrl: "https://a.org/c.jpg" });
    m.searchExtension.mockImplementation((id) =>
      id === "One" ? slow.promise : Promise.resolve(answer(null, good)),
    );
    m.getExtensionCover.mockResolvedValue("data:image/png;base64,AAAA");
    render(<Host />);
    await userEvent.type(box(), "a{Enter}");
    const two = await group("Two");
    expect(await two.findByText("Found")).toBeInTheDocument();
    for (const text of ["Ann · Red", "CC0", "FLAC 24-bit", "1:01", "1 song for “a”"]) {
      expect(two.getByText(text)).toBeInTheDocument();
    }
    await waitFor(() => expect(document.querySelector("img.cover-art")).toHaveAttribute("src", "data:image/png;base64,AAAA"));
    const one = await group("One");
    expect(one.getByText(/^Searching for “a”/)).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByText("Library: 0 songs. One: searching. Two: 1 song.")).toHaveAttribute(
        "role",
        "status",
      ),
    );

    await act(async () => slow.reject("The extension took too long to answer."));
    expect(one.getByRole("alert")).toHaveTextContent("took too long");
    expect(two.queryByRole("alert")).toBeNull();

    m.searchExtension.mockResolvedValue(answer(null, song("Second try")));
    await userEvent.click(one.getByRole("button", { name: "Retry" }));
    expect(await one.findByText("Second try")).toBeInTheDocument();
    expect(one.queryByRole("alert")).toBeNull();
    expect(m.searchExtension).toHaveBeenCalledTimes(3);
  });

  it("drops the answer to an older search", async () => {
    m.getExtensions.mockResolvedValue(installed("One"));
    const old = later<SearchAnswer>();
    m.searchExtension.mockReturnValueOnce(old.promise);
    render(<Host />);
    await screen.findByRole("searchbox");
    await userEvent.type(box(), "old{Enter}");
    await waitFor(() => expect(m.searchExtension).toHaveBeenCalledTimes(1));
    m.searchExtension.mockResolvedValueOnce(answer(null, song("New song")));
    await userEvent.clear(box());
    await userEvent.type(box(), "new{Enter}");
    expect(await screen.findByText("New song")).toBeInTheDocument();
    await act(async () => old.resolve(answer(2, song("Old song"))));
    expect(screen.queryByText("Old song")).toBeNull();
    expect(screen.getByText("New song")).toBeInTheDocument();
  });

  it("adds more pages, and a failed page keeps what was there", async () => {
    m.getExtensions.mockResolvedValue(installed("One"));
    m.searchExtension.mockResolvedValueOnce(answer(2, song("A"), song("A")));
    render(<Host />);
    await userEvent.type(box(), "x{Enter}");
    const one = await group("One");
    expect(await one.findByText("1 song for “x” so far")).toBeInTheDocument();

    m.searchExtension.mockRejectedValueOnce("no luck");
    await userEvent.click(one.getByRole("button", { name: "More results" }));
    expect(await one.findByRole("alert")).toHaveTextContent("no luck");
    expect(one.getByText("A")).toBeInTheDocument();

    m.searchExtension.mockResolvedValueOnce(answer(null, song("A"), song("B")));
    await userEvent.click(one.getByRole("button", { name: "Retry" }));
    expect(await one.findByText("2 songs for “x”")).toBeInTheDocument();
    expect(m.searchExtension.mock.calls.map((c) => c[2])).toEqual([1, 2, 2]);
    expect(one.queryByRole("button", { name: /More|Retry/ })).toBeNull();
  });

  it("lets the user verify in the browser, then searches", async () => {
    m.getExtensions.mockResolvedValue(installed("One"));
    m.searchExtension.mockResolvedValueOnce({ ...answer(null), needsVerification: true });
    m.verifyExtension.mockRejectedValueOnce("nobody finished it");
    render(<Host />);
    await userEvent.type(box(), "x{Enter}");
    const one = await group("One");
    await userEvent.click(await one.findByRole("button", { name: "Verify in browser" }));
    expect(await one.findByRole("alert")).toHaveTextContent("nobody finished it");

    const browser = later<void>();
    m.verifyExtension.mockReturnValueOnce(browser.promise);
    m.searchExtension.mockResolvedValueOnce(answer(null, song("A")));
    await userEvent.click(one.getByRole("button", { name: "Verify in browser" }));
    expect(one.getByText(/^Finish the verification in your browser/)).toBeInTheDocument();
    expect(one.queryByRole("alert")).toBeNull();
    await act(async () => browser.resolve());
    expect(await one.findByText("A")).toBeInTheDocument();
    expect(one.queryByRole("button", { name: /Verify|Open the page/ })).toBeNull();
    expect(m.verifyExtension).toHaveBeenCalledWith("One");
  });

  it("keeps the results while another menu is open", async () => {
    m.searchExtension.mockResolvedValue(answer(null, song("Kept")));
    m.getExtensions.mockResolvedValue(installed("One"));
    const { rerender } = render(<Host />);
    await userEvent.type(box(), "x{Enter}");
    await screen.findByText("Kept");
    rerender(<Host shown={false} />);
    expect(screen.queryByText("Kept")).toBeNull();

    m.getExtensions.mockResolvedValue(installed("One", "Two"));
    rerender(<Host />);
    expect(await (await group("One")).findByText("Kept")).toBeInTheDocument();
    expect(box()).toHaveValue("x");
    // Only the one that was added meanwhile is asked.
    await waitFor(() => expect(m.searchExtension.mock.calls.map((c) => c[0])).toEqual(["One", "Two"]));
  });
});
