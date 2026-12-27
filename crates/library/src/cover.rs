//! Durable state for the album-art feature: a generic key/value settings
//! store, plus a cache of album-art lookups so playback does not re-ask the
//! provider for every track of an album.
//!
//! The cache stores *negative* results too (`CoverLookup::Missing`). Without
//! that, a library of local releases the provider has never heard of would
//! re-query on every single track change. Callers must only record an outcome
//! the provider actually returned — never a transport failure — otherwise one
//! offline minute would be cached forever.

use rusqlite::OptionalExtension;

use crate::db::{now_secs, Library, LibraryError};

/// How long "the provider has no such release" is believed. New releases reach
/// the stores late, and a newer Iwaks may look better.
pub(crate) const MISSING_FOR_SECS: i64 = 7 * 24 * 60 * 60;

/// What the provider said about one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverLookup {
    /// A cover exists at this URL, which Discord's servers can fetch.
    Found(String),
    /// The provider has no matching release. Do not ask again for a while.
    Missing,
}

impl Library {
    /// Read a stored setting, `None` when the key was never written.
    pub fn setting(&self, key: &str) -> Result<Option<String>, LibraryError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    /// Write a setting, replacing any previous value for that key.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), LibraryError> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![key, value],
        )?;
        Ok(())
    }

    /// The remembered outcome for `album_key`: `None` = never looked up, or
    /// long ago without success, so ask the provider.
    pub fn cached_cover(&self, album_key: &str) -> Result<Option<CoverLookup>, LibraryError> {
        let mut stmt = self.conn().prepare(
            "SELECT artwork_url FROM cover_cache
             WHERE album_key = ?1 AND (artwork_url IS NOT NULL OR checked_at > ?2)",
        )?;
        let mut rows = stmt.query(rusqlite::params![album_key, now_secs() - MISSING_FOR_SECS])?;
        Ok(rows.next()?.map(cover_row).transpose()?)
    }

    /// Where the cover of a downloaded song came from.
    pub fn downloaded_cover(&self, track_id: i64) -> Result<Option<String>, LibraryError> {
        let url = self.conn().query_row(
            "SELECT cover_url FROM downloads
             WHERE track_id = ?1 AND cover_url IS NOT NULL ORDER BY id DESC LIMIT 1",
            [track_id],
            |row| row.get(0),
        );
        Ok(url.optional()?)
    }

    /// Remember a lookup outcome. A blank key is ignored: it means the track
    /// has no usable album tags, and caching it would merge every untagged
    /// track onto one row.
    pub fn store_cover(&self, album_key: &str, lookup: &CoverLookup) -> Result<(), LibraryError> {
        if album_key.is_empty() {
            return Ok(());
        }
        let url = match lookup {
            CoverLookup::Found(url) => Some(url),
            CoverLookup::Missing => None,
        };
        self.conn().execute(
            "INSERT INTO cover_cache (album_key, artwork_url, checked_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(album_key) DO UPDATE SET
                 artwork_url = excluded.artwork_url, checked_at = excluded.checked_at",
            rusqlite::params![album_key, url, now_secs()],
        )?;
        Ok(())
    }
}

/// Row → outcome. A NULL `artwork_url` is the negative-result marker.
fn cover_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoverLookup> {
    Ok(match row.get::<_, Option<String>>(0)? {
        Some(url) => CoverLookup::Found(url),
        None => CoverLookup::Missing,
    })
}
