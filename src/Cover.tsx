import { useEffect, useRef, useState } from "react";
import { MusicNote } from "@phosphor-icons/react";
import { readCover } from "./api";
import type { Track } from "./types";

/** Longest side of a thumbnail: the largest place for one, on a 2× screen. */
const THUMB = 440;
/** About 40 MB; full-size artwork would be gigabytes in a large library. */
const MAX_THUMBS = 1000;
/** Rows that only fly by while scrolling are gone before this, unread. */
const SETTLE_MS = 60;
/** Thumbnail per track path (null = has none), the least recently used first. */
const thumbs = new Map<string, string | null>();

function remember(path: string, thumb: string | null) {
  thumbs.delete(path);
  thumbs.set(path, thumb);
  if (thumbs.size > MAX_THUMBS) thumbs.delete(thumbs.keys().next().value!);
}

/** A smaller copy of a picture, or the picture itself when that is not needed. */
async function shrink(url: string): Promise<string> {
  const image = new Image();
  image.src = url;
  await image.decode();
  const scale = THUMB / Math.max(image.naturalWidth, image.naturalHeight);
  if (scale >= 1) return url;
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  // Read back right away, so it gains nothing from being on the GPU.
  const context = canvas.getContext("2d", { willReadFrequently: true })!;
  context.imageSmoothingQuality = "high";
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/webp", 0.85));
  // A `data:` URL, because the CSP allows no `blob:`.
  return new Promise((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result as string);
    reader.onerror = () => failed(reader.error);
    reader.readAsDataURL(blob!);
  });
}

async function loadThumb(path: string): Promise<string | null> {
  try {
    const url = await readCover(path);
    const thumb = url && (await shrink(url).catch(() => url));
    remember(path, thumb);
    return thumb;
  } catch {
    remember(path, null);
    return null;
  }
}

/** Music-note fallback shown when a track has no embedded cover art. */
export function NoteIcon({ size = 18 }: { size?: number }) {
  return <MusicNote className="cover-note" size={size} aria-hidden="true" />;
}

/**
 * Track artwork: embedded art when present, else a colored note tile. It is
 * read once it is about to scroll into view, as a grid can hold thousands.
 */
export function Cover({
  track,
  size,
  full = false,
}: {
  track: Track;
  size?: number;
  /** In its original size instead of a thumbnail. */
  full?: boolean;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  const [src, setSrc] = useState<string | null>(null);
  const fmt = track.format.toLowerCase();

  useEffect(() => {
    if (typeof IntersectionObserver === "undefined") {
      setNear(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        setNear(true);
        observer.disconnect();
      },
      // Not `rootMargin`, which has no effect inside a scrolling element.
      { scrollMargin: "400px" } as IntersectionObserverInit,
    );
    observer.observe(ref.current!);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!near) return;
    const { path } = track;
    const known = thumbs.get(path);
    if (known !== undefined) remember(path, known);
    // The thumbnail also stands in until the original is there.
    setSrc(known ?? null);
    if (known === null || (known !== undefined && !full)) return;
    let alive = true;
    const timer = setTimeout(() => {
      (full ? readCover(path) : loadThumb(path))
        .then((url) => {
          if (alive) setSrc(url);
        })
        .catch(() => {});
    }, SETTLE_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [near, track.path, full]);

  return (
    <span ref={ref} className={`cover cover-${fmt}`} aria-hidden="true">
      {src ? (
        <img className="cover-art" src={src} alt="" loading="lazy" decoding="async" />
      ) : (
        <NoteIcon size={size} />
      )}
    </span>
  );
}
