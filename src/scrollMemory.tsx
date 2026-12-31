import { useCallback, useLayoutEffect, useRef, type ReactNode } from "react";

/** Last scroll offset of each area, kept until the app closes. */
const offsets = new Map<string, number>();

/** For the next page of the main window, see `kept.ts`. */
export const scrollOffsets = (): Array<[string, number]> => [...offsets];
export function restoreScroll(saved: Array<[string, number]>) {
  for (const [key, top] of saved) offsets.set(key, top);
}

/**
 * Puts a scroll container back where it was when it last showed `key`
 * (issue #36). Give the component a React `key` as well, so that showing
 * something else mounts a new container.
 */
export function useScrollMemory(key: string) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (ref.current) ref.current.scrollTop = offsets.get(key) ?? 0;
  }, [key]);
  const remember = useCallback(() => {
    if (ref.current) offsets.set(key, ref.current.scrollTop);
  }, [key]);
  return { ref, remember };
}

/** The library's content area. */
export function ScrollArea({ memoryKey, children }: { memoryKey: string; children: ReactNode }) {
  const { ref, remember } = useScrollMemory(memoryKey);
  return (
    <div className="list-wrap" ref={ref} onScroll={remember}>
      {children}
    </div>
  );
}
