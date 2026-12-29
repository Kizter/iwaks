import { useEffect } from "react";
import {
  playerNext,
  playerPrev,
  playerSeekRelative,
  playerTogglePlay,
} from "./api";
import { attempt } from "./attempt";
import { ownsKeys } from "./focus";

/** Seconds moved by the ← / → seek shortcuts. */
const SEEK_STEP = 10;

/**
 * Space plays or pauses, ←/→ seek, Shift+←/→ change the song (issue #17). Not
 * while typing, and not with Ctrl or Alt, which belong to the queue. A focused
 * button keeps Space for itself.
 */
export function useTransportKeys() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (!el || ownsKeys(el)) return;
      let action: () => Promise<void>;
      if (e.code === "Space") {
        if (el.tagName === "BUTTON") return;
        action = playerTogglePlay;
      } else if (e.ctrlKey || e.metaKey || e.altKey) {
        return;
      } else if (e.code === "ArrowLeft") {
        action = e.shiftKey ? playerPrev : () => playerSeekRelative(-SEEK_STEP);
      } else if (e.code === "ArrowRight") {
        action = e.shiftKey ? playerNext : () => playerSeekRelative(SEEK_STEP);
      } else {
        return;
      }
      e.preventDefault();
      void attempt(action);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
