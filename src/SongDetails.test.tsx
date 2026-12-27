import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SongDetails } from "./SongDetails";
import type { Track } from "./types";

const api = vi.hoisted(() => ({ getSongDetails: vi.fn() }));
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

const onEdit = vi.fn();
const facts = () =>
  Object.fromEntries(
    Array.from(document.querySelectorAll("dl div"), (row) => [
      row.querySelector("dt")!.textContent,
      row.querySelector("dd")!.textContent,
    ]),
  );

beforeEach(() => {
  vi.clearAllMocks();
  api.getSongDetails.mockResolvedValue({ composer: "Greg Kurstin", releaseDate: "2015-10-23" });
});

describe("SongDetails", () => {
  it("shows what the file says", async () => {
    render(<SongDetails track={track} onEdit={onEdit} />);
    await screen.findByText("Greg Kurstin");
    expect(facts()).toEqual({
      Title: "Hello",
      Artist: "Adele",
      Album: "25",
      "Release date": "2015-10-23",
      Genre: "Pop",
      Composer: "Greg Kurstin",
      Format: "FLAC",
      Bitrate: "1800 kbps",
      "Sample rate": "96 kHz",
      "Bit depth": "24 bit",
      Size: "58.2 MB",
      Location: "C:\\Music\\a.flac",
    });
  });

  it("leaves out what is not known", async () => {
    api.getSongDetails.mockResolvedValue({ composer: null, releaseDate: null });
    const bare = { ...track, artist: null, album: null, genre: null, year: null, bitDepth: null };
    render(<SongDetails track={bare} onEdit={onEdit} />);
    await waitFor(() => expect(api.getSongDetails).toHaveBeenCalled());
    expect(Object.keys(facts())).toEqual([
      "Title",
      "Format",
      "Bitrate",
      "Sample rate",
      "Size",
      "Location",
    ]);
    expect(document.body.textContent).not.toContain("Unknown");
  });

  it("still shows the rest when the file cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    api.getSongDetails.mockRejectedValue("unreadable file");
    render(<SongDetails track={track} onEdit={onEdit} />);
    await screen.findByText("Composer and release date could not be read.");
    expect(facts()).toMatchObject({ Title: "Hello", "Release date": "2015" });
  });

  it("opens the tag editor for this song", async () => {
    render(<SongDetails track={track} onEdit={onEdit} />);
    await userEvent.click(screen.getByText("Song details"));
    await userEvent.click(screen.getByRole("button", { name: "Edit tags" }));
    expect(onEdit).toHaveBeenCalledWith(track);
  });

  it("ignores a late answer for the song before", async () => {
    let late!: (d: unknown) => void;
    api.getSongDetails.mockReturnValueOnce(new Promise((done) => (late = done)));
    const { rerender } = render(<SongDetails track={track} onEdit={onEdit} />);
    api.getSongDetails.mockResolvedValue({ composer: "New", releaseDate: null });
    rerender(<SongDetails track={{ ...track, path: "b.flac" }} onEdit={onEdit} />);
    await screen.findByText("New");
    late({ composer: "Old", releaseDate: null });
    await Promise.resolve();
    expect(screen.queryByText("Old")).toBeNull();
  });
});
