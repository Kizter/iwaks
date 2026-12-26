import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Pause, Play } from "@phosphor-icons/react";
import {
  getPicks,
  getRecentlyAdded,
  getRecentlyPlayed,
  listenHistory,
  playerTogglePlay,
  playTracks,
} from "./api";
import { attempt, playPlaylist } from "./attempt";
import { Card, Mosaic, Shelf, type MenuHandler } from "./Card";
import { Cover } from "./Cover";
import { OnboardingState } from "./EmptyStates";
import { recoverFocus } from "./focus";
import { friendlyError, songCount } from "./format";
import { groupKeyOf } from "./grouping";
import { PlaylistArt } from "./PlaylistArt";
import { ScrollArea } from "./scrollMemory";
import type { Mix, Picks, Playlist, PlayerState, Track } from "./types";
import type { View } from "./views";

const PLAYED = 12;
/** Tracks to look through for new albums; one album can fill many of them. */
const ADDED = 200;
const SHELF = 12;

interface HomeData extends Picks {
  played: Track[];
  added: Track[];
}

const byArtist = (t: Track) => t.artist ?? "Unknown artist";

/** Who is in a mix, apart from the one it is named after. */
function mixLine({ name, tracks }: Mix): string {
  const artists = new Map<string, string>();
  for (const t of tracks) {
    const first = t.artist?.split(/[,;]/)[0].trim();
    if (first && first.toLowerCase() !== name.toLowerCase())
      artists.set(first.toLowerCase(), first);
  }
  const names = [...artists.values()].slice(0, 3);
  return names.length > 0 ? `With ${names.join(", ")}` : songCount(tracks.length);
}

/** Start page: quick play, mixes, recommendations, what is new (issue #38). */
export function Home({
  playerState,
  playlists,
  refreshKey,
  scanning,
  messages,
  onScan,
  onOpen,
  onMenu,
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
  onMenu: MenuHandler;
}) {
  const [data, setData] = useState<HomeData | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loads = useRef(0);
  const load = useCallback(async () => {
    const mine = ++loads.current;
    try {
      const [picks, played, added] = await Promise.all([
        getPicks(),
        getRecentlyPlayed(PLAYED),
        getRecentlyAdded(ADDED),
      ]);
      if (mine !== loads.current) return;
      setData({ ...picks, played, added });
      setError(null);
    } catch (e) {
      if (mine === loads.current) setError(friendlyError(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, refreshKey]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    // Only this row: a song must not vanish from the one it was started from.
    const played = async () => {
      try {
        const latest = await getRecentlyPlayed(PLAYED);
        setData((d) => d && { ...d, played: latest });
      } catch (e) {
        console.error(e);
      }
    };
    listenHistory(() => void played())
      .then((u) => {
        if (disposed) u();
        else unlisten = u;
      })
      .catch((e: unknown) => console.error(e));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => recoverFocus(document.querySelector(".main h1")), [data]);

  // One card per album, or song without one, in the order its newest track was added.
  const albums = useMemo(() => {
    const byAlbum = new Map<string, Track[]>();
    for (const t of data?.added ?? []) {
      const key = t.album ? groupKeyOf(t, "album").toLowerCase() : t.path;
      byAlbum.set(key, [...(byAlbum.get(key) ?? []), t]);
    }
    return [...byAlbum.values()].slice(0, SHELF);
  }, [data]);

  const loaded = playerState && !playerState.stopped ? playerState.current : null;
  const isPlaying = (t: Track) => loaded?.path === t.path && !playerState!.paused;
  const play = (tracks: Track[], index: number) => {
    // Already loaded: carry on where it is instead of starting over.
    void attempt(() =>
      loaded?.path === tracks[index].path ? playerTogglePlay() : playTracks(tracks, index),
    );
  };
  const songs = (tracks: Track[]) =>
    tracks.map((t, i) => (
      <Card
        key={t.id}
        title={t.title}
        sub={byArtist(t)}
        art={<Cover track={t} />}
        playing={isPlaying(t)}
        onOpen={() => play(tracks, i)}
        onPlay={() => play(tracks, i)}
        onMenu={(e) => onMenu(t, e)}
      />
    ));

  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Home</h1>
        </div>
      </div>
      {messages}
      {error && !data ? (
        <ScrollArea memoryKey="home">
          <div className="error-state">
            <h2>Couldn't load your music</h2>
            <p>{error}</p>
            <button className="btn-primary" onClick={() => void load()}>
              Try again
            </button>
          </div>
        </ScrollArea>
      ) : data === null ? (
        <div className="shelf-row home-wait" aria-hidden="true">
          {Array.from({ length: 6 }, (_, i) => (
            <div key={i} className="card-skeleton" />
          ))}
        </div>
      ) : data.added.length === 0 ? (
        <ScrollArea memoryKey="home">
          <OnboardingState scanning={scanning} onScan={onScan} />
        </ScrollArea>
      ) : (
        <ScrollArea memoryKey="home">
          <section className="quick" aria-label="Quick play">
            <h2>Quick play</h2>
            <div className="quick-grid">
              {data.quick.map((t, i) => (
                <button
                  key={t.id}
                  type="button"
                  className={`quick-tile${isPlaying(t) ? " is-playing" : ""}`}
                  aria-label={`${isPlaying(t) ? "Pause" : "Play"} ${t.title}`}
                  onClick={() => play(data.quick, i)}
                  onContextMenu={(e) => onMenu(t, e)}
                >
                  <Cover track={t} />
                  <span className="track-main">
                    <span className="quick-title">{t.title}</span>
                    <span className="track-sub">{byArtist(t)}</span>
                  </span>
                  <span className="quick-play" aria-hidden="true">
                    {isPlaying(t) ? (
                      <Pause size={16} weight="fill" />
                    ) : (
                      <Play size={16} weight="fill" />
                    )}
                  </span>
                </button>
              ))}
            </div>
          </section>

          {data.mixes.length > 0 && (
            <Shelf title="Mixes for you">
              {data.mixes.map((mix) => (
                <Card
                  key={mix.name}
                  title={`${mix.name} mix`}
                  sub={mixLine(mix)}
                  art={<Mosaic tracks={mix.tracks} />}
                  onOpen={() => onOpen({ kind: "mix", name: mix.name, tracks: mix.tracks })}
                  onPlay={() => attempt(() => playTracks(mix.tracks, 0))}
                />
              ))}
            </Shelf>
          )}

          {data.recommended.length > 0 && (
            <Shelf title="Recommended for you">{songs(data.recommended)}</Shelf>
          )}

          <Shelf title="Recently added" onAll={() => onOpen({ kind: "albums" })} all="All albums">
            {albums.map((tracks) => {
              if (!tracks[0].album) return songs(tracks);
              const key = groupKeyOf(tracks[0], "album");
              return (
                <Card
                  key={key}
                  title={key}
                  sub={tracks[0].albumArtist ?? byArtist(tracks[0])}
                  art={<Cover track={tracks[0]} />}
                  onOpen={() => onOpen({ kind: "album", key })}
                />
              );
            })}
          </Shelf>

          {data.played.length > 0 && <Shelf title="Recently played">{songs(data.played)}</Shelf>}

          {playlists.length > 0 && (
            <Shelf
              title="Playlists"
              onAll={() => onOpen({ kind: "playlists" })}
              all="All playlists"
            >
              {playlists.slice(0, SHELF).map((p) => (
                <Card
                  key={p.id}
                  title={p.name}
                  sub={songCount(p.trackCount)}
                  art={<PlaylistArt playlist={p} />}
                  onOpen={() => onOpen({ kind: "playlist", id: p.id })}
                  onPlay={p.trackCount > 0 ? () => playPlaylist(p.id) : undefined}
                />
              ))}
            </Shelf>
          )}
        </ScrollArea>
      )}
    </>
  );
}
