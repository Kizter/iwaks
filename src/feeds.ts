import { useCallback, useEffect, useState } from "react";
import { browseExtension, verifyExtension } from "./api";
import { extensionError } from "./format";
import type { Feed } from "./types";

/** Suggestions change during the day, but not while going back and forth. */
const FRESH_MS = 30 * 60 * 1000;
const MAX_FEEDS = 60;
const feeds = new Map<string, { at: number; feed: Promise<Feed> }>();

/** Calls to one extension at a time, as each may take half a minute. */
const AT_ONCE = 2;
const running = new Map<string, number>();
const waiting = new Map<string, Array<() => void>>();

async function browse(source: string, kind: string | null, id: string | null): Promise<Feed> {
  if ((running.get(source) ?? 0) >= AT_ONCE) {
    // The one that ends hands over its place.
    await new Promise<void>((go) => waiting.set(source, [...(waiting.get(source) ?? []), go]));
  } else {
    running.set(source, (running.get(source) ?? 0) + 1);
  }
  try {
    return await browseExtension(source, kind, id);
  } finally {
    const [next, ...rest] = waiting.get(source) ?? [];
    waiting.set(source, rest);
    if (next) next();
    else running.set(source, running.get(source)! - 1);
  }
}

function load(source: string, kind: string | null, id: string | null): Promise<Feed> {
  const key = JSON.stringify([source, kind, id]);
  const known = feeds.get(key);
  if (known && Date.now() - known.at < FRESH_MS) return known.feed;
  const feed = browse(source, kind, id);
  feeds.delete(key);
  feeds.set(key, { at: Date.now(), feed });
  if (feeds.size > MAX_FEEDS) feeds.delete(feeds.keys().next().value!);
  const drop = () => {
    if (feeds.get(key)?.feed === feed) feeds.delete(key);
  };
  // The next time may work, or have something.
  feed.then((f) => {
    if (f.shelves.length + f.categories.length === 0) drop();
  }, drop);
  return feed;
}

/** Ask again next time, as the extension or its settings changed. */
export function forgetFeeds(source: string) {
  for (const key of [...feeds.keys()]) {
    if (JSON.parse(key)[0] === source) feeds.delete(key);
  }
}

const NOTHING = { feed: null, error: null, verify: null };

export interface FeedState {
  feed: Feed | null;
  error: string | null;
  /** The user has to verify in the browser, or is doing so. */
  verify: "needed" | "waiting" | null;
  retry: () => void;
  onVerify: () => void;
}

/** What an extension suggests, or what is inside one of its albums and so on. */
export function useFeed(
  source: string,
  kind: string | null = null,
  id: string | null = null,
): FeedState {
  const [state, setState] = useState<Pick<FeedState, "feed" | "error" | "verify">>(NOTHING);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let alive = true;
    setState(NOTHING);
    load(source, kind, id)
      .then((feed) => {
        if (!alive) return;
        setState(
          feed.needsVerification ? { ...NOTHING, verify: "needed" } : { ...NOTHING, feed },
        );
      })
      .catch((e: unknown) => {
        if (alive) setState({ ...NOTHING, error: extensionError(e) });
      });
    return () => {
      alive = false;
    };
  }, [source, kind, id, attempt]);
  const retry = useCallback(() => setAttempt((n) => n + 1), []);
  const onVerify = () => {
    setState({ ...NOTHING, verify: "waiting" });
    verifyExtension(source).then(retry, (e: unknown) =>
      setState({ ...NOTHING, verify: "needed", error: extensionError(e) }),
    );
  };
  return { ...state, retry, onVerify };
}
