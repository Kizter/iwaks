import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { MagnifyingGlass } from "@phosphor-icons/react";
import { getExtensions, playTracks, searchTracks } from "./api";
import { attempt } from "./attempt";
import type { MenuHandler } from "./Card";
import { Cover } from "./Cover";
import { DownloadDialog } from "./DownloadDialog";
import { DownloadList } from "./DownloadList";
import { catchFocus, recoverFocus } from "./focus";
import { byLine, extensionError, formatBadge, formatDuration, friendlyError, songCount } from "./format";
import { FoundList, type FoundActions } from "./FoundList";
import { ScrollArea } from "./scrollMemory";
import { SearchBrowse } from "./SearchBrowse";
import type { ExtensionManifest, FoundSong, Track } from "./types";
import type { Downloads } from "./useDownloads";
import { AUTO, LIBRARY, type Search, type SourceResults } from "./useSearch";

/** Library songs shown here; the Library itself shows them all. */
const LOCAL = 5;
/** Songs of each extension when several are shown. */
const FEW = 6;

/** One box for the library and every extension (issue #47). */
export function SearchPage({
  messages,
  search,
  downloads,
  refreshKey,
  onOpenRepo,
  onOpenLibrary,
  onOpenGenre,
  onMenu,
}: {
  /** Banners shared with the other pages. */
  messages?: ReactNode;
  search: Search;
  downloads: Downloads;
  /** Changes when the library does. */
  refreshKey: number;
  onOpenRepo: () => void;
  /** Show all library songs that match. */
  onOpenLibrary: (query: string) => void;
  onOpenGenre: (genre: string) => void;
  onMenu: MenuHandler;
}) {
  const { text, submitted, ask, remember, chosen } = search;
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

  // One that was switched off or removed meanwhile is no choice any more.
  const active = useMemo(() => {
    if (chosen === LIBRARY) return [];
    const one = sources?.filter((s) => s.id === chosen) ?? [];
    return one.length > 0 ? one : (sources ?? []);
  }, [sources, chosen]);
  const auto = chosen !== LIBRARY && (active.length !== 1 || active[0].id !== chosen);

  // Also when coming back with one more extension switched on.
  useEffect(() => {
    if (submitted) ask(active.map((s) => s.id));
  }, [submitted, active, ask]);

  const query = text.trim();
  const { stateOf } = downloads;
  const actionsOf = useCallback(
    (source: ExtensionManifest): FoundActions => ({
      stateOf: (song) => stateOf(source.id, song.id),
      onDownload: (song) => {
        remember(query);
        setWanted({ source, song });
      },
    }),
    [stateOf, remember, query],
  );
  const choose = (id: string) => {
    search.choose(id);
    search.setTrail([]);
  };

  // Opening or leaving a suggestion, and picking a recent search, replaces what
  // was clicked.
  const input = useRef<HTMLInputElement>(null);
  const blank = query === "";
  useEffect(() => {
    catchFocus(document.querySelector<HTMLElement>(".detail-title") ?? input.current);
  }, [search.trail, search.recent, blank, chosen]);

  // One summary for screen readers, instead of every part speaking for itself.
  const [local, setLocal] = useState<number | null>(null);
  const summary = blank
    ? ""
    : [
        local === null ? "" : `Library: ${songCount(local)}.`,
        ...active.map((s) => {
          const found = submitted && search.results[s.id];
          if (!found) return "";
          const { loading, error: failed, verify, songs: list } = found;
          const state = loading
            ? "searching"
            : verify
              ? "needs verification"
              : failed
                ? "failed"
                : songCount(list.length);
          return `${s.name}: ${state}.`;
        }),
      ]
        .filter(Boolean)
        .join(" ");
  const [spoken, setSpoken] = useState("");
  useEffect(() => {
    const timer = setTimeout(() => setSpoken(summary), 500);
    return () => clearTimeout(timer);
  }, [summary]);

  return (
    <>
      <p className="visually-hidden" role="status">
        {spoken}
      </p>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Search</h1>
        </div>
      </div>
      {messages}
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
          ref={input}
          type="search"
          aria-label="Search your library and extensions"
          placeholder="What do you want to listen to?"
          spellCheck={false}
          autoFocus
          value={text}
          onChange={(e) => search.setText(e.target.value)}
        />
      </form>
      {sources && sources.length > 0 && (
        <div className="chips search-sources" role="group" aria-label="Search with">
          <button
            type="button"
            className={`chip${auto ? " on" : ""}`}
            aria-pressed={auto}
            title="Every extension that is on"
            onClick={() => choose(AUTO)}
          >
            Auto
          </button>
          <button
            type="button"
            className={`chip${chosen === LIBRARY ? " on" : ""}`}
            aria-pressed={chosen === LIBRARY}
            title="Nothing you type leaves this computer"
            onClick={() => choose(LIBRARY)}
          >
            Library
          </button>
          {sources.map((s) => {
            const on = !auto && s.id === chosen;
            return (
              <button
                key={s.id}
                type="button"
                className={`chip${on ? " on" : ""}`}
                aria-pressed={on}
                onClick={() => choose(s.id)}
              >
                {s.name}
              </button>
            );
          })}
        </div>
      )}

      <ScrollArea key={query === "" ? "browse" : "results"} memoryKey="search">
        <DownloadList items={downloads.items} />
        {error && (
          <p className="set-error" role="alert">
            {error}
          </p>
        )}
        {query === "" && sources && (
          <SearchBrowse
            search={search}
            sources={active}
            refreshKey={refreshKey}
            actionsOf={actionsOf}
            onOpenGenre={onOpenGenre}
            onMenu={onMenu}
          />
        )}
        <LocalResults
          query={query}
          refreshKey={refreshKey}
          onOpenLibrary={onOpenLibrary}
          onFound={setLocal}
          onPlay={() => remember(query)}
          onMenu={onMenu}
        />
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
          active.map((source) => {
            const found = search.results[source.id];
            return (
              found && (
                <SourceSection
                  key={source.id}
                  source={source}
                  query={submitted.text}
                  found={found}
                  limit={active.length > 1 ? FEW : Infinity}
                  actions={actionsOf(source)}
                  onAll={() => choose(source.id)}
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

/** Matches in the library, while typing. */
function LocalResults({
  query,
  refreshKey,
  onOpenLibrary,
  onFound,
  onPlay,
  onMenu,
}: {
  query: string;
  refreshKey: number;
  onOpenLibrary: (query: string) => void;
  /** Null when it could not be found out. */
  onFound: (songs: number | null) => void;
  onPlay: () => void;
  onMenu: MenuHandler;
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
          onFound(tracks.length);
          setError(null);
        })
        .catch((e: unknown) => {
          if (!alive) return;
          setError(friendlyError(e));
          onFound(null);
        });
    }, 180);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [query, refreshKey, onFound]);

  useEffect(() => recoverFocus(document.querySelector(".main h1")), [found]);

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
                aria-label={`Play ${t.title}, ${t.artist ?? "Unknown artist"}`}
                onClick={() => {
                  onPlay();
                  void attempt(() => playTracks(tracks, i));
                }}
                onContextMenu={(e) => onMenu(t, e)}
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
  limit,
  actions,
  onAll,
  onMore,
  onVerify,
}: {
  source: ExtensionManifest;
  query: string;
  found: SourceResults;
  limit: number;
  actions: FoundActions;
  /** Show only this extension, with all it found. */
  onAll: () => void;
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
            : `${songCount(songs.length)} for “${query}”${nextPage === null ? "" : " so far"}`;
  return (
    <section className="search-group" aria-label={source.name}>
      <h2>{source.name}</h2>
      <p className="set-note">{status}</p>
      {songs.length > 0 && (
        <FoundList songs={songs.slice(0, limit)} source={source} actions={actions} />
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
      {songs.length > limit && (
        <button type="button" className="btn-ghost search-more" onClick={onAll}>
          Show all from {source.name}
        </button>
      )}
      {loading && songs.length > 0 && (
        <button type="button" className="btn-ghost search-more" aria-disabled="true">
          Loading…
        </button>
      )}
      {!loading && !verify && (error || (nextPage !== null && songs.length <= limit)) && (
        <button type="button" className="btn-ghost search-more" onClick={onMore}>
          {error ? "Retry" : "More results"}
        </button>
      )}
    </section>
  );
}
