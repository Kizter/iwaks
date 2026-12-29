import { useCallback, useEffect, useRef, useState } from "react";
import { playerSetShape } from "./api";
import { friendlyError } from "./format";
import type { PlayerState, Shape } from "./types";

/** While a slider moves, the player hears about it this often. */
const SEND_MS = 80;
/** After this the player's own word counts again, whatever became of ours. */
const SETTLE_MS = 1000;

const same = (a: Shape, b: Shape) => JSON.stringify(a) === JSON.stringify(b);

/**
 * The sound settings, ahead of the player while the user moves something. Every
 * change is heard at once, not only on release.
 */
export function useShape(state: PlayerState) {
  const [draft, setDraft] = useState<Shape | null>(null);
  const [error, setError] = useState<string | null>(null);
  const shape = draft ?? state.shape;
  const device = state.audioDevice;
  // Two changes can come before the next render.
  const latest = useRef(shape);
  latest.current = shape;
  const waiting = useRef<{ shape: Shape; device: string } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const send = useCallback(() => {
    timer.current = undefined;
    const next = waiting.current;
    if (!next) return;
    waiting.current = null;
    playerSetShape(next.shape, next.device).catch((e) => {
      setDraft(null);
      setError(`Couldn't change the sound - ${friendlyError(e)}`);
    });
    timer.current = setTimeout(send, SEND_MS);
  }, []);

  const change = useCallback(
    (edit: (shape: Shape) => Shape) => {
      const next = edit(latest.current);
      latest.current = next;
      waiting.current = { shape: next, device };
      setError(null);
      setDraft(next);
      if (timer.current === undefined) send();
    },
    [send, device],
  );

  useEffect(() => {
    if (!draft) return;
    if (waiting.current === null && same(draft, state.shape)) return setDraft(null);
    const settle = setTimeout(() => setDraft(null), SETTLE_MS);
    return () => clearTimeout(settle);
    // Not on every report of the player: they would put the end off forever.
  }, [draft, state.shape]);

  // Another device has a sound of its own; this one was not meant for it.
  useEffect(() => {
    waiting.current = null;
    setDraft(null);
  }, [device]);

  useEffect(
    () => () => {
      clearTimeout(timer.current);
      timer.current = undefined;
      const last = waiting.current;
      if (last) void playerSetShape(last.shape, last.device).catch(() => {});
      waiting.current = null;
    },
    [],
  );

  return { shape, change, error };
}
