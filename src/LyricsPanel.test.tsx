import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { LyricsPanel } from "./LyricsPanel";
import type { LyricsHit, LyricsReply, Track } from "./types";

const api = vi.hoisted(() => ({
  getLyrics: vi.fn(),
  setOnlineLyrics: vi.fn(),
  searchLyrics: vi.fn(),
  pickLyrics: vi.fn(),
  whenOnScreen: vi.fn(),
}));
vi.mock("./api", () => api);

const track: Track = {
  id: 1,
  path: "C:\\Music\\a.flac",
  title: "Hello",
  artist: "Adele",
  album: "25",
  albumArtist: null,
  genre: "Pop",
  year: 2015,
  trackNo: 1,
  discNo: 1,
  durationMs: 295_000,
  sampleRate: 96_000,
  bitDepth: 24,
  bitrate: 1_800,
  format: "flac",
  fileSize: 61_027_123,
  modifiedAt: 1,
};

const found = (text: string, source: "file" | "saved" | "online"): LyricsReply => ({
  online: true,
  tagged: true,
  kind: "found",
  source,
  lyrics: { timed: [{ time: 1, text }], plain: null },
});
const hit: LyricsHit = {
  id: 7,
  title: "Hello",
  artist: "Adele",
  album: "25",
  duration: 295,
  instrumental: false,
  synced: "[00:01.00]x",
  plain: null,
};
const show = () => render(<LyricsPanel track={track} position={2} />);

beforeEach(() => {
  vi.resetAllMocks();
  api.whenOnScreen.mockImplementation((run: () => void) => (run(), () => {}));
  Element.prototype.scrollTo = vi.fn();
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
});

describe("LyricsPanel", () => {
  it.each([
    ["off", false, /sends the title, artist and length to LRCLIB/, "Turn on online lyrics"],
    ["notFound", true, "No lyrics found for this song.", "Search by hand"],
    ["needsTags", true, /has no title or artist tag/, "Search by hand"],
    ["tooLong", true, "This is too long to look up automatically.", "Search by hand"],
    ["instrumental", true, "This song is instrumental.", "Search by hand"],
    ["offline", true, "LRCLIB could not be reached.", "Try again"],
    ["fileError", true, "The lyrics in this file could not be read.", "Search by hand"],
    ["fileError", false, "The lyrics in this file could not be read.", "Turn on online lyrics"],
  ])("explains %s (online: %s)", async (kind, online, text, action) => {
    api.getLyrics.mockResolvedValue({ kind, online });
    show();
    expect(screen.getByRole("status").textContent).toBe("Looking for lyrics…");
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([action]);
  });

  it("shows where lyrics are from, unless they are the user's own", async () => {
    api.getLyrics.mockResolvedValue(found("Mine", "file"));
    const { unmount } = show();
    await screen.findByText("Mine");
    expect(screen.queryByText("Lyrics from LRCLIB")).toBeNull();
    unmount();
    api.getLyrics.mockResolvedValue(found("Theirs", "saved"));
    show();
    await screen.findByText("Lyrics from LRCLIB");
    expect(screen.getByRole("button", { name: "Wrong lyrics?" })).toBeTruthy();
  });

  it("turns online lyrics on and looks again", async () => {
    api.getLyrics.mockResolvedValueOnce({ kind: "off", online: false });
    api.getLyrics.mockResolvedValue(found("Found", "online"));
    api.setOnlineLyrics.mockResolvedValue(undefined);
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Turn on online lyrics" }));
    expect(api.setOnlineLyrics).toHaveBeenCalledWith(true);
    expect(await screen.findByText("Found")).toBeTruthy();
  });

  it("waits as long as LRCLIB asks", async () => {
    vi.useFakeTimers();
    try {
      api.getLyrics.mockResolvedValue({ kind: "busy", online: true, seconds: 7 });
      show();
      await act(() => vi.advanceTimersByTimeAsync(0));
      const again = screen.getByRole<HTMLButtonElement>("button", { name: "Try again" });
      expect(screen.getByText("LRCLIB is busy. Try again in 7 seconds.")).toBeTruthy();
      expect(again.disabled).toBe(true);
      await act(() => vi.advanceTimersByTimeAsync(7000));
      expect(again.disabled).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not stay on loading when the call fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    api.getLyrics.mockRejectedValue("boom");
    show();
    expect(await screen.findByText("The lyrics could not be loaded.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Try again" })).toBeTruthy();
  });

  it("ignores a late answer for the song before", async () => {
    let late!: (r: LyricsReply) => void;
    api.getLyrics.mockReturnValueOnce(new Promise((done) => (late = done)));
    const { rerender } = show();
    api.getLyrics.mockResolvedValue(found("New song", "online"));
    rerender(<LyricsPanel track={{ ...track, path: "b.flac" }} position={2} />);
    await screen.findByText("New song");
    await act(async () => late(found("Old song", "online")));
    expect(screen.queryByText("Old song")).toBeNull();
  });

  it("searches only on request, and shows the pick at once", async () => {
    api.getLyrics.mockResolvedValue({ kind: "notFound", online: true, tagged: true });
    api.searchLyrics.mockResolvedValue([hit, { ...hit, id: 8, synced: null, plain: "x" }]);
    api.pickLyrics.mockResolvedValue(found("Picked", "saved"));
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Search by hand" }));
    const box = screen.getByRole<HTMLInputElement>("textbox", { name: "Title and artist" });
    expect(box.value).toBe("Hello Adele");
    expect(api.searchLyrics).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(api.searchLyrics).toHaveBeenCalledWith("Hello Adele");
    const synced = await screen.findByRole("button", { name: /Synced/ });
    expect(screen.getByRole("button", { name: /Text only/ })).toBeTruthy();
    expect(synced.textContent).toContain("Adele · 25");
    expect(synced.textContent).toContain("4:55");
    await userEvent.click(synced);
    expect(api.pickLyrics).toHaveBeenCalledWith(track.path, hit);
    expect(await screen.findByText("Picked")).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("does not suggest the file name of an untagged song", async () => {
    api.getLyrics.mockResolvedValue({ kind: "needsTags", online: true, tagged: false });
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Search by hand" }));
    expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("");
  });

  it("does not suggest it after a pick or an unreadable file either", async () => {
    api.getLyrics.mockResolvedValue({ ...found("Picked", "saved"), tagged: false });
    const { unmount } = show();
    await userEvent.click(await screen.findByRole("button", { name: "Wrong lyrics?" }));
    expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("");
    expect(document.querySelector("dialog")!.textContent).not.toContain("Hello");
    unmount();
    api.getLyrics.mockResolvedValue({ kind: "fileError", online: true, tagged: false });
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Search by hand" }));
    expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("");
  });

  it("keeps the search open for its song when the next one starts", async () => {
    api.getLyrics.mockResolvedValue({ kind: "notFound", online: true, tagged: true });
    api.searchLyrics.mockResolvedValue([hit]);
    let picked!: (r: LyricsReply) => void;
    api.pickLyrics.mockReturnValue(new Promise((done) => (picked = done)));
    const { rerender } = show();
    await userEvent.click(await screen.findByRole("button", { name: "Search by hand" }));
    api.getLyrics.mockResolvedValue(found("Next song", "online"));
    rerender(<LyricsPanel track={{ ...track, path: "b.flac", title: "Next" }} position={2} />);
    await screen.findByText("Next song");
    expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("Hello Adele");
    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    await userEvent.click(await screen.findByRole("button", { name: /Synced/ }));
    expect(api.pickLyrics).toHaveBeenCalledWith(track.path, hit);
    await act(async () => picked(found("For the old song", "saved")));
    expect(screen.queryByText("For the old song")).toBeNull();
    expect(screen.getByText("Next song")).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("looks nothing up while the window is minimized", async () => {
    let restored!: () => void;
    const stop = vi.fn();
    api.whenOnScreen.mockImplementation((run: () => void) => ((restored = run), stop));
    api.getLyrics.mockResolvedValue(found("Later", "online"));
    const { unmount } = show();
    await act(async () => {});
    expect(api.getLyrics).not.toHaveBeenCalled();
    act(() => restored());
    expect(await screen.findByText("Later")).toBeTruthy();
    expect(api.getLyrics).toHaveBeenCalledOnce();
    unmount();
    expect(stop).toHaveBeenCalled();
  });

  it("says why a search failed, and when it found nothing", async () => {
    api.getLyrics.mockResolvedValue({ kind: "notFound", online: true, tagged: true });
    api.searchLyrics.mockRejectedValueOnce("LRCLIB could not be reached.");
    api.searchLyrics.mockResolvedValue([]);
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Search by hand" }));
    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    expect((await screen.findByRole("alert")).textContent).toBe("LRCLIB could not be reached.");
    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    await waitFor(() => expect(screen.getByText(/Nothing found/)).toBeTruthy());
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
