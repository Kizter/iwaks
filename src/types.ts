// IPC types shared with the Rust backend (mirrors iwaks_core::track::Track).

export interface Track {
  id: number;
  path: string;
  title: string;
  artist: string | null;
  album: string | null;
  albumArtist: string | null;
  genre: string | null;
  year: number | null;
  trackNo: number | null;
  discNo: number | null;
  durationMs: number;
  sampleRate: number | null;
  bitDepth: number | null;
  bitrate: number | null;
  format: string;
  fileSize: number;
  modifiedAt: number;
}

export interface ScanProgress {
  totalFiles: number;
  scanned: number;
  added: number;
  updated: number;
  skipped: number;
  removed: number;
  errors: number;
}

export interface ScanEvent {
  progress: ScanProgress;
  finished: boolean;
}

/** Matches iwaks_library::playlists::Playlist (serde camelCase). */
export interface Playlist {
  id: number;
  name: string;
  trackCount: number;
  /** File of its first track. */
  coverPath: string | null;
}

/** Mirrors iwaks_library::home::Mix. */
export interface Mix {
  /** The artist or genre it is built around. */
  name: string;
  tracks: Track[];
}

/** Mirrors iwaks_library::home::Picks. */
export interface Picks {
  quick: Track[];
  mixes: Mix[];
  recommended: Track[];
}

/** Matches iwaks_library::playlists::Imported (serde camelCase). */
export interface ImportedPlaylist {
  id: number;
  /** Entries that are in the library, and those that are not. */
  matched: number;
  skipped: number;
}

/** Matches iwaks_player::queue::RepeatMode (serde lowercase). */
export type RepeatMode = "off" | "all" | "one";

/** Mirrors iwaks_player::PlayerState (serde camelCase). */
export interface PlayerState {
  current: Track | null;
  index: number | null;
  listLen: number;
  position: number;
  duration: number;
  paused: boolean;
  stopped: boolean;
  volume: number;
  mute: boolean;
  repeat: RepeatMode;
  /** Shuffle on: the queue walks a random permutation of the list. */
  shuffle: boolean;
  /** Bumped whenever the queue order changes (reshuffle/reorder/list swap). */
  queueVersion: number;
  /** Playback-rate multiplier (0.25–4.0). */
  speed: number;
  /** Seconds left on the sleep timer, or `null` when none is armed. */
  sleepRemaining: number | null;
  /** The user's equalizer, tone, balance and dynamics. */
  shape: Shape;
  /** What the automatic headroom takes from this song, in dB. */
  headroomDb: number;
  /** The song plays without the shape, because libmpv could not build it. */
  shapeFailed: boolean;
  /** ReplayGain mode applied by libmpv. */
  replaygain: ReplayGainMode;
  /** Active mpv `audio-device` (empty = system default). */
  audioDevice: string;
  /** True while a second core holds the next track — loaded, and either paused
   * (crossfade armed but the window not open yet) or fading in. */
  prefetched: boolean;
  /** What could not be played since the user last chose something. */
  failure: PlayFailure | null;
  soundMode: SoundMode;
  /** Whether the file reaches the device unchanged. Only in Original. */
  signal: Signal | null;
}

/** Mirrors `mini::Shape`. */
export type MiniShape = "compact" | "square";

/** Mirrors iwaks_player::SoundMode. */
export type SoundMode = "adjusted" | "original";

/** Mirrors iwaks_player::Signal. */
export type Signal =
  | { kind: "bitPerfect"; rate: number; bits: number }
  | { kind: "converted"; rate: number; bits: number; channels: number }
  | { kind: "lossy" }
  | { kind: "unconfirmed" };

/** What turning on Original would mean for the chosen device. */
export interface OriginalPreview {
  /** Why it is not possible. */
  refusal: "noDevice" | "bluetooth" | "notConnected" | "muted" | null;
  /** What the user agrees to is for this device only. */
  device: string;
  bus: "usb" | "bluetooth" | "other" | "unknown";
  hardwareVolume: boolean;
  louderDb: number;
}

/** Mirrors iwaks_player::PlayFailure (serde camelCase). */
export interface PlayFailure {
  /** The last song that failed. */
  title: string;
  /** How many failed in a row. */
  count: number;
  /** The audio output is the problem, not the song. */
  output: boolean;
  /** Second at which playback stopped. */
  position: number;
}

/** Mirrors iwaks_player::ReplayGainMode (serde lowercase; mpv: no|track|album). */
export type ReplayGainMode = "off" | "track" | "album";

/** Mirrors iwaks_player::Crossfade (serde camelCase). */
export interface CrossfadeSettings {
  /** Crossfade on. Separate from `seconds` so a short fade stays expressible. */
  enabled: boolean;
  /** Overlap in seconds (1–10). Only read when `enabled`. */
  seconds: number;
}

/** Mirrors iwaks_player::shape::Band. */
export interface EqFilter {
  kind: "peak" | "lowShelf" | "highShelf";
  freq: number;
  gain: number;
  /** One of the two. */
  width: { q?: number; octaves?: number };
}

/** Mirrors iwaks_player::shape::Imported. */
export interface ImportedPreset {
  name: string;
  preamp: number;
  filters: EqFilter[];
}

/** Mirrors iwaks_player::shape::Compressor. */
export interface Compressor {
  on: boolean;
  /** In dB. */
  threshold: number;
  ratio: number;
  /** In milliseconds. */
  attack: number;
  release: number;
}

/** Mirrors iwaks_player::shape::Shape. */
export interface Shape {
  /** 5, 10, 15 or 31. */
  bands: number;
  /** A curve for each number of bands. One that is missing is flat. */
  gains: Record<number, number[]>;
  /** In use instead of the bands. */
  imported: ImportedPreset | null;
  preamp: number;
  bass: number;
  treble: number;
  /** -1 is left only, 1 is right only. */
  balance: number;
  headroom: boolean;
  limiter: boolean;
  compressor: Compressor;
}

/** Mirrors shapes::Preset: a curve, or a preset from a file. */
export type SoundPreset =
  | { name: string; preamp: number; gains: number[] }
  | { name: string; imported: ImportedPreset };

/** Mirrors iwaks_library::db::TrackFilter (serde camelCase). */
export interface TrackFilter {
  /** Exact stored genre spelling, or `null` for every genre. */
  genre: string | null;
  /** Inclusive decade start — `1990` matches 1990–1999. */
  decade: number | null;
}

/** Mirrors iwaks_library::db::TrackSort (serde camelCase). */
export type TrackSort = "artistAlbum" | "title" | "added" | "longest";

/** Mirrors iwaks_tags::lyrics::TimedLine. */
export interface LyricsLine {
  time: number;
  text: string;
}

/** Mirrors iwaks_tags::lyrics::Lyrics. */
export interface Lyrics {
  timed: LyricsLine[];
  plain: string | null;
}

/** Mirrors `LyricsReply` in src-tauri/src/lyrics.rs. */
export type LyricsReply = {
  /** Looking online is allowed. */
  online: boolean;
  /** The song has a title tag; otherwise its title is the file name. */
  tagged: boolean;
} & (
  | { kind: "found"; lyrics: Lyrics; source: "file" | "saved" | "online" }
  | {
      kind:
        | "instrumental"
        | "notFound"
        | "off"
        | "needsTags"
        | "tooLong"
        | "fileError"
        | "offline";
    }
  | { kind: "busy"; seconds: number }
);

/** Mirrors iwaks_cover::lyrics::LyricsHit. */
export interface LyricsHit {
  id: number;
  title: string;
  artist: string;
  album: string;
  /** Seconds. */
  duration: number;
  instrumental: boolean;
  synced: string | null;
  plain: string | null;
}

/** Mirrors iwaks_tags::details::SongDetails. */
export interface SongDetails {
  composer: string | null;
  /** "2019", "2019-12" or "2019-12-15". */
  releaseDate: string | null;
}

/**
 * Mirrors iwaks_core::track::TagEdits (serde camelCase). Blank title removes
 * the title tag; `null` fields remove those tags from the file.
 */
export interface TagEdits {
  title: string;
  artist: string | null;
  album: string | null;
  albumArtist: string | null;
  genre: string | null;
  year: number | null;
  trackNo: number | null;
  discNo: number | null;
}

// ---------- extensions (issue #45) ----------

export interface ExtensionField {
  key: string;
  label: string;
  type: "text" | "secret" | "toggle";
  /** It may reach the server whose address is entered here. */
  grantsNetwork?: boolean;
}

export interface ExtensionManifest {
  id: string;
  name: string;
  version: string;
  /** Hosts it may reach, such as `archive.org` or `*.archive.org`. */
  domains: string[];
  localNetwork: boolean;
  settings: ExtensionField[];
  /** Present when it was made for Mornye. */
  mornye?: object;
}

export interface ExtensionSetting extends ExtensionField {
  isSet: boolean;
  /** Always `null` for a secret. */
  value: string | boolean | null;
}

export type OfferStatus =
  | "available"
  | "installed"
  | "updateAvailable"
  | "needsNewerIwaks"
  | "fromAnotherRepo";

export interface ExtensionOffer {
  id: string;
  name: string;
  version: string;
  status: OfferStatus;
}

export interface ExtensionRepo {
  url: string;
  name: string;
  offers: ExtensionOffer[];
}

export interface InstalledExtension {
  manifest: ExtensionManifest;
  repoUrl: string;
  /** `data:` URL. */
  icon: string | null;
  enabled: boolean;
}

export interface ExtensionOverview {
  repos: ExtensionRepo[];
  installed: InstalledExtension[];
}

/** Downloaded and checked, but not installed. */
export interface PendingExtension {
  manifest: ExtensionManifest;
  repoUrl: string;
  icon: string | null;
  /** The installed version it would replace. */
  replaces: ExtensionManifest | null;
}

// ---------- extension results (issue #47) ----------

/** A song an extension found. */
export interface FoundSong {
  /** Unique within its extension. */
  id: string;
  title: string;
  artist: string | null;
  album: string | null;
  durationMs: number | null;
  coverUrl: string | null;
  license: string | null;
  qualities: string[];
}

/** Mirrors iwaks_extensions::runner::Card: a song, or something with songs. */
export interface FoundCard extends FoundSong {
  kind: "track" | "album" | "playlist" | "artist";
  note: string | null;
}

/** Mirrors iwaks_extensions::runner::Feed. */
export interface Feed {
  shelves: Array<{ title: string | null; items: FoundCard[] }>;
  categories: Array<{ name: string; coverUrl: string | null }>;
  /** Nothing was asked: the user has to verify in the browser first. */
  needsVerification: boolean;
}

export interface SearchAnswer {
  items: FoundSong[];
  nextPage: number | null;
  /** Nothing was searched: the user has to verify in the browser first. */
  needsVerification: boolean;
}

// ---------- downloads (issue #50) ----------

/** One quality a song can be had in, as its extension describes it. */
export interface DownloadOption {
  id: string;
  label: string;
  format: string | null;
  bitDepth: number | null;
  sampleRate: number | null;
  sizeBytes: number | null;
}

/** What the queue has to know about a song. */
export interface WantedSong {
  extensionId: string;
  songId: string;
  optionId: string;
  quality: string;
  title: string;
  artist: string | null;
  album: string | null;
  coverUrl: string | null;
}

export type DownloadPhase =
  | "queued"
  | "downloading"
  | "checking"
  | "saved"
  | "failed"
  | "cancelled";

export interface DownloadProgress {
  id: number;
  received: number;
  total: number | null;
  /** Instead of `total`, for a file in many pieces. */
  percent: number | null;
}

export interface DownloadItem extends DownloadProgress, Omit<WantedSong, "optionId"> {
  phase: DownloadPhase;
  error: string | null;
  /** `null` until it is saved, and after it left the library. */
  trackId: number | null;
}

export interface DownloadFolder {
  path: string;
  /** The user has not chosen another one. */
  isDefault: boolean;
}
