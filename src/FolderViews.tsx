import { Card, type MenuHandler } from "./Card";
import { Cover } from "./Cover";
import { folderSegments, type Group } from "./grouping";
import { TrackList } from "./TrackList";
import type { Track } from "./types";

/**
 * Breadcrumb for a folder detail: every path segment is clickable and drills
 * back up to that directory; the last segment marks the current folder.
 */
export function FolderCrumb({
  path,
  onNavigate,
}: {
  path: string;
  onNavigate: (dir: string) => void;
}) {
  const segs = folderSegments(path);
  const last = segs.length - 1;
  return (
    <nav className="folder-crumb" aria-label="Folder path">
      <ol>
        {segs.map((s, i) => (
          <li key={`${s.dir}-${i}`}>
            {i > 0 && (
              <span className="crumb-sep" aria-hidden="true">
                ›
              </span>
            )}
            {i === last ? (
              <span className="crumb-current" title={s.dir}>
                {s.part}
              </span>
            ) : (
              <button type="button" title={s.dir} onClick={() => onNavigate(s.dir)}>
                {s.part}
              </button>
            )}
          </li>
        ))}
      </ol>
    </nav>
  );
}

/**
 * Detail of one folder in the browse tree (M4 slice 3): clickable subfolder
 * cards on top, then the folder's own tracks — Poweramp-style drill-down, so
 * a folder plays exactly the files directly inside it.
 */
export function FolderDetail({
  folders,
  tracks,
  scrollKey,
  playingPath,
  noTracksNote,
  onOpen,
  onPlay,
  onAdd,
  onMenu,
}: {
  folders: Group[];
  tracks: Track[];
  scrollKey: string;
  playingPath: string | null;
  noTracksNote: string;
  onOpen: (dir: string) => void;
  onPlay: (index: number) => void;
  onAdd: (t: Track) => void;
  onMenu: MenuHandler;
}) {
  return (
    <>
      {folders.length > 0 && (
        <section className="subfolders" aria-label="Subfolders">
          <h2 className="subfolders-title">Subfolders</h2>
          <div className="group-grid">
            {folders.map((f) => (
              <Card
                key={f.key}
                title={f.label}
                sub={f.sub}
                hint={f.key}
                art={<Cover track={f.tracks[0]} />}
                onOpen={() => onOpen(f.key)}
              />
            ))}
          </div>
        </section>
      )}
      {tracks.length === 0 ? (
        <p className="scan-note">{noTracksNote}</p>
      ) : (
        <TrackList
          key={scrollKey}
          scrollKey={scrollKey}
          tracks={tracks}
          playingPath={playingPath}
          onPlay={onPlay}
          onAdd={onAdd}
          onMenu={onMenu}
        />
      )}
    </>
  );
}
