import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { ListBullets, Pause, Play } from "@phosphor-icons/react";
import {
  getRecentlyAdded,
  getRecentlyPlayed,
  listenHistory,
  playerTogglePlay,
  playTracks,
} from "./api";
import { Cover } from "./Cover";
import { OnboardingState } from "./EmptyStates";
import { formatTech, friendlyError } from "./format";
import { groupKeyOf } from "./grouping";
import { ScrollArea } from "./scrollMemory";
import type { Playlist, PlayerState, Track } from "./types";
import type { View } from "./views";

/** The last played track, and the ones before it. */
const PLAYED = 6;
/** Tracks to look through for new albums; one album can fill many of them. */
const ADDED = 200;
const SHELF = 12;

interface HomeData {
  played: Track[];
  added: Track[];
}

/** Start page: last played, recently added, playlists (issue #38). */
export function Home({
  playerState,
  playlists,
  refreshKey,
  scanning,
  messages,
  onScan,
  onOpen,
}: {
  playerState: PlayerState | null;
  playlists: Playlist[];
  /** Changes when the library does. */
  refreshKey: number;
  scanning: boolean;
  /** Scan progress and banners, shared with the Library page. */
  messages: ReactNode;
  onScan: () => void;
  onOpen: (view: View) => void;
}) {
  const [data, setData] = useState<HomeData | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [played, added] = await Promise.all([
        getRecentlyPlayed(PLAYED),
        getRecentlyAdded(ADDED),
      ]);
      setData({ played, added });
      setError(null);
    } catch (e) {
      setError(friendlyError(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, refreshKey]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listenHistory(() => void load())
      .then((u) => {
        if (disposed) u();
        else unlisten = u;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [load]);

  // One card per album, in the order its newest track was added.
  const albums = useMemo(() => {
    const byAlbum = new Map<string, Track>();
    for (const t of data?.added ?? []) {
      const key = groupKeyOf(t, "album");
      if (!byAlbum.has(key)) byAlbum.set(key, t);
    }
    return [...byAlbum].slice(0, SHELF);
  }, [data]);

  const played = data?.played ?? [];
  const isPlaying = (t: Track) =>
    playerState?.current?.path === t.path && !playerState.paused && !playerState.stopped;
  const play = (index: number) => {
    const current = playerState && !playerState.stopped && playerState.current;
    // Already loaded: carry on where it is instead of starting over.
    if (current && current.path === played[index].path) void playerTogglePlay();
    else void playTracks(played, index);
  };
  const last = played[0];

  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Home</h1>
        </div>
      </div>
      {messages}
      {error ? (
        <div className="error-state">
          <h2>Couldn't load your music</h2>
          <p>{error}</p>
          <button className="btn-primary" onClick={() => void load()}>
            Try again
          </button>
        </div>
      ) : data === null ? null : data.added.length === 0 ? (
        <OnboardingState scanning={scanning} onScan={onScan} />
      ) : (
        <ScrollArea memoryKey="home">
          {last && (
            <section className="home-played" aria-label="Last played">
              <div className="home-last">
                <Cover track={last} size={40} />
                <div className="home-last-text">
                  <p className="home-label">Last played</p>
                  <h2>{last.title}</h2>
                  <p className="home-sub">
                    {last.artist ?? "Unknown artist"}
                    {last.album ? ` · ${last.album}` : ""}
                  </p>
                  <p className="home-sub">{formatTech(last)}</p>
                  <button type="button" className="btn-primary home-play" onClick={() => play(0)}>
                    {isPlaying(last) ? (
                      <Pause size={16} weight="fill" aria-hidden="true" />
                    ) : (
                      <Play size={16} weight="fill" aria-hidden="true" />
                    )}
                    {isPlaying(last) ? "Pause" : "Play"}
                  </button>
                </div>
              </div>
              {played.length > 1 && (
                <div className="home-earlier">
                  <h3>Before that</h3>
                  <ul>
                    {played.slice(1).map((t, i) => (
                      <li key={t.id}>
                        <button
                          type="button"
                          className="home-row"
                          aria-label={`Play ${t.title}`}
                          onClick={() => play(i + 1)}
                        >
                          <Cover track={t} />
                          <span className="track-main">
                            <span className="track-title">{t.title}</span>
                            <span className="track-sub">{t.artist ?? "Unknown artist"}</span>
                          </span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </section>
          )}

          <Shelf title="Recently added" onAll={() => onOpen({ kind: "albums" })} all="All albums">
            {albums.map(([key, t]) => (
              <button
                key={key}
                type="button"
                className="group-card"
                title={key}
                onClick={() => onOpen({ kind: "album", key })}
              >
                <Cover track={t} />
                <span className="group-name">{key}</span>
                <span className="group-sub">{t.albumArtist ?? t.artist ?? "Unknown artist"}</span>
              </button>
            ))}
          </Shelf>

          {playlists.length > 0 && (
            <Shelf title="Playlists" onAll={() => onOpen({ kind: "playlists" })} all="All playlists">
              {playlists.slice(0, SHELF).map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className="group-card"
                  onClick={() => onOpen({ kind: "playlist", id: p.id })}
                >
                  <span className="playlist-art" aria-hidden="true">
                    <ListBullets size={30} />
                  </span>
                  <span className="group-name">{p.name}</span>
                  <span className="group-sub">
                    {p.trackCount.toLocaleString()} {p.trackCount === 1 ? "song" : "songs"}
                  </span>
                </button>
              ))}
            </Shelf>
          )}
        </ScrollArea>
      )}
    </>
  );
}

/** One titled row of cards that scrolls sideways when it does not fit. */
function Shelf({
  title,
  all,
  onAll,
  children,
}: {
  title: string;
  all: string;
  onAll: () => void;
  children: ReactNode;
}) {
  return (
    <section className="shelf" aria-label={title}>
      <div className="shelf-head">
        <h2>{title}</h2>
        <button type="button" className="btn-ghost" onClick={onAll}>
          {all}
        </button>
      </div>
      <div className="shelf-row">{children}</div>
    </section>
  );
}
