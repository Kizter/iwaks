import { getPlaylistTracks, playTracks } from "./api";
import { friendlyError } from "./format";

let show: (message: string) => void = () => {};

/** Where a failed `attempt` is reported. */
export function onFailedAttempt(report: (message: string) => void) {
  show = report;
}

/** Do what a play button asks for, and say so when it does not work. */
export async function attempt(action: () => Promise<unknown>) {
  try {
    await action();
  } catch (e) {
    show(friendlyError(e));
  }
}

export const playPlaylist = (id: number) =>
  attempt(async () => {
    const tracks = await getPlaylistTracks(id);
    if (tracks?.length) await playTracks(tracks, 0);
  });
