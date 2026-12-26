import { describe, expect, it } from "vitest";
import { queryFor, sameSong } from "./sameSong";
import type { FoundSong } from "./types";

const song = (title: string, artist: string | null, seconds: number | null = 200): FoundSong => ({
  id: `${title} ${artist} ${seconds}`,
  title,
  artist,
  album: null,
  durationMs: seconds === null ? null : seconds * 1000,
  coverUrl: null,
  license: null,
  qualities: [],
});

describe("sameSong", () => {
  it.each([
    [song("Around the World", "Daft Punk"), song("Around The World", "daft punk", 203)],
    [song("Déjà Vu (feat. Jay-Z)", "Beyoncé, Jay-Z"), song("Deja Vu", "Beyonce")],
    [song("Heroes - 2017 Remaster", "David Bowie"), song("Heroes (Remastered 2017)", "David Bowie")],
    [song("Cecilia", "Simon & Garfunkel"), song("Cecilia", "Simon and Garfunkel")],
    [song("One", "U2"), song("U2 - One (Official Audio)", "someone's channel")],
    [song("夜に駆ける", "YOASOBI"), song("夜に駆ける", "YOASOBI", null)],
    [song("Song", null), song("Song", "Anyone")],
  ])("finds %o", (wanted, other) => {
    expect(sameSong(wanted, [other])).toBe(other);
  });

  it.each([
    [song("One", "U2"), song("One", "Metallica")],
    [song("One", "U2"), song("One (Live)", "U2")],
    [song("One", "U2"), song("One", "U2", 210)],
    [song("One", "U2"), song("One Love", "U2")],
    [song("夜に駆ける", "YOASOBI"), song("群青", "YOASOBI")],
    [song("Song", null), song("Song", "Anyone", null)],
  ])("does not take %o for another", (wanted, other) => {
    expect(sameSong(wanted, [other])).toBeNull();
  });

  it("takes the closest length", () => {
    const close = song("One", "U2", 201);
    expect(sameSong(song("One", "U2"), [song("One", "U2", null), song("One", "U2", 204), close])).toBe(
      close,
    );
  });

  it("searches for the title and the first artist", () => {
    expect(queryFor(song("Deja Vu (feat. Jay-Z)", "Beyonce, Jay-Z"))).toBe("Deja Vu Beyonce");
    expect(queryFor(song("Song", null))).toBe("Song");
  });
});