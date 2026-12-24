import { useEffect, useState } from "react";
import { MagnifyingGlass } from "@phosphor-icons/react";
import { getExtensionCover, getExtensions, playTracks, searchTracks } from "./api";
import { Cover, NoteIcon } from "./Cover";
import { extensionError, formatBadge, formatDuration, friendlyError } from "./format";
import { ScrollArea } from "./scrollMemory";
import type { ExtensionManifest, FoundSong, Track } from "./types";
import type { Search, SourceResults } from "./useSearch";

/** Library songs shown here; the Library itself shows them all. */
const LOCAL = 5;

/** One box for the library and every extension (issue #47). */
export function SearchPage({
  search,
  refreshKey,
  onOpenRepo,
  onOpenLibrary,
}: {
  search: Search;
  /** Changes when the library does. */
  refreshKey: number;
  onOpenRepo: () => void;
  /** Show all library songs that match. */
  onOpenLibrary: (query: string) => void;
}) {
  const { text, submitted, ask } = search;
  const [sources, setSources] = useState<ExtensionManifest[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    getExtensions()
      .then(({ installed }) => {
        if (alive) setSources(installed.filter((e) => e.enabled).map((e) => e.manifest));
      })
      .catch((e: unknown) => {
        if (alive) setError(extensionError(e));
      });
    return () => {
      alive = false;
    };
  }, []);

  // Also when coming back with one more extension switched on.
  useEffect(() => {
    if (submitted && sources) ask(sources.map((s) => s.id));
  }, [submitted, sources, ask]);

  const query = text.trim();
  const waiting = query !== "" && query !== submitted?.text;

  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Search</h1>
        </div>
      </div>
      <form
        className="search search-page"
        role="search"
        onSubmit={(e) => {
          e.preventDefault();
          search.submit();
        }}
      >
        <MagnifyingGlass className="search-ico" size={18} aria-hidden="true" />
        <input
          type="search"
          aria-label="Search your library and extensions"
          placeholder="Song, artist or album"
          spellCheck={false}
          autoFocus
          value={text}
          onChange={(e) => search.setText(e.target.value)}
        />
      </form>
      <p className="search-hint">
        {waiting && sources && sources.length > 0
          ? `Press Enter to search ${names(sources)}.`
          : ""}
      </p>

      <ScrollArea memoryKey="search">
        <LocalResults query={query} refreshKey={refreshKey} onOpenLibrary={onOpenLibrary} />
        {error && (
          <p className="set-error" role="alert">
            {error}
          </p>
        )}
        {sources?.length === 0 && (
          <div className="repo-empty">
            <h2>Only your library is searched</h2>
            <p>To find music elsewhere, install an extension or switch one on.</p>
            <button type="button" className="btn-primary search-to-repo" onClick={onOpenRepo}>
              Open Repo
            </button>
          </div>
        )}
        {submitted &&
          sources?.map((source) => {
            const found = search.results[source.id];
            return (
              found && (
                <SourceSection
                  key={source.id}
                  source={source}
                  query={submitted.text}
                  found={found}
                  onMore={() => search.more(source.id)}
                />
              )
            );
          })}
      </ScrollArea>
    </>
  );
}

function names(sources: ExtensionManifest[]): string {
  return sources.length > 2 ? `${sources.length} extensions` : sources.map((s) => s.name).join(" and ");
}

/** Matches in the library, while typing. */
function LocalResults({
  query,
  refreshKey,
  onOpenLibrary,
}: {
  query: string;
  refreshKey: number;
  onOpenLibrary: (query: string) => void;
}) {
  const [found, setFound] = useState<{ query: string; tracks: Track[] } | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (query === "") return;
    let alive = true;
    const timer = setTimeout(() => {
      searchTracks(query, { genre: null, decade: null }, "artistAlbum")
        .then((tracks) => {
          if (!alive) return;
          setFound({ query, tracks });
          setError(null);
        })
        .catch((e: unknown) => {
          if (alive) setError(friendlyError(e));
        });
    }, 180);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [query, refreshKey]);

  if (query === "" || (!found && !error)) return null;
  const tracks = found?.tracks ?? [];
  return (
    <section className="search-group" aria-label="In your library">
      <div className="shelf-head">
        <h2>In your library</h2>
        {tracks.length > LOCAL && (
          <button type="button" className="btn-ghost" onClick={() => onOpenLibrary(query)}>
            Show all {tracks.length.toLocaleString()}
          </button>
        )}
      </div>
      {error ? (
        <p className="set-error" role="alert">
          {error}
        </p>
      ) : tracks.length === 0 ? (
        <p className="set-note">Nothing here matches “{found?.query}”.</p>
      ) : (
        <ul className="result-list">
          {tracks.slice(0, LOCAL).map((t, i) => (
            <li key={t.id}>
              <button
                type="button"
                className="home-row result-row"
                aria-label={`Play ${t.title}`}
                onClick={() => void playTracks(tracks, i)}
              >
                <Cover track={t} />
                <span className="track-main">
                  <span className="track-title">{t.title}</span>
                  <span className="track-sub">{byLine(t.artist, t.album)}</span>
                </span>
                <span className="track-meta">
                  <span className="track-badge">{formatBadge(t.format)}</span>
                  <span className="track-dur">{formatDuration(t.durationMs)}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function SourceSection({
  source,
  query,
  found,
  onMore,
}: {
  source: ExtensionManifest;
  query: string;
  found: SourceResults;
  onMore: () => void;
}) {
  const { songs, loading, error, nextPage } = found;
  const status = loading
    ? `Searching for “${query}”. This can take up to half a minute.`
    : error
      ? ""
      : songs.length === 0
        ? `Nothing found for “${query}”.`
        : `${songs.length.toLocaleString()} ${songs.length === 1 ? "song" : "songs"} for “${query}”${nextPage === null ? "" : " so far"}`;
  return (
    <section className="search-group" aria-label={source.name}>
      <h2>{source.name}</h2>
      <p className="set-note" role="status">
        {status}
      </p>
      {songs.length > 0 && (
        <ul className="result-list">
          {songs.map((s) => (
            <li key={s.id} className="result-row">
              <FoundCover extension={source.id} url={s.coverUrl} />
              <span className="track-main">
                <span className="track-title" title={s.title}>
                  {s.title}
                </span>
                <span className="track-sub">{byLine(s.artist, s.album)}</span>
                {s.license && <span className="track-sub">{s.license}</span>}
              </span>
              <span className="track-meta">
                {s.qualities.map((q) => (
                  <span className="track-badge" key={q}>
                    {q}
                  </span>
                ))}
                <span className="track-dur">
                  {s.durationMs === null ? "" : formatDuration(s.durationMs)}
                </span>
              </span>
            </li>
          ))}
        </ul>
      )}
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      {!loading && (error || nextPage !== null) && (
        <button type="button" className="btn-ghost search-more" onClick={onMore}>
          {error ? "Retry" : "More results"}
        </button>
      )}
    </section>
  );
}

function byLine(artist: FoundSong["artist"], album: FoundSong["album"]): string {
  return [artist ?? "Unknown artist", album].filter(Boolean).join(" · ");
}

/** Songs of one album share a cover, so each is fetched once per session. */
const covers = new Map<string, Promise<string | null>>();

function FoundCover({ extension, url }: { extension: string; url: string | null }) {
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
