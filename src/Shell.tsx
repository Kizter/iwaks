import { useCallback, useState, useSyncExternalStore, type ReactNode } from "react";
import {
  GearSix,
  House,
  MagnifyingGlass,
  Plus,
  PuzzlePiece,
  VinylRecord,
  type Icon,
} from "@phosphor-icons/react";
import iwaksMark from "./assets/iwaks-mark.png";
import { retryOutput, setSoundMode } from "./api";
import { playFailure } from "./format";
import { NowPanel } from "./NowPanel";
import PlayerBar from "./PlayerBar";
import { PlaylistArt } from "./PlaylistArt";
import type { Playlist, PlayerState, Track } from "./types";
import { isFlag, useStored } from "./useStored";
import type { MenuId, View } from "./views";

interface MenuItem {
  id: MenuId;
  label: string;
  icon: Icon;
}

const MAIN_MENU: MenuItem[] = [
  { id: "home", label: "Home", icon: House },
  { id: "search", label: "Search", icon: MagnifyingGlass },
  { id: "library", label: "Library", icon: VinylRecord },
  { id: "repo", label: "Repo", icon: PuzzlePiece },
];

/** Pinned to the bottom of the sidebar. */
const FOOT_MENU: MenuItem[] = [{ id: "settings", label: "Settings", icon: GearSix }];

/** Narrower windows start without the panel on the right. */
const ROOM_FOR_PANEL = 1040;
/** Below these the sidebar only shows icons, without and with that panel. */
const SLIM = 960;
const SLIM_WITH_PANEL = 1040;

const onResize = (changed: () => void) => {
  window.addEventListener("resize", changed);
  return () => window.removeEventListener("resize", changed);
};

function Menu({
  items,
  label,
  className,
  active,
  slim,
  downloading = 0,
  onNavigate,
}: {
  items: MenuItem[];
  label: string;
  className: string;
  active: MenuId;
  /** Only the icons are shown. */
  slim: boolean;
  downloading?: number;
  onNavigate: (menu: MenuId) => void;
}) {
  return (
    <nav className={className} aria-label={label}>
      {items.map((item) => {
        const on = active === item.id;
        const count = item.id === "search" ? downloading : 0;
        return (
          <button
            key={item.id}
            type="button"
            className={`nav-item${on ? " active" : ""}`}
            aria-current={on ? "page" : undefined}
            aria-label={
              count > 0
                ? `${item.label}, ${count} ${count === 1 ? "download" : "downloads"} in progress`
                : undefined
            }
            title={slim ? item.label : undefined}
            onClick={() => onNavigate(item.id)}
          >
            <item.icon
              className="nav-ico"
              size={20}
              weight={on ? "fill" : "regular"}
              aria-hidden="true"
            />
            <span>{item.label}</span>
            {count > 0 && <span className="nav-count">{count}</span>}
          </button>
        );
      })}
    </nav>
  );
}

/** Sidebar, Now playing and player bar around whatever the main area shows. */
export function Shell({
  children,
  playerState,
  view,
  menu,
  playlists,
  downloading,
  onNavigate,
  onOpen,
  onNewPlaylist,
  nowPlaying,
  onToggleNowPlaying,
  onEditTrack,
  onQueueSaved,
}: {
  children: ReactNode;
  playerState: PlayerState | null;
  view: View;
  menu: MenuId;
  playlists: Playlist[];
  /** Songs in the download queue. */
  downloading: number;
  onNavigate: (menu: MenuId) => void;
  onOpen: (view: View) => void;
  onNewPlaylist: () => void;
  nowPlaying: boolean;
  onToggleNowPlaying: () => void;
  onEditTrack: (track: Track) => void;
  onQueueSaved: () => void;
}) {
  // Playback can fail on any page, so it is reported around all of them.
  const failure = playerState?.failure ? playFailure(playerState.failure) : null;
  const [dismissed, setDismissed] = useState<string | null>(null);
  if (failure === null && dismissed !== null) setDismissed(null);

  const [panel, setPanel] = useStored(
    "iwaks.now-panel",
    window.innerWidth >= ROOM_FOR_PANEL,
    isFlag,
  );
  const hidePanel = useCallback(() => {
    setPanel(false);
    document.querySelector<HTMLElement>("[aria-label='Now playing panel']")?.focus();
  }, [setPanel]);
  // The full view shows the same, only larger.
  const panelShown = panel && !nowPlaying;
  const slim = useSyncExternalStore(
    onResize,
    () => window.innerWidth < (panelShown ? SLIM_WITH_PANEL : SLIM),
  );
  const queue = playerState
    ? `${playerState.index}|${playerState.listLen}|${playerState.shuffle}|${playerState.queueVersion}`
    : "";
  return (
    <div className={`app${panelShown ? " with-now" : ""}${slim ? " slim" : ""}`}>
      <aside className="sidebar">
        <div className="brand-row">
          <img className="brand-mark" src={iwaksMark} alt="" />
          <span className="brand-name">Iwaks</span>
        </div>
        <Menu
          items={MAIN_MENU}
          label="Main"
          className="nav"
          active={menu}
          slim={slim}
          downloading={downloading}
          onNavigate={onNavigate}
        />
        <section className="side-lists" aria-label="Your playlists">
          <div className="side-head">
            <h2>Playlists</h2>
            <button
              type="button"
              className="icon-btn"
              aria-label="Create a playlist"
              title="Create a playlist"
              onClick={onNewPlaylist}
            >
              <Plus size={16} aria-hidden="true" />
            </button>
          </div>
          <div className="side-scroll">
            {playlists.map((p) => {
              const on = !nowPlaying && view.kind === "playlist" && view.id === p.id;
              return (
                <button
                  key={p.id}
                  type="button"
                  className={`side-item${on ? " active" : ""}`}
                  aria-current={on ? "page" : undefined}
                  title={p.name}
                  onClick={() => onOpen({ kind: "playlist", id: p.id })}
                >
                  <PlaylistArt playlist={p} size={16} />
                  <span className="side-name">{p.name}</span>
                  <span className="side-count">{p.trackCount.toLocaleString()}</span>
                </button>
              );
            })}
            {playlists.length === 0 && <p className="side-empty">Your playlists show up here.</p>}
          </div>
        </section>
        <Menu
          items={FOOT_MENU}
          label="Application"
          className="nav nav-foot"
          active={menu}
          slim={slim}
          onNavigate={onNavigate}
        />
      </aside>
      <main className="main">
        {failure && failure !== dismissed && (
          <div className="banner error" role="alert">
            <span>{failure}</span>
            {playerState?.failure?.output && (
              <>
                <button className="btn-ghost" onClick={() => void retryOutput().catch(console.error)}>
                  Try again
                </button>
                {playerState.soundMode === "original" && (
                  <button
                    className="btn-ghost"
                    onClick={() => void setSoundMode("adjusted", playerState.audioDevice).catch(console.error)}
                  >
                    Use Adjusted
                  </button>
                )}
              </>
            )}
            <button className="btn-ghost" onClick={() => setDismissed(failure)}>
              Dismiss
            </button>
          </div>
        )}
        {children}
      </main>
      {panelShown && (
        <NowPanel
          track={playerState?.current ?? null}
          queue={queue}
          onExpand={onToggleNowPlaying}
          onEdit={onEditTrack}
          onClose={hidePanel}
        />
      )}
      <PlayerBar
        state={playerState}
        nowPlaying={nowPlaying}
        onToggleNowPlaying={onToggleNowPlaying}
        onQueueSaved={onQueueSaved}
        nowPanel={panelShown}
        onToggleNowPanel={() => {
          if (nowPlaying) onToggleNowPlaying();
          setPanel(!panelShown);
        }}
      />
    </div>
  );
}
