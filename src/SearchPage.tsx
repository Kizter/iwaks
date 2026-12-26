import { useEffect, useState } from "react";
import { DownloadSimple, MagnifyingGlass } from "@phosphor-icons/react";
import { getExtensions, playTracks, searchTracks } from "./api";
import { Cover } from "./Cover";
import { DownloadDialog } from "./DownloadDialog";
import { DownloadList } from "./DownloadList";
import { FoundCover } from "./FoundCover";
import { byLine, extensionError, formatBadge, formatDuration, friendlyError } from "./format";
import { ScrollArea } from "./scrollMemory";
import type { DownloadPhase, ExtensionManifest, FoundSong, Track } from "./types";
import type { Downloads } from "./useDownloads";
import type { Search, SourceResults } from "./useSearch";

/** Library songs shown here; the Library itself shows them all. */
const LOCAL = 5;

/** One box for the library and every extension (issue #47). */
export function SearchPage({
  search,
  downloads,
  refreshKey,
  onOpenRepo,
  onOpenLibrary,
}: {
  search: Search;
  downloads: Downloads;
  /** Changes when the library does. */
  refreshKey: number;
  onOpenRepo: () => void;
  /** Show all library songs that match. */
  onOpenLibrary: (query: string) => void;
}) {
  const { text, submitted, ask } = search;
  const [sources, setSources] = useState<ExtensionManifest[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  // The song whose quality is being chosen.
  const [wanted, setWanted] = useState<{ source: ExtensionManifest; song: FoundSong } | null>(null);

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
        <DownloadList items={downloads.items} />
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
                  stateOf={(song) => downloads.stateOf(source.id, song.id)}
                  onDownload={(song) => setWanted({ source, song })}
                  onMore={() => search.more(source.id)}
                  onVerify={() => search.verify(source.id)}
                />
              )
            );
          })}
      </ScrollArea>
      {wanted && (
        <DownloadDialog
          source={wanted.source}
          song={wanted.song}
          others={(sources ?? []).filter((s) => s.id !== wanted.source.id)}
          onStandIn={(source, song) =>
            downloads.standIn([wanted.source.id, wanted.song.id], [source.id, song.id])
          }
          onClose={() => setWanted(null)}
        />
      )}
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
  stateOf,
  onDownload,
  onMore,
  onVerify,
}: {
  source: ExtensionManifest;
  query: string;
  found: SourceResults;
  stateOf: (song: FoundSong) => DownloadPhase | null;
  onDownload: (song: FoundSong) => void;
  onMore: () => void;
  onVerify: () => void;
}) {
  const { songs, loading, error, nextPage, verify } = found;
  const status = loading
    ? `Searching for “${query}”. This can take up to half a minute.`
    : verify === "waiting"
      ? "Finish the verification in your browser. The search then goes on by itself."
      : verify === "needed"
        ? `${source.name} wants to know that you are human before it can be searched.`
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
            <li key={s.id} className="result-row found-row">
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
              <DownloadState song={s} state={stateOf(s)} onDownload={() => onDownload(s)} />
            </li>
          ))}
        </ul>
      )}
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      {verify && (
        <button type="button" className="btn-ghost search-more" onClick={onVerify}>
          {verify === "waiting" ? "Open the page again" : "Verify in browser"}
        </button>
      )}
      {!loading && !verify && (error || nextPage !== null) && (
        <button type="button" className="btn-ghost search-more" onClick={onMore}>
          {error ? "Retry" : "More results"}
        </button>
      )}
    </section>
  );
}

/** The button, or where the song stands. A saved one can be had in another quality. */
function DownloadState({
  song,
  state,
  onDownload,
}: {
  song: FoundSong;
  state: DownloadPhase | null;
  onDownload: () => void;
}) {
  if (state === null) {
    return (
      <span className="found-action">
        <button
          type="button"
          className="btn-ghost"
          aria-label={`Download ${song.title}`}
          onClick={onDownload}
        >
          Download
        </button>
      </span>
    );
  }
  if (state === "saved") {
    return (
      <span className="found-action">
        <span className="found-state">In library</span>
        <button
          type="button"
          className="icon-btn"
          title="Download again"
          aria-label={`Download ${song.title} again`}
          onClick={onDownload}
        >
          <DownloadSimple size={17} aria-hidden="true" />
        </button>
      </span>
    );
  }
  return (
    <span className="found-action">
      <span className="found-state">{state === "queued" ? "Waiting" : "Downloading"}</span>
    </span>
  );
}
