import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CaretLeft, ClockCounterClockwise, DownloadSimple } from "@phosphor-icons/react";
import { getPicks, listGenres, playTracks } from "./api";
import { attempt } from "./attempt";
import { Card, Shelf, type MenuHandler } from "./Card";
import { Cover } from "./Cover";
import { useFeed, type FeedState } from "./feeds";
import { FoundCover } from "./FoundCover";
import { FoundList, type FoundActions } from "./FoundList";
import type { ExtensionManifest, FoundCard, Track } from "./types";
import type { Opened, Search } from "./useSearch";

/** Shelves of each extension when all of them are shown. */
const SHELVES = 3;
/** Extensions rarely list their genres, but find playlists for these. */
const GENRES = [
  "Pop",
  "Rock",
  "J-Pop",
  "K-Pop",
  "Indonesian Pop",
  "Hip-Hop",
  "R&B",
  "Anime",
  "Electronic",
  "Lo-fi",
  "Jazz",
  "Classical",
  "Metal",
  "Indie",
  "Acoustic",
  "Soundtrack",
  "Dangdut",
  "City Pop",
];
const MAX_GENRES = 30;

/** What Search shows before anything is typed: ideas to start from. */
export function SearchBrowse({
  search,
  sources,
  refreshKey,
  actionsOf,
  onOpenGenre,
  onMenu,
}: {
  search: Search;
  /** The extensions that are asked. */
  sources: ExtensionManifest[];
  refreshKey: number;
  actionsOf: (source: ExtensionManifest) => FoundActions;
  /** Songs of a genre in the library. */
  onOpenGenre: (genre: string) => void;
  onMenu: MenuHandler;
}) {
  const [recommended, setRecommended] = useState<Track[]>([]);
  const [genres, setGenres] = useState<string[]>([]);
  useEffect(() => {
    let alive = true;
    Promise.all([getPicks(), listGenres()])
      .then(([picks, own]) => {
        if (!alive) return;
        setRecommended(picks.recommended);
        setGenres(own);
      })
      // Only suggestions: the page works without them.
      .catch((e: unknown) => console.error(e));
    return () => {
      alive = false;
    };
  }, [refreshKey]);

  const { trail, setTrail } = search;
  const open = (opened: Opened) => setTrail([...trail, opened]);
  const inside = trail[trail.length - 1];
  const back = () => setTrail(trail.slice(0, -1));
  const source = inside && sources.find((s) => s.id === inside.source);
  const tiles = useMemo(() => {
    const names = new Map<string, string>();
    // Songs can have several in one tag, which extensions would not know.
    const own = genres.flatMap((g) => g.split(/[,;/]/)).map((g) => g.trim());
    for (const name of sources.length > 0 ? [...own.slice(0, 12), ...GENRES] : genres) {
      if (name && !names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
    }
    return [...names.values()].slice(0, MAX_GENRES);
  }, [genres, sources]);

  if (inside?.kind === "category" && sources.length > 0) {
    return (
      <Genre
        key={inside.id}
        name={inside.title}
        sources={sources}
        actionsOf={actionsOf}
        onOpen={open}
        onBack={back}
        onSearch={(text) => search.setText(text)}
      />
    );
  }
  if (inside && source) {
    return (
      <Inside
        key={JSON.stringify(inside)}
        opened={inside}
        source={source}
        actions={actionsOf(source)}
        onOpen={open}
        onBack={back}
        onSearch={(text) => search.setText(text)}
      />
    );
  }
  return (
    <>
      {search.recent.length > 0 && (
        <section className="shelf" aria-label="Recent searches">
          <div className="shelf-head">
            <h2>Recent searches</h2>
            <button type="button" className="btn-ghost" onClick={search.forget}>
              Clear
            </button>
          </div>
          <div className="chips">
            {search.recent.map((text) => (
              <button
                key={text}
                type="button"
                className="chip"
                onClick={() => search.setText(text)}
              >
                <ClockCounterClockwise size={15} aria-hidden="true" />
                {text}
              </button>
            ))}
          </div>
        </section>
      )}
      {recommended.length > 0 && (
        <Shelf title="From your library">
          {recommended.map((t, i) => (
            <Card
              key={t.id}
              title={t.title}
              sub={t.artist ?? "Unknown artist"}
              art={<Cover track={t} />}
              onOpen={() => attempt(() => playTracks(recommended, i))}
              onPlay={() => attempt(() => playTracks(recommended, i))}
              onMenu={(e) => onMenu(t, e)}
            />
          ))}
        </Shelf>
      )}
      {sources.map((s) => (
        <Suggestions
          key={s.id}
          source={s}
          limit={sources.length > 1 ? SHELVES : Infinity}
          actions={actionsOf(s)}
          onOpen={open}
        />
      ))}
      {tiles.length > 0 && (
        <section className="shelf" aria-label="Genres">
          <div className="shelf-head">
            <h2>Browse genres</h2>
          </div>
          <div className="genre-grid">
            {tiles.map((name) => (
              <button
                key={name}
                type="button"
                className="genre-tile"
                onClick={() =>
                  sources.length > 0
                    ? open({
                        source: sources[0].id,
                        kind: "category",
                        id: name,
                        title: name,
                        sub: null,
                        coverUrl: null,
                      })
                    : onOpenGenre(name)
                }
              >
                {name}
              </button>
            ))}
          </div>
        </section>
      )}
    </>
  );
}

const line = (card: FoundCard) => card.artist ?? card.note ?? card.album ?? undefined;

/** Songs are downloaded, everything else is opened. */
function FoundCards({
  cards,
  source,
  actions,
  onOpen,
}: {
  cards: FoundCard[];
  source: ExtensionManifest;
  actions: FoundActions;
  onOpen: (opened: Opened) => void;
}) {
  return cards.map((card) => (
    <Card
      key={`${card.kind} ${card.id}`}
      title={card.title}
      sub={line(card)}
      hint={card.kind === "track" ? `Download ${card.title}` : card.title}
      label={
        card.kind === "track"
          ? ["Download " + card.title, line(card)].filter(Boolean).join(", ")
          : undefined
      }
      mark={card.kind === "track" && <DownloadSimple size={15} weight="bold" aria-hidden="true" />}
      round={card.kind === "artist"}
      art={<FoundCover extension={source.id} url={card.coverUrl} />}
      onOpen={() => {
        if (card.kind === "track") {
          actions.onDownload(card);
          return;
        }
        const { kind, id, title, coverUrl } = card;
        onOpen({ source: source.id, kind, id, title, sub: line(card) ?? null, coverUrl });
      }}
    />
  ));
}

function Suggestions({
  source,
  limit,
  actions,
  onOpen,
}: {
  source: ExtensionManifest;
  limit: number;
  actions: FoundActions;
  onOpen: (opened: Opened) => void;
}) {
  const state = useFeed(source.id);
  const { feed } = state;
  if (state.error || state.verify) {
    return <FeedProblem source={source} what="suggestions" state={state} />;
  }
  if (!feed) {
    return (
      <section className="shelf" aria-busy="true" aria-label={`Suggestions from ${source.name}`}>
        <p className="feed-note">Loading suggestions from {source.name}…</p>
        <div className="shelf-row" aria-hidden="true">
          {Array.from({ length: 6 }, (_, i) => (
            <div key={i} className="card-skeleton" />
          ))}
        </div>
      </section>
    );
  }
  return (
    <>
      {feed.shelves.slice(0, limit).map((shelf, i) => (
        <Shelf key={i} title={shelf.title ?? "For you"} from={source.name}>
          <FoundCards cards={shelf.items} source={source} actions={actions} onOpen={onOpen} />
        </Shelf>
      ))}
      {feed.categories.length > 0 && (
        <Shelf title="Categories" from={source.name}>
          {feed.categories.map(({ name, coverUrl }) => (
            <Card
              key={name}
              title={name}
              art={<FoundCover extension={source.id} url={coverUrl} />}
              onOpen={() =>
                onOpen({
                  source: source.id,
                  kind: "category",
                  id: name,
                  title: name,
                  sub: null,
                  coverUrl,
                })
              }
            />
          ))}
        </Shelf>
      )}
    </>
  );
}

/** Why there is nothing from an extension, and what can be done about it. */
function FeedProblem({
  source,
  what,
  state: { error, verify, retry, onVerify },
}: {
  source: ExtensionManifest;
  what: string;
  state: FeedState;
}) {
  return (
    <p className="feed-note">
      {verify === "waiting"
        ? `Finish the verification for ${source.name} in your browser.`
        : verify
          ? `${source.name} wants to know that you are human before it shows ${what}.`
          : `No ${what} from ${source.name} right now.`}
      <button
        type="button"
        className="btn-ghost"
        title={error ?? undefined}
        onClick={verify ? onVerify : retry}
      >
        {verify === "waiting"
          ? "Open the page again"
          : verify
            ? "Verify in browser"
            : "Try again"}
      </button>
    </p>
  );
}

const KIND_NAMES: Record<Opened["kind"], string> = {
  track: "Song",
  album: "Album",
  playlist: "Playlist",
  artist: "Artist",
  category: "Genre",
};

/** Playlists of one genre, from every extension that is asked. */
function Genre({
  name,
  sources,
  actionsOf,
  onOpen,
  onBack,
  onSearch,
}: {
  name: string;
  sources: ExtensionManifest[];
  actionsOf: (source: ExtensionManifest) => FoundActions;
  onOpen: (opened: Opened) => void;
  onBack: () => void;
  onSearch: (text: string) => void;
}) {
  // Not every extension knows genres, but all of them can search.
  const [empty, setEmpty] = useState<string[]>([]);
  const onEmpty = useCallback((id: string) => setEmpty((ids) => [...ids, id]), []);
  const nothing = sources.every((s) => empty.includes(s.id));
  const search = useRef(() => {});
  search.current = () => {
    onBack();
    onSearch(name);
  };
  useEffect(() => {
    if (nothing) search.current();
  }, [nothing]);
  return (
    <section aria-label={name}>
      <header className="detail-head">
        <button type="button" className="back-btn" aria-label="Back" title="Back" onClick={onBack}>
          <CaretLeft size={15} aria-hidden="true" />
        </button>
        <div className="detail-text">
          <p className="detail-kind">Genre</p>
          <h2 className="detail-title">{name}</h2>
        </div>
        <button type="button" className="btn-ghost" onClick={() => onSearch(name)}>
          Search songs
        </button>
      </header>
      {sources.map((s) => (
        <GenrePlaylists
          key={s.id}
          name={name}
          source={s}
          actions={actionsOf(s)}
          onOpen={onOpen}
          onEmpty={onEmpty}
        />
      ))}
    </section>
  );
}

function GenrePlaylists({
  name,
  source,
  actions,
  onOpen,
  onEmpty,
}: {
  name: string;
  source: ExtensionManifest;
  actions: FoundActions;
  onOpen: (opened: Opened) => void;
  onEmpty: (source: string) => void;
}) {
  const state = useFeed(source.id, "category", name);
  const { feed } = state;
  const none = feed !== null && feed.shelves.every((shelf) => shelf.items.length === 0);
  useEffect(() => {
    if (none) onEmpty(source.id);
  }, [none, onEmpty, source.id]);
  if (state.error || state.verify) {
    return <FeedProblem source={source} what="playlists" state={state} />;
  }
  if (!feed) {
    return (
      <p className="feed-note" role="status">
        Looking for playlists in {source.name}…
      </p>
    );
  }
  const cards = feed.shelves.flatMap((shelf) => shelf.items);
  if (cards.length === 0) {
    return <p className="feed-note">No playlists from {source.name}.</p>;
  }
  return (
    <div className="search-group">
      <h3>{source.name}</h3>
      <div className="group-grid">
        <FoundCards cards={cards} source={source} actions={actions} onOpen={onOpen} />
      </div>
    </div>
  );
}

/** An album, playlist or artist of an extension. */
function Inside({
  opened,
  source,
  actions,
  onOpen,
  onBack,
  onSearch,
}: {
  opened: Opened;
  source: ExtensionManifest;
  actions: FoundActions;
  onOpen: (opened: Opened) => void;
  onBack: () => void;
  onSearch: (text: string) => void;
}) {
  const state = useFeed(source.id, opened.kind, opened.id);
  const { feed, error, retry } = state;
  return (
    <section aria-label={opened.title}>
      <header className="detail-head">
        <button type="button" className="back-btn" aria-label="Back" title="Back" onClick={onBack}>
          <CaretLeft size={15} aria-hidden="true" />
        </button>
        <span className={`card-art${opened.kind === "artist" ? " round" : ""}`}>
          <FoundCover extension={source.id} url={opened.coverUrl} />
        </span>
        <div className="detail-text">
          <p className="detail-kind">
            {KIND_NAMES[opened.kind]} · {source.name}
          </p>
          <h2 className="detail-title">{opened.title}</h2>
          {opened.sub && <p className="detail-sub">{opened.sub}</p>}
        </div>
      </header>
      {state.verify ? (
        <FeedProblem source={source} what="this" state={state} />
      ) : error ? (
        <div className="repo-empty">
          <p className="set-error" role="alert">
            {error}
          </p>
          <button type="button" className="btn-ghost search-more" onClick={retry}>
            Try again
          </button>
        </div>
      ) : !feed ? (
        <p className="set-note" role="status">
          Loading…
        </p>
      ) : feed.shelves.length === 0 ? (
        <div className="repo-empty">
          <p>{source.name} does not say what is in here.</p>
          <button
            type="button"
            className="btn-ghost search-more"
            onClick={() => onSearch(opened.title)}
          >
            Search for “{opened.title}”
          </button>
        </div>
      ) : (
        feed.shelves.map((shelf, i) => {
          const songs = shelf.items.filter((c) => c.kind === "track");
          const others = shelf.items.filter((c) => c.kind !== "track");
          return (
            <div key={i} className="search-group">
              {shelf.title && <h3>{shelf.title}</h3>}
              {songs.length > 0 && <FoundList songs={songs} source={source} actions={actions} />}
              {others.length > 0 && (
                <div className="group-grid">
                  <FoundCards cards={others} source={source} actions={actions} onOpen={onOpen} />
                </div>
              )}
            </div>
          );
        })
      )}
    </section>
  );
}
