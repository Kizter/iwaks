import { ListBullets } from "@phosphor-icons/react";
import { Cover } from "./Cover";
import type { Playlist } from "./types";

/** The cover of a playlist's first song. */
export function PlaylistArt({ playlist, size = 30 }: { playlist: Playlist; size?: number }) {
  if (playlist.coverPath) return <Cover track={{ path: playlist.coverPath, format: "" }} />;
  return (
    <span className="playlist-art" aria-hidden="true">
      <ListBullets size={size} />
    </span>
  );
}
