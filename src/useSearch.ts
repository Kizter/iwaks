import { useCallback, useEffect, useRef, useState } from "react";
import { searchExtension, verifyExtension } from "./api";
import { extensionError } from "./format";
import type { FoundCard, FoundSong } from "./types";
import { isText, isTexts, useStored } from "./useStored";

/** What one extension answered so far. */
export interface SourceResults {
  songs: FoundSong[];
  loading: boolean;
  error: string | null;
  /** The page to ask for next: after an error the same one, `null` at the end. */
  nextPage: number | null;
  /** The user has to verify in the browser, or is doing so. */
  verify: "needed" | "waiting" | null;
}

/** An album, playlist, artist or category that was opened. */
export interface Opened {
  /** Extension id. */
  source: string;
  kind: FoundCard["kind"] | "category";
  id: string;
  title: string;
  sub: string | null;
  coverUrl: string | null;
}

/** Every extension that is on. */
export const AUTO = "auto";
/** No extension at all; the star keeps it apart from their ids. */
export const LIBRARY = "*library";

export interface Search {
  /** What is in the box. */
  text: string;
  setText: (text: string) => void;
  /** The extension to search, `AUTO` or `LIBRARY`. */
  chosen: string;
  choose: (id: string) => void;
  /** What extensions were last asked for. */
  submitted: { text: string } | null;
  /** Search at once, instead of when typing pauses. */
  submit: () => void;
  /** Searches that led somewhere, the last one first. */
  recent: string[];
  remember: (text: string) => void;
  forget: () => void;
  /** Per extension id. */
  results: Record<string, SourceResults>;
  /** Ask these extensions, unless they were asked already. */
  ask: (ids: string[]) => void;
  /** The next page, or the one that failed. */
  more: (id: string) => void;
  /** Verify in the browser, then search. */
  verify: (id: string) => void;
  /** What is open while nothing is searched for, the innermost last. */
  trail: Opened[];
  setTrail: (trail: Opened[]) => void;
}

const START: SourceResults = {
  songs: [],
  loading: true,
  error: null,
  nextPage: 1,
  verify: null,
};

/** How long typing has to pause before extensions are asked. */
const PAUSE_MS = 500;
/** One letter finds everything, so it waits for Enter. */
const MIN_LIVE = 2;
/** Calls to one extension at a time; of the rest only the last one is made. */
const AT_ONCE = 2;
const RECENT = 10;

/**
 * The Search page's state (issue #47). It lives above the page, because asking
 * extensions is slow: going to another menu and back must not start over.
 */
export function useSearch(kept?: { text: string; trail: Opened[] }): Search {
  const [text, setBox] = useState(kept?.text ?? "");
  const [chosen, choose] = useStored("iwaks.search-source", AUTO, isText);
  const [recent, setRecent] = useStored<string[]>("iwaks.recent-searches", [], isTexts);
  const [trail, setTrail] = useState<Opened[]>(kept?.trail ?? []);
  const [submitted, setSubmitted] = useState<{ text: string } | null>(null);
  const [results, setResults] = useState<Record<string, SourceResults>>({});
  // The search that counts; an answer to an older one is dropped.
  const current = useRef<{ text: string } | null>(null);
  const asked = useRef(new Set<string>());
  // Opening the page again starts another wait; only the last one counts.
  const attempts = useRef<Record<string, number>>({});
  const running = useRef<Record<string, number>>({});
  const waiting = useRef<Record<string, (() => void) | undefined>>({});

  const load = useCallback(async (id: string, page: number) => {
    const search = current.current;
    if (!search) return;
    const update = (change: (old: SourceResults) => Partial<SourceResults>) => {
      if (current.current !== search) return;
      setResults((all) => {
        const old = all[id] ?? START;
        return { ...all, [id]: { ...old, ...change(old) } };
      });
    };
    update(() => ({ loading: true, error: null, verify: null }));
    if ((running.current[id] ?? 0) >= AT_ONCE) {
      waiting.current[id] = () => {
        if (current.current === search) void load(id, page);
      };
      return;
    }
    running.current[id] = (running.current[id] ?? 0) + 1;
    try {
      const answer = await searchExtension(id, search.text, page);
      if (answer.needsVerification) {
        update(() => ({ loading: false, verify: "needed", nextPage: page }));
        return;
      }
      update(({ songs }) => {
        // A list that moved between two pages can repeat a song.
        const known = new Set(songs.map((s) => s.id));
        const fresh = answer.items.filter((s) => !known.has(s.id) && known.add(s.id));
        return { songs: [...songs, ...fresh], loading: false, nextPage: answer.nextPage };
      });
    } catch (e) {
      update(() => ({ loading: false, error: extensionError(e), nextPage: page }));
    } finally {
      running.current[id] -= 1;
      const next = waiting.current[id];
      waiting.current[id] = undefined;
      next?.();
    }
  }, []);

  const start = useCallback((wanted: string) => {
    if (wanted === (current.current?.text ?? "")) return;
    current.current = wanted === "" ? null : { text: wanted };
    asked.current.clear();
    setResults({});
    setSubmitted(current.current);
  }, []);

  const wanted = text.trim();
  useEffect(() => {
    if (wanted === "") {
      start("");
      return;
    }
    if (wanted.length < MIN_LIVE) return;
    const timer = setTimeout(() => start(wanted), PAUSE_MS);
    return () => clearTimeout(timer);
  }, [wanted, start]);

  const setText = useCallback((next: string) => {
    setBox(next);
    if (next.trim() !== "") setTrail([]);
  }, []);

  const remember = useCallback(
    (searched: string) => {
      const same = searched.toLowerCase();
      if (same === "" || recent[0] === searched) return;
      setRecent(
        [searched, ...recent.filter((r) => r.toLowerCase() !== same)].slice(0, RECENT),
      );
    },
    [recent, setRecent],
  );
  const forget = useCallback(() => setRecent([]), [setRecent]);

  const submit = useCallback(() => {
    start(wanted);
    remember(wanted);
  }, [wanted, start, remember]);

  const ask = useCallback(
    (ids: string[]) => {
      for (const id of ids) {
        if (asked.current.has(id)) continue;
        asked.current.add(id);
        void load(id, 1);
      }
    },
    [load],
  );

  const more = useCallback(
    (id: string) => {
      const source = results[id];
      if (source && !source.loading && source.nextPage !== null) void load(id, source.nextPage);
    },
    [results, load],
  );

  const verify = useCallback(
    async (id: string) => {
      const search = current.current;
      const attempt = (attempts.current[id] ?? 0) + 1;
      attempts.current[id] = attempt;
      const change = (to: Partial<SourceResults>) => {
        if (current.current !== search) return;
        setResults((all) => (all[id]?.verify ? { ...all, [id]: { ...all[id], ...to } } : all));
      };
      change({ verify: "waiting", error: null });
      try {
        await verifyExtension(id);
      } catch (e) {
        if (attempts.current[id] === attempt) {
          change({ verify: "needed", error: extensionError(e) });
        }
        return;
      }
      if (attempts.current[id] !== attempt) return;
      // Whatever is searched for by now.
      void load(id, 1);
    },
    [load],
  );

  return {
    text,
    setText,
    chosen,
    choose,
    submitted,
    submit,
    recent,
    remember,
    forget,
    results,
    ask,
    more,
    verify,
    trail,
    setTrail,
  };
}
