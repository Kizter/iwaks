import { useCallback, useRef, useState } from "react";
import { searchExtension, verifyExtension } from "./api";
import { extensionError } from "./format";
import type { FoundSong } from "./types";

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

export interface Search {
  /** What is in the box. */
  text: string;
  setText: (text: string) => void;
  /** What extensions were last asked for. */
  submitted: { text: string } | null;
  submit: () => void;
  /** Per extension id. */
  results: Record<string, SourceResults>;
  /** Ask these extensions, unless they were asked already. */
  ask: (ids: string[]) => void;
  /** The next page, or the one that failed. */
  more: (id: string) => void;
  /** Verify in the browser, then search. */
  verify: (id: string) => void;
}

const START: SourceResults = {
  songs: [],
  loading: true,
  error: null,
  nextPage: 1,
  verify: null,
};

/**
 * The Search page's state (issue #47). It lives above the page, because asking
 * extensions is slow: going to another menu and back must not start over.
 */
export function useSearch(): Search {
  const [text, setText] = useState("");
  const [submitted, setSubmitted] = useState<{ text: string } | null>(null);
  const [results, setResults] = useState<Record<string, SourceResults>>({});
  // The search that counts; an answer to an older one is dropped.
  const current = useRef<{ text: string } | null>(null);
  const asked = useRef(new Set<string>());
  // Opening the page again starts another wait; only the last one counts.
  const attempts = useRef<Record<string, number>>({});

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
    }
  }, []);

  const submit = useCallback(() => {
    const wanted = text.trim();
    if (wanted === "") return;
    current.current = { text: wanted };
    asked.current.clear();
    setResults({});
    setSubmitted(current.current);
  }, [text]);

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

  return { text, setText, submitted, submit, results, ask, more, verify };
}
