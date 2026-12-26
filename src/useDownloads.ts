import { useCallback, useEffect, useRef, useState } from "react";
import { getDownloadedSongs, getDownloads, listenDownloads } from "./api";
import type { DownloadItem, DownloadPhase } from "./types";

export interface Downloads {
  /** Oldest first. */
  items: DownloadItem[];
  /** Where a found song stands: on its way, in the library, or neither. */
  stateOf: (extensionId: string, songId: string) => DownloadPhase | null;
  /** A found song is downloaded from another extension; its state is that one's. */
  standIn: (wanted: SongKey, from: SongKey) => void;
}

/** Extension id and song id. */
export type SongKey = [extensionId: string, songId: string];

export const isActive = ({ phase }: DownloadItem) =>
  phase === "queued" || phase === "downloading" || phase === "checking";

const key = (extensionId: string, songId: string) => `${extensionId} ${songId}`;

/**
 * The download queue (issue #50). It lives above the pages, so that the sidebar
 * can count, and the library can grow, whatever page is open. How far each one
 * is changes many times a second and is left to the list that shows it.
 */
export function useDownloads(onSaved: () => void): Downloads {
  const [items, setItems] = useState<DownloadItem[]>([]);
  const [known, setKnown] = useState<ReadonlySet<string>>(new Set());
  const [standIns, setStandIns] = useState<ReadonlyMap<string, SongKey>>(new Map());
  const saved = useRef<number | null>(null);
  const latest = useRef(0);

  const load = useCallback(async () => {
    const mine = ++latest.current;
    const [list, songs] = await Promise.all([getDownloads(), getDownloadedSongs()]);
    if (mine !== latest.current) return; // A newer answer is on its way.
    setItems(list);
    setKnown(new Set(songs.map(([extension, song]) => key(extension, song))));
    const newest = Math.max(0, ...list.map((i) => i.trackId ?? 0));
    if (saved.current !== null && newest > saved.current) onSaved();
    saved.current = Math.max(newest, saved.current ?? 0);
  }, [onSaved]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const reload = () => {
      if (!disposed) load().catch((e: unknown) => console.error(e));
    };
    void listenDownloads(reload).then((u) => {
      if (disposed) u();
      else unlisten = u;
      // Only now, so that no change falls between the two.
      reload();
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [load]);

  const stateOf = useCallback(
    (extensionId: string, songId: string) => {
      const [extension, song] = standIns.get(key(extensionId, songId)) ?? [extensionId, songId];
      const active = items.find(
        (i) => isActive(i) && i.extensionId === extension && i.songId === song,
      );
      return active?.phase ?? (known.has(key(extension, song)) ? "saved" : null);
    },
    [items, known, standIns],
  );

  const standIn = useCallback((wanted: SongKey, from: SongKey) => {
    setStandIns((all) => new Map(all).set(key(...wanted), from));
  }, []);

  return { items, stateOf, standIn };
}
