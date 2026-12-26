import type { FoundSong } from "./types";

/** Services measure the silence at the end differently. */
const CLOSE_MS = 5000;

const plain = (value: string) =>
  value
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^\p{L}\p{M}\p{N}]+/gu, " ")
    .trim();

/**
 * The title without what services add to it for the same recording. A live
 * version, a remix or an edit is another recording, so those words stay.
 */
const titleOf = (title: string) => {
  const bare = title
    .replace(/\s*[([](?:feat|ft|featuring|from|official|explicit)\b[^)\]]*[)\]]/gi, "")
    .replace(/\s*[([](?:\d{4}\s+)?(?:digital\s+)?remaster(?:ed)?(?:\s+\d{4})?[)\]]/gi, "")
    .replace(/\s+-\s+(?:\d{4}\s+)?(?:digital\s+)?remaster(?:ed)?(?:\s+\d{4})?\s*$/i, "")
    .replace(/\s+(?:feat|ft)\.\s.*$/i, "");
  // A title of nothing but symbols is compared as it is.
  return plain(bare) || title.trim();
};

const artistsOf = (artist: string | null) =>
  (artist ?? "")
    .split(/[,;&]|\s(?:and|x|feat\.?|ft\.?|featuring)\s/i)
    .map(plain)
    .filter(Boolean);

/** What to search for to find this song again. */
export function queryFor({ title, artist }: FoundSong): string {
  const bare = title.replace(/\s*[([](?:feat|ft|featuring)\b[^)\]]*[)\]]/gi, "");
  return [bare, artist?.split(/[,;]/)[0].trim()].filter(Boolean).join(" ");
}

/** The song in `found` that is the same recording, or `null`. */
export function sameSong(wanted: FoundSong, found: FoundSong[]): FoundSong | null {
  const title = titleOf(wanted.title);
  const artists = artistsOf(wanted.artist);
  const apart = (song: FoundSong) =>
    wanted.durationMs === null || song.durationMs === null
      ? null
      : Math.abs(wanted.durationMs - song.durationMs);

  const same = found.filter((song) => {
    const difference = apart(song);
    if (difference !== null && difference > CLOSE_MS) return false;
    const other = titleOf(song.title);
    // Uploads are often called "Artist - Title".
    if (artists.some((a) => other === `${a} ${title}`)) return true;
    if (other !== title) return false;
    // Without an artist to compare, the length has to tell.
    if (artists.length === 0) return difference !== null;
    return artistsOf(song.artist).some((a) => artists.includes(a));
  });
  const rank = (song: FoundSong) => apart(song) ?? CLOSE_MS + 1;
  return same.sort((a, b) => rank(a) - rank(b))[0] ?? null;
}