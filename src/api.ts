import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  MiniShape,
  SoundMode,
  OriginalPreview,
  CrossfadeSettings,
  DownloadFolder,
  DownloadItem,
  DownloadOption,
  DownloadProgress,
  ImportedPreset,
  Shape,
  SoundPreset,
  ExtensionOverview,
  ExtensionSetting,
  Feed,
  LyricsHit,
  LyricsReply,
  PendingExtension,
  SearchAnswer,
  Picks,
  PlayerState,
  ImportedPlaylist,
  Playlist,
  SongDetails,
  RepeatMode,
  ReplayGainMode,
  ScanEvent,
  ScanProgress,
  TagEdits,
  Track,
  TrackFilter,
  TrackSort,
  WantedSong,
} from "./types";

/** Tracks in the library, narrowed and ordered by the filter bar (issues #20/#21). */
export function getTracks(filter: TrackFilter, sort: TrackSort): Promise<Track[]> {
  return invoke<Track[]>("get_tracks", { filter, sort });
}

export function searchTracks(query: string, filter: TrackFilter, sort: TrackSort): Promise<Track[]> {
  return invoke<Track[]>("search_tracks", { query, filter, sort });
}

/** Quick play, mixes and recommendations for Home. */
export function getPicks(): Promise<Picks> {
  return invoke<Picks>("get_picks");
}

/** Move a song's file to the Recycle Bin and take it out of the library. */
export function deleteTrack(id: number): Promise<boolean> {
  return invoke<boolean>("delete_track", { id });
}

/** The last tracks listened to, most recent first (issue #38). */
export function getRecentlyPlayed(limit: number): Promise<Track[]> {
  return invoke<Track[]>("get_recently_played", { limit });
}

/** The tracks that joined the library last, most recent first (issue #38). */
export function getRecentlyAdded(limit: number): Promise<Track[]> {
  return invoke<Track[]>("get_recently_added", { limit });
}

/** Called whenever a play has been added to the history. */
export function listenHistory(onChange: () => void): Promise<UnlistenFn> {
  return listen("history-changed", onChange);
}

/** Every genre in the library, for the filter chips (blank/NULL excluded). */
export function listGenres(): Promise<string[]> {
  return invoke<string[]>("list_genres");
}

/** Decades holding at least one dated track, newest first. */
export function listDecades(): Promise<number[]> {
  return invoke<number[]>("list_decades");
}

export function scanFolder(path: string): Promise<void> {
  return invoke<void>("scan_folder", { path });
}

/** Add individually-picked files (multi-select) to the library. */
export function addFiles(paths: string[]): Promise<ScanProgress> {
  return invoke<ScanProgress>("add_files", { paths });
}

/** Embedded album art as a `data:` URL, or `null` when the file has none. */
export function readCover(path: string): Promise<string | null> {
  return invoke<string | null>("read_cover", { path });
}

/** Native folder picker; resolves `null` when the user cancels. */
export async function pickFolder(): Promise<string | null> {
  const picked = await open({
    directory: true,
    multiple: false,
    title: "Choose a music folder",
  });
  return typeof picked === "string" ? picked : null;
}

const AUDIO_EXTENSIONS = [
  "flac", "wav", "alac", "m4a", "aac", "mp3", "ogg", "opus", "wv", "wavpack",
  "aiff", "aif", "wma", "dsf", "dff",
];

/** Native multi-file picker for direct file import; `null` on cancel. */
export async function pickFiles(): Promise<string[] | null> {
  const picked = await open({
    directory: false,
    multiple: true,
    title: "Add music files",
    filters: [{ name: "Audio", extensions: AUDIO_EXTENSIONS }],
  });
  return Array.isArray(picked) ? picked : null;
}

export interface ScanHandlers {
  onProgress: (p: ScanProgress, finished: boolean) => void;
  onError: (message: string) => void;
}

export async function listenScan(handlers: ScanHandlers): Promise<UnlistenFn> {
  const unProg = await listen<ScanEvent>("scan-progress", (e) => {
    handlers.onProgress(e.payload.progress, e.payload.finished);
  });
  const unErr = await listen<string>("scan-error", (e) => {
    handlers.onError(e.payload);
  });
  return () => {
    unProg();
    unErr();
  };
}

// ---------- playback (iwaks-player -> libmpv) ----------

export function playTracks(tracks: Track[], index: number): Promise<void> {
  return invoke<void>("play_tracks", { tracks, index });
}

export function playerTogglePlay(): Promise<void> {
  return invoke<void>("toggle_play");
}

export function playerNext(): Promise<void> {
  return invoke<void>("next_track");
}

export function playerPrev(): Promise<void> {
  return invoke<void>("prev_track");
}

export function playerSeek(seconds: number): Promise<void> {
  return invoke<void>("seek", { position: seconds });
}

export function playerSeekRelative(delta: number): Promise<void> {
  return invoke<void>("seek_relative", { delta });
}

export function playerSetVolume(volume: number): Promise<void> {
  return invoke<void>("set_volume", { volume });
}

export function playerToggleMute(): Promise<void> {
  return invoke<void>("toggle_mute");
}

export function playerSetRepeat(repeat: RepeatMode): Promise<void> {
  return invoke<void>("set_repeat", { repeat });
}

/** Toggle shuffle on/off (current track stays; remaining order re-randomized). */
export function playerSetShuffle(shuffle: boolean): Promise<void> {
  return invoke<void>("set_shuffle", { shuffle });
}

/** Re-shuffle the remaining tracks (current track stays selected). */
export function playerReshuffle(): Promise<void> {
  return invoke<void>("reshuffle_tracks");
}

export function playerSetSpeed(speed: number): Promise<void> {
  return invoke<void>("set_speed", { speed });
}

/** Arm the sleep timer (`null` cancels); playback pauses at the deadline. */
export function playerSetSleepTimer(seconds: number | null): Promise<void> {
  return invoke<void>("set_sleep_timer", { seconds });
}

/** Equalizer, tone, balance and dynamics. Ignored once `device` is not in use. */
export function playerSetShape(shape: Shape, device: string): Promise<void> {
  return invoke<void>("set_shape", { shape, device });
}

/** Path of this session's log file, or `null` when disk logging is off. */
export function getLogPath(): Promise<string | null> {
  return invoke<string | null>("log_path");
}

/** Stored UI theme: `system` | `light` | `dark` (issue #25). */
export function getTheme(): Promise<string> {
  return invoke<string>("get_theme");
}

/** Remember the UI theme choice. */
export function setTheme(mode: string): Promise<void> {
  return invoke<void>("set_theme", { mode });
}

/**
 * Theme changes, from any window (issue #32).
 *
 * The mini player is a separate document, so a choice made in the main window
 * has to reach it as an event; the payload is the stored mode.
 */
export function listenTheme(onMode: (mode: string) => void): Promise<UnlistenFn> {
  return listen<string>("theme-changed", (e) => onMode(e.payload));
}

/** Mirrors iwaks_player::AudioDevice (serde camelCase). */
export interface AudioDevice {
  /** mpv identifier; empty string is the system default. */
  name: string;
  description: string;
}

/** Output devices mpv can use (issue #23). */
export function listAudioDevices(): Promise<AudioDevice[]> {
  return invoke<AudioDevice[]>("list_audio_devices");
}

/** Pick an output device; `""` restores "system default". */
export function setAudioDevice(name: string): Promise<void> {
  return invoke<void>("set_audio_device", { name });
}

export function previewOriginal(): Promise<OriginalPreview> {
  return invoke<OriginalPreview>("preview_original");
}

/** For `device`, from now on; refused if another one is chosen. Pauses. */
export function setSoundMode(mode: SoundMode, device: string): Promise<void> {
  return invoke<void>("set_sound_mode", { mode, device });
}

/** Use the output again after it was lost. */
export function retryOutput(): Promise<void> {
  return invoke<void>("retry_output");
}

/** The device's own volume in percent, in Original; `null` when it has none. */
export function getDeviceVolume(): Promise<number | null> {
  return invoke<number | null>("get_device_volume");
}

export function setDeviceVolume(percent: number, device: string): Promise<void> {
  return invoke<void>("set_device_volume", { percent, device });
}

/** The stored device name (`""` = system default). */
export function getAudioDevice(): Promise<string> {
  return invoke<string>("get_audio_device");
}

/** Whether Adjusted uses exclusive output (issue #24). */
export function getAudioExclusive(): Promise<boolean> {
  return invoke<boolean>("get_audio_exclusive");
}

/** Turn exclusive output on/off. */
export function setAudioExclusive(enabled: boolean): Promise<void> {
  return invoke<void>("set_audio_exclusive", { enabled });
}

/** The stored crossfade preferences (issue #27). */
export function getCrossfade(): Promise<CrossfadeSettings> {
  return invoke<CrossfadeSettings>("get_crossfade");
}

/**
 * Remember the crossfade choice and apply it to the running session; the
 * duration is clamped to 1–10 s on the Rust side.
 */
export function setCrossfade(crossfade: CrossfadeSettings): Promise<void> {
  return invoke<void>("set_crossfade", { crossfade });
}

/** The user's saved presets (empty when none have been saved). */
export function getSoundPresets(): Promise<SoundPreset[]> {
  return invoke<SoundPreset[]>("get_sound_presets");
}

/** Replace the user's saved presets. */
export function setSoundPresets(presets: SoundPreset[]): Promise<void> {
  return invoke<void>("set_sound_presets", { presets });
}

/** Let the user pick an Equalizer APO or AutoEq file; `null` when cancelled. */
export function importEqPreset(): Promise<ImportedPreset | null> {
  return invoke<ImportedPreset | null>("import_eq_preset");
}

export function playerSetReplayGain(mode: ReplayGainMode): Promise<void> {
  return invoke<void>("set_replaygain", { mode });
}

// ---------- settings ----------

/** Whether the Rich Presence looks album art up online (opt-in, default off). */
export function getOnlineCover(): Promise<boolean> {
  return invoke<boolean>("get_online_cover");
}

/** Turn online album art on/off. Takes effect on the next playback tick. */
export function setOnlineCover(enabled: boolean): Promise<void> {
  return invoke<void>("set_online_cover", { enabled });
}

/** Lyrics from the file, from an earlier lookup, or online when allowed. */
export function getLyrics(path: string): Promise<LyricsReply> {
  return invoke<LyricsReply>("get_lyrics", { path });
}

/**
 * Run once the window is on screen: now, or when it is no longer minimized. The
 * page cannot tell by itself, WebView2 reports it as visible all the time.
 * Returns how to give up waiting.
 */
export function whenOnScreen(run: () => void): () => void {
  const window = getCurrentWindow();
  let waiting = true;
  let unlisten: (() => void) | null = null;
  const stop = () => {
    waiting = false;
    unlisten?.();
  };
  const check = async () => {
    // Not knowing is no reason to show nothing.
    const minimized = await window.isMinimized().catch(() => false);
    if (minimized || !waiting) return;
    stop();
    run();
  };
  void window
    .onResized(() => void check())
    .then((off) => {
      if (waiting) unlisten = off;
      else off();
    })
    .catch(() => {});
  void check();
  return stop;
}

/** Search LRCLIB for typed text. Rejects with a sentence for the user. */
export function searchLyrics(text: string): Promise<LyricsHit[]> {
  return invoke<LyricsHit[]>("search_lyrics", { text });
}

/** Use this search result for this file from now on. */
export function pickLyrics(path: string, hit: LyricsHit): Promise<LyricsReply> {
  return invoke<LyricsReply>("pick_lyrics", { path, hit });
}

export function getOnlineLyrics(): Promise<boolean> {
  return invoke<boolean>("get_online_lyrics");
}

export function setOnlineLyrics(enabled: boolean): Promise<void> {
  return invoke<void>("set_online_lyrics", { enabled });
}

/** Forget downloaded and picked lyrics. */
export function clearSavedLyrics(): Promise<void> {
  return invoke<void>("clear_saved_lyrics");
}

/** Composer and release date, read from the file. */
export function getSongDetails(path: string): Promise<SongDetails> {
  return invoke<SongDetails>("get_song_details", { path });
}

/**
 * Write tag edits to a track file (`.bak` backup is created first) and
 * refresh its library row; resolves to the updated track (M4 slice 4).
 */
export function writeTags(path: string, edits: TagEdits): Promise<Track> {
  return invoke<Track>("write_tags", { path, edits });
}

/** Toggle the always-on-top mini player window (player-bar button). */
export function toggleMiniPlayer(): Promise<void> {
  return invoke<void>("toggle_mini_player");
}

/** The two answers below say whether the open panel is above the player. */
export function setMiniShape(shape: MiniShape): Promise<boolean> {
  return invoke<boolean>("set_mini_shape", { shape });
}

/** Make the window larger for a panel, or as it was. */
export function setMiniPanel(open: boolean): Promise<boolean> {
  return invoke<boolean>("set_mini_panel", { open });
}

/** Whether a panel opened now would be above the player. */
export function miniOpensAbove(): Promise<boolean> {
  return invoke<boolean>("mini_opens_above");
}

/** Another text size of Windows: the window has to follow. */
export function miniRescaled(): Promise<void> {
  return invoke<void>("mini_rescaled");
}

/** The open panel is above or below the player now. */
export function listenMiniAbove(onAbove: (above: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>("mini-above", (e) => onAbove(e.payload));
}

/** The mini player is open: this window can go, unless something would be lost. */
export function listenMainLeaving(onLeaving: () => void): Promise<UnlistenFn> {
  return listen("main-leaving", onLeaving);
}

/** Close this window. `page` is there again when it comes back. */
export function mainLeft(page: string): Promise<void> {
  return invoke<void>("main_left", { page });
}

/** What `mainLeft` was given the last time, once. */
export function mainReturned(): Promise<string | null> {
  return invoke<string | null>("main_returned");
}

/** Bring back the main window; the mini player closes. */
export function openMain(): Promise<void> {
  return invoke<void>("open_main");
}

export function playerStop(): Promise<void> {
  return invoke<void>("stop_playback");
}

/** Initial state; `null` when playback is unavailable (missing libmpv). */
export function getPlayerState(): Promise<PlayerState | null> {
  return invoke<PlayerState | null>("get_player_state");
}

// ---------- session queue (M4 slice 2) ----------

/** Tracks of the current session queue in play order (shuffle permutation when on). */
export function getQueue(): Promise<Track[]> {
  return invoke<Track[]>("get_queue");
}

/** Move the queue track at position `from` to `to` (current track follows). */
export function reorderQueue(from: number, to: number): Promise<void> {
  return invoke<void>("reorder_queue", { from, to });
}

/** Play the queue track at play-order `position`; the queue stays as it is. */
export function playQueueAt(position: number): Promise<void> {
  return invoke<void>("play_queue_at", { position });
}

/** Drop the queue track at play-order `position`. */
export function removeFromQueue(position: number): Promise<void> {
  return invoke<void>("remove_from_queue", { position });
}

/** Empty the session queue and stop playback (repeat/shuffle are kept). */
export function clearQueue(): Promise<void> {
  return invoke<void>("clear_queue");
}

/** Save the current queue as a playlist; resolves to its id. */
export function saveQueueAsPlaylist(name: string): Promise<number> {
  return invoke<number>("save_queue_as_playlist", { name });
}

// ---------- playlists (M4 slice 1) ----------

export function listPlaylists(): Promise<Playlist[]> {
  return invoke<Playlist[]>("list_playlists");
}

export function createPlaylist(name: string): Promise<number> {
  return invoke<number>("create_playlist", { name });
}

export function renamePlaylist(id: number, name: string): Promise<void> {
  return invoke<void>("rename_playlist", { id, name });
}

export function deletePlaylist(id: number): Promise<void> {
  return invoke<void>("delete_playlist", { id });
}

/** Tracks in stored order; `null` when the playlist doesn't exist. */
export function getPlaylistTracks(id: number): Promise<Track[] | null> {
  return invoke<Track[] | null>("get_playlist_tracks", { id });
}

export function addToPlaylist(playlistId: number, trackId: number): Promise<void> {
  return invoke<void>("add_to_playlist", { playlistId, trackId });
}

export function removeFromPlaylist(playlistId: number, trackId: number): Promise<void> {
  return invoke<void>("remove_from_playlist", { playlistId, trackId });
}

/** Replace a playlist's order with `trackIds` (also drops unlisted entries). */
export function reorderPlaylist(playlistId: number, trackIds: number[]): Promise<void> {
  return invoke<void>("reorder_playlist", { playlistId, trackIds });
}

/** Import an `.m3u` file as a new playlist. */
export function importM3u(path: string): Promise<ImportedPlaylist> {
  return invoke<ImportedPlaylist>("import_m3u", { path });
}

export function exportM3u(playlistId: number, path: string): Promise<void> {
  return invoke<void>("export_m3u", { playlistId, path });
}

/** Native picker for choosing an `.m3u` file to import; `null` on cancel. */
export async function pickM3uFile(): Promise<string | null> {
  const picked = await open({
    directory: false,
    multiple: false,
    filters: [{ name: "Playlists", extensions: ["m3u"] }],
    title: "Import playlist",
  });
  return typeof picked === "string" ? picked : null;
}

/** Native save dialog for exporting a playlist; `null` on cancel. */
export async function pickM3uSave(defaultPath: string): Promise<string | null> {
  const picked = await save({
    defaultPath,
    filters: [{ name: "Playlists", extensions: ["m3u"] }],
    title: "Export playlist",
  });
  return typeof picked === "string" ? picked : null;
}

/** Live playback state: fires ~4×/second plus on every change/command. */
export async function listenPlayer(
  onState: (s: PlayerState) => void,
  onError: (message: string) => void,
): Promise<UnlistenFn> {
  const unState = await listen<PlayerState>("player-state", (e) => onState(e.payload));
  const unErr = await listen<string>("player-error", (e) => onError(e.payload));
  return () => {
    unState();
    unErr();
  };
}

// ---------- extensions (issue #45) ----------

export function getExtensions(): Promise<ExtensionOverview> {
  return invoke<ExtensionOverview>("get_extensions");
}

export function addRepo(address: string): Promise<void> {
  return invoke<void>("add_repo", { address });
}

/** Download a repo's list again, to see new versions. */
export function refreshRepo(url: string): Promise<void> {
  return invoke<void>("refresh_repo", { url });
}

export function removeRepo(url: string): Promise<void> {
  return invoke<void>("remove_repo", { url });
}

/** Download and check an extension; nothing is installed yet. */
export function prepareExtension(repoUrl: string, id: string): Promise<PendingExtension> {
  return invoke<PendingExtension>("prepare_extension", { repoUrl, id });
}

/** Install what `prepareExtension` returned last. */
export function installExtension(id: string, version: string): Promise<void> {
  return invoke<void>("install_extension", { id, version });
}

export function setExtensionEnabled(id: string, enabled: boolean): Promise<void> {
  return invoke<void>("set_extension_enabled", { id, enabled });
}

export function removeExtension(id: string): Promise<void> {
  return invoke<void>("remove_extension", { id });
}

export function getExtensionSettings(id: string): Promise<ExtensionSetting[]> {
  return invoke<ExtensionSetting[]>("get_extension_settings", { id });
}

/** An empty text clears the setting. */
export function setExtensionSetting(
  id: string,
  key: string,
  value: string | boolean,
): Promise<void> {
  return invoke<void>("set_extension_setting", { id, key, value });
}

/** Ask one extension for a page of results; pages start at 1. */
export function searchExtension(id: string, query: string, page: number): Promise<SearchAnswer> {
  return invoke<SearchAnswer>("search_extension", { id, query, page });
}

/** What an extension suggests, or what is inside the album and so on `itemId`. */
export function browseExtension(
  id: string,
  kind: string | null,
  itemId: string | null,
): Promise<Feed> {
  return invoke<Feed>("browse_extension", { id, kind, itemId });
}

/** Opens a page in the browser; settles when the user is done there. */
export function verifyExtension(id: string): Promise<void> {
  return invoke<void>("verify_extension", { id });
}

/** A result's cover as a `data:` URL, or `null` when there is none. */
export function getExtensionCover(id: string, url: string): Promise<string | null> {
  return invoke<string | null>("get_extension_cover", { id, url });
}

// ---------- downloads (issue #50) ----------

/** Asks the extension, so it can take a few seconds. */
/** `null` when the user has to verify first, see `verifyExtension`. */
export function getDownloadOptions(
  extensionId: string,
  songId: string,
): Promise<DownloadOption[] | null> {
  return invoke<DownloadOption[] | null>("get_download_options", { extensionId, songId });
}

export function addDownload(song: WantedSong): Promise<number> {
  return invoke<number>("add_download", { song });
}

export function getDownloads(): Promise<DownloadItem[]> {
  return invoke<DownloadItem[]>("get_downloads");
}

/** Extension and song id of what was downloaded and is still in the library. */
export function getDownloadedSongs(): Promise<Array<[string, string]>> {
  return invoke<Array<[string, string]>>("get_downloaded_songs");
}

export function cancelDownload(id: number): Promise<void> {
  return invoke<void>("cancel_download", { id });
}

export function retryDownload(id: number): Promise<void> {
  return invoke<void>("retry_download", { id });
}

/** Take a finished, failed or cancelled download off the list. */
export function dismissDownload(id: number): Promise<void> {
  return invoke<void>("dismiss_download", { id });
}

/** Called when a download is added, removed, or enters another phase. */
export function listenDownloads(onChange: () => void): Promise<UnlistenFn> {
  return listen("downloads-changed", onChange);
}

/** Fires about 4x/second for each running download. */
export function listenDownloadProgress(
  onProgress: (progress: DownloadProgress) => void,
): Promise<UnlistenFn> {
  return listen<DownloadProgress>("download-progress", (e) => onProgress(e.payload));
}

export function getDownloadFolder(): Promise<DownloadFolder> {
  return invoke<DownloadFolder>("get_download_folder");
}

/** `null` goes back to the default folder. */
export function setDownloadFolder(path: string | null): Promise<DownloadFolder> {
  return invoke<DownloadFolder>("set_download_folder", { path });
}
