import { useEffect, useState } from "react";
import { getExtensionCover } from "./api";
import { NoteIcon } from "./Cover";

/** Songs of one album share a cover, so each is fetched once per session. */
const covers = new Map<string, Promise<string | null>>();

/** The cover of a song that is not in the library, through its extension. */
export function FoundCover({ extension, url }: { extension: string; url: string | null }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    setSrc(null);
    if (!url) return;
    let alive = true;
    const key = `${extension} ${url}`;
    let cover = covers.get(key);
    if (!cover) {
      cover = getExtensionCover(extension, url).catch(() => {
        covers.delete(key); // It may work the next time it is shown.
        return null;
      });
      covers.set(key, cover);
    }
    void cover.then((c) => {
      if (alive) setSrc(c);
    });
    return () => {
      alive = false;
    };
  }, [extension, url]);
  return (
    <span className="cover" aria-hidden="true">
      {src ? <img className="cover-art" src={src} alt="" /> : <NoteIcon />}
    </span>
  );
}
