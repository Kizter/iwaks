import type { PlayFailure } from "./types";

/** Format milliseconds as `m:ss` (0 → "0:00"). */
export function formatDuration(ms: number): string {
  // `Number.isFinite` first: `Math.max(0, NaN)` is NaN, which used to reach the
  // template as the literal text "NaN:NaN" whenever a track's length was not
  // known yet.
  const total = Number.isFinite(ms) ? Math.max(0, Math.floor(ms / 1000)) : 0;
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** "12 songs · 48 min", for an album or playlist. */
export const songCount = (n: number) => `${n.toLocaleString()} ${n === 1 ? "song" : "songs"}`;

export function songsAndLength(tracks: ReadonlyArray<{ durationMs: number }>): string {
  const songs = songCount(tracks.length);
  const minutes = Math.round(tracks.reduce((sum, t) => sum + (t.durationMs || 0), 0) / 60_000);
  if (minutes < 1) return songs;
  const hours = Math.floor(minutes / 60);
  return `${songs} · ${hours > 0 ? `${hours} hr ` : ""}${minutes % 60} min`;
}

/** Short human summary of a finished scan, e.g. "4 added · 1 updated". */
export function scanSummary(p: {
  added: number;
  updated: number;
  removed: number;
  errors: number;
}): string {
  const parts: string[] = [];
  if (p.added > 0) parts.push(`${p.added} added`);
  if (p.updated > 0) parts.push(`${p.updated} updated`);
  if (p.removed > 0) parts.push(`${p.removed} removed`);
  if (parts.length === 0) parts.push("up to date");
  if (p.errors > 0) parts.push(`${p.errors} skipped (unreadable)`);
  return parts.join(" · ");
}

/**
 * Format label for the small cover placeholder, e.g. "FLAC", "DSF".
 *
 * `.m4a` is a container that can hold either AAC (lossy) or ALAC (lossless),
 * so the scanner reports the detected codec (`aac` / `alac`); an undetected
 * container shows the neutral "M4A" rather than claiming lossless.
 */
export function formatBadge(format: string): string {
  const map: Record<string, string> = {
    alac: "ALAC",
    m4a: "M4A",
    aiff: "AIFF",
    aif: "AIFF",
    oga: "OGG",
    wav: "WAV",
    mp3: "MP3",
    flac: "FLAC",
    opus: "OPUS",
    ogg: "OGG",
    wv: "WV",
    wma: "WMA",
    dsf: "DSF",
    dff: "DFF",
    aac: "AAC",
  };
  return map[format.toLowerCase()] ?? format.toUpperCase();
}

/**
 * Technical readout for the Now Playing hero, e.g. "FLAC · 192 kHz · 24 bit".
 *
 * The sample rate and bit depth are what make a lossless file "hi-res", and
 * they are scanned per track — this is the place that finally shows them. A
 * missing rate or depth is simply omitted rather than guessed; DSD rates read
 * in MHz, where "2822.4 kHz" would be noise (issue #10).
 */
export function formatTech(track: {
  format: string;
  sampleRate: number | null;
  bitDepth: number | null;
}): string {
  const parts: string[] = [formatBadge(track.format)];
  if (track.sampleRate != null && Number.isFinite(track.sampleRate)) {
    parts.push(formatRate(track.sampleRate));
  }
  if (track.bitDepth != null && Number.isFinite(track.bitDepth)) {
    parts.push(`${track.bitDepth} bit`);
  }
  return parts.join(" · ");
}

/** A sample rate in hertz, e.g. "44.1 kHz". */
export function formatRate(rate: number): string {
  return rate >= 1_000_000
    ? `${trimOne(rate / 1_000_000)} MHz`
    : `${trimOne(rate / 1_000)} kHz`;
}

/** A file size the way Windows counts, e.g. "58.2 MB". */
export function formatBytes(bytes: number): string {
  const mb = bytes / 1024 ** 2;
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  return `${mb.toFixed(1)} MB`;
}

/** "Artist · Album", for a song that may miss either. */
export function byLine(artist: string | null, album: string | null): string {
  return [artist ?? "Unknown artist", album].filter(Boolean).join(" · ");
}

/** One decimal, no trailing `.0`: 44.1 stays, 48 does not become 48.0. */
function trimOne(value: number): string {
  return Number(value.toFixed(1)).toString();
}

/**
 * Map a raw backend error to user-facing copy. Known classes get a friendly
 * sentence; anything else falls back to a generic one. The untrimmed detail
 * goes to the console for debugging — never to a banner.
 */
export function friendlyError(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e);
  console.error(e);
  // Says where the user's file is, and is written for them already.
  if (raw.includes("The original is safe in") || raw.includes("the Recycle Bin")) return raw;
  const s = raw.toLowerCase();
  if (s.includes("already exists")) return "That name is already taken.";
  if (s.includes("libmpv") || s.includes("playback is unavailable")) {
    return "Playback is unavailable right now. Try restarting Iwaks.";
  }
  if (s.includes("database") || s.includes("sqlite") || s.includes("query returned")) {
    return "Iwaks couldn't read its library database. Try again in a moment.";
  }
  if (s.includes("permission denied") || s.includes("access is denied") || s.includes("os error 5")) {
    return "Permission denied while accessing that file.";
  }
  if (s.includes("no such file") || s.includes("not found") || s.includes("os error 2")) {
    return "That file couldn't be found — it may have been moved or deleted.";
  }
  if (s.includes("unsupported") || s.includes("unrecognized format")) {
    return "That file format isn't supported.";
  }
  if (s.includes("m3u") || s.includes("playlist")) {
    return "Iwaks couldn't read that playlist file.";
  }
  return "Something went wrong. Please try again.";
}

/**
 * The reason a repo or extension command failed. The backend writes these for
 * the user already, so they are shown as they are.
 */
export function extensionError(e: unknown): string {
  return typeof e === "string" ? e : friendlyError(e);
}

/** Why playback skipped or stopped. */
export function playFailure({ title, count, output }: PlayFailure): string {
  if (output) {
    return "Iwaks couldn't open the audio output. It may be unplugged, or in use by another app. Playback waits where it was.";
  }
  return count === 1
    ? `Couldn't play “${title}”. The file may be missing or damaged.`
    : `Couldn't play ${count} songs, the last one “${title}”. The files may be missing or damaged.`;
}

/** A repo's address the way people know it: `github.com/me/music`. */
export function repoLabel(url: string): string {
  const { host, pathname } = new URL(url);
  if (host !== "raw.githubusercontent.com") return host + pathname;
  const [owner, repo] = pathname.split("/").filter(Boolean);
  return `github.com/${owner}/${repo}`;
}
