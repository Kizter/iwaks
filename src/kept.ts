/**
 * What the main window finds again after the mini player took its place. Rust
 * holds it in memory meanwhile, so it is always from this version of Iwaks.
 */
import { mainReturned } from "./api";
import { restoreCards } from "./Card";
import { restoreScroll } from "./scrollMemory";
import type { Opened } from "./useSearch";
import type { LibraryTab, View } from "./views";

export interface Kept {
  view: View;
  lastTab: LibraryTab;
  /** Where the Library menu goes back to. */
  lastLibrary: View;
  /** An error stays until it is dismissed. */
  banner: string | null;
  query: string;
  genre: string | null;
  decade: number | null;
  nowPlaying: boolean;
  search: { text: string; trail: Opened[] };
  scroll: Array<[string, number]>;
  cards: Array<[string, number]>;
}

/** `null` when Iwaks just started. */
export async function takeKept(): Promise<Kept | null> {
  try {
    const page = await mainReturned();
    if (page === null) return null;
    const kept = JSON.parse(page) as Kept;
    restoreScroll(kept.scroll);
    restoreCards(kept.cards);
    return kept;
  } catch (e) {
    // The start page is a fine place too.
    console.error(e);
    return null;
  }
}