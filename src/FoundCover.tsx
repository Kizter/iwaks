import { useEffect, useRef, useState } from "react";
import { getExtensionCover } from "./api";
import { NoteIcon, shrink } from "./Cover";
import { useNear } from "./useNear";

const MAX_COVERS = 600;
/** Songs of one album share a cover. The least recently used one is first. */
const covers = new Map<string, Promise<string | null>>();

function load(extension: string, url: string): Promise<string | null> {
  const key = `${extension} ${url}`;
  const cover =
    covers.get(key) ??
    getExtensionCover(extension, url)
      .then((full) => full && shrink(full).catch(() => full))
      .catch(() => {
        covers.delete(key); // It may work the next time it is shown.
        return null;
      });
  covers.delete(key);
  covers.set(key, cover);
  if (covers.size > MAX_COVERS) covers.delete(covers.keys().next().value!);
  return cover;
}

/** The cover of something that is not in the library, through its extension. */
export function FoundCover({ extension, url }: { extension: string; url: string | null }) {
  const ref = useRef<HTMLSpanElement>(null);
  const near = useNear(ref);
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    setSrc(null);
    if (!url || !near) return;
    let alive = true;
    void load(extension, url).then((c) => {
      if (alive) setSrc(c);
    });
    return () => {
      alive = false;
    };
  }, [extension, url, near]);
  return (
    <span ref={ref} className="cover" aria-hidden="true">
      {src ? <img className="cover-art" src={src} alt="" /> : <NoteIcon />}
    </span>
  );
}
