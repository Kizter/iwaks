//! SQLite library: schema, FTS5 search, incremental scanner, playlists.
//! M1 scope: tracks table + tracks_fts, scan, basic queries.
//! M4 slice 1: playlists + playlist_tracks + `.m3u` import/export.
//! Schema v3: settings store + album-art lookup cache (see [`cover`]).
//! Schema v5: added date + play history (see [`history`]).
//! Schema v6: repos + installed extensions (see [`extensions`]).
//! Schema v7: downloads (see [`downloads`]).

pub mod cover;
pub mod db;
pub mod downloads;
pub mod extensions;
pub mod history;
pub mod home;
pub mod lyrics_cache;
pub mod persist;
pub mod playlists;
pub mod scan;
