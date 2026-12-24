import type { ReactNode } from "react";
import {
  GearSix,
  House,
  MagnifyingGlass,
  PuzzlePiece,
  VinylRecord,
  type Icon,
} from "@phosphor-icons/react";
import iwaksMark from "./assets/iwaks-mark.png";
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
  onNavigate,
}: {
  items: MenuItem[];
  label: string;
  className: string;
  active: MenuId | null;
  onNavigate: (menu: MenuId) => void;
}) {
  return (
    <nav className={className} aria-label={label}>
      {items.map((item) => {
        const on = active === item.id;
        return (
          <button
            key={item.id}
            type="button"
            className={`nav-item${on ? " active" : ""}`}
            aria-current={on ? "page" : undefined}
            onClick={() => onNavigate(item.id)}
          >
            <item.icon
              className="nav-ico"
              size={18}
              weight={on ? "fill" : "regular"}
              aria-hidden="true"
            />
            <span>{item.label}</span>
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
  onNavigate,
  nowPlaying,
  onToggleNowPlaying,
  queueOpen,
  onToggleQueue,
}: {
  children: ReactNode;
  playerState: PlayerState | null;
  menu: MenuId | null;
  onNavigate: (menu: MenuId) => void;
  nowPlaying: boolean;
  onToggleNowPlaying: () => void;
  queueOpen: boolean;
  onToggleQueue: () => void;
}) {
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
        {children}
      </section>
      <PlayerBar
        state={playerState}
        nowPlaying={nowPlaying}
        onToggleNowPlaying={onToggleNowPlaying}
        queueOpen={queueOpen}
        onToggleQueue={onToggleQueue}
      />
    </main>
  );
}
