import { useState, type ReactNode } from "react";
import {
  GearSix,
  House,
  MagnifyingGlass,
  PuzzlePiece,
  VinylRecord,
  type Icon,
} from "@phosphor-icons/react";
import iwaksMark from "./assets/iwaks-mark.png";
import { playFailure } from "./format";
import PlayerBar from "./PlayerBar";
import type { PlayerState } from "./types";
import type { MenuId } from "./views";

interface MenuItem {
  id: MenuId;
  label: string;
  icon: Icon;
}

const MAIN_MENU: MenuItem[] = [
  { id: "home", label: "Home", icon: House },
  { id: "library", label: "Library", icon: VinylRecord },
  { id: "repo", label: "Repo", icon: PuzzlePiece },
  { id: "search", label: "Search", icon: MagnifyingGlass },
];

/** Pinned to the bottom of the sidebar. */
const FOOT_MENU: MenuItem[] = [{ id: "settings", label: "Settings", icon: GearSix }];

function Menu({
  items,
  label,
  className,
  active,
  downloading = 0,
  onNavigate,
}: {
  items: MenuItem[];
  label: string;
  className: string;
  active: MenuId;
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
            onClick={() => onNavigate(item.id)}
          >
            <item.icon
              className="nav-ico"
              size={18}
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

/** Sidebar and player bar around whatever the main area shows. */
export function Shell({
  children,
  playerState,
  menu,
  downloading,
  onNavigate,
  nowPlaying,
  onToggleNowPlaying,
  onQueueSaved,
}: {
  children: ReactNode;
  playerState: PlayerState | null;
  menu: MenuId;
  /** Songs in the download queue. */
  downloading: number;
  onNavigate: (menu: MenuId) => void;
  nowPlaying: boolean;
  onToggleNowPlaying: () => void;
  onQueueSaved: () => void;
}) {
  // Playback can fail on any page, so it is reported around all of them.
  const failure = playerState?.failure ? playFailure(playerState.failure) : null;
  const [dismissed, setDismissed] = useState<string | null>(null);
  if (failure === null && dismissed !== null) setDismissed(null);
  return (
    <main className="app">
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
          downloading={downloading}
          onNavigate={onNavigate}
        />
        <Menu
          items={FOOT_MENU}
          label="Application"
          className="nav nav-foot"
          active={menu}
          onNavigate={onNavigate}
        />
      </aside>
      <section className="main" aria-label="Content">
        {failure && failure !== dismissed && (
          <div className="banner error" role="alert">
            <span>{failure}</span>
            <button className="btn-ghost" onClick={() => setDismissed(failure)}>
              Dismiss
            </button>
          </div>
        )}
        {children}
      </section>
      <PlayerBar
        state={playerState}
        nowPlaying={nowPlaying}
        onToggleNowPlaying={onToggleNowPlaying}
        onQueueSaved={onQueueSaved}
      />
    </main>
  );
}
