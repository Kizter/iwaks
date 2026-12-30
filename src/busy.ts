import { useEffect } from "react";

let busy = 0;

/**
 * While `on`, the main window does not make room for the mini player: something
 * typed or still running here would be lost with the page.
 */
export function useBusy(on: boolean) {
  useEffect(() => {
    if (!on) return;
    busy += 1;
    return () => {
      busy -= 1;
    };
  }, [on]);
}

export const isBusy = () => busy > 0;