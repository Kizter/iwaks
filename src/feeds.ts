import { useCallback, useEffect, useState } from "react";
import { browseExtension } from "./api";
import { extensionError } from "./format";
import type { Feed } from "./types";

/** Suggestions change during the day, but not while going back and forth. */
const FRESH_MS = 30 * 60 * 1000;
const MAX_FEEDS = 60;
const feeds = new Map<string, { at: number; feed: Promise<Feed> }>();

function load(source: string, kind: string | null, id: string | null): Promise<Feed> {
  const key = JSON.stringify([source, kind, id]);
  const known = feeds.get(key);
  if (known && Date.now() - known.at < FRESH_MS) return known.feed;
  const feed = browseExtension(source, kind, id);
  feeds.delete(key);
  feeds.set(key, { at: Date.now(), feed });
  if (feeds.size > MAX_FEEDS) feeds.delete(feeds.keys().next().value!);
  // The next time may work.
  feed.catch(() => feeds.delete(key));
  return feed;
}

/** What an extension suggests, or what is inside one of its albums and so on. */
export function useFeed(source: string, kind: string | null = null, id: string | null = null) {
  const [state, setState] = useState<{ feed: Feed | null; error: string | null }>({
    feed: null,
    error: null,
  });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let alive = true;
    setState({ feed: null, error: null });
    load(source, kind, id)
      .then((feed) => {
        if (alive) setState({ feed, error: null });
      })
      .catch((e: unknown) => {
        if (alive) setState({ feed: null, error: extensionError(e) });
      });
    return () => {
      alive = false;
    };
  }, [source, kind, id, attempt]);
  const retry = useCallback(() => setAttempt((n) => n + 1), []);
  return { ...state, retry };
}
