//! Lyrics that were downloaded, in a file of their own.
//!
//! Not in the library: it can be thrown away at any time, and an older Iwaks
//! refuses a library with a schema it does not know.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

use crate::cover::MISSING_FOR_SECS;
use crate::db::{now_secs, LibraryError};

const VERSION: i32 = 1;
/// Automatic results kept; a song takes a few kilobytes.
const MAX_RESULTS: i64 = 5_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedLyrics {
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Lyrics(SavedLyrics),
    /// There are none; not asked again for a week.
    Missing,
}

pub struct LyricsCache {
    conn: Connection,
}

impl LyricsCache {
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > VERSION {
            return Err(LibraryError::Invalid("lyrics from a newer Iwaks".into()));
        }
        if version < VERSION {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS results (
                     key TEXT PRIMARY KEY,
                     missing INTEGER NOT NULL,
                     synced TEXT, plain TEXT, instrumental INTEGER NOT NULL,
                     saved_at INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS picks (
                     path TEXT PRIMARY KEY,
                     synced TEXT, plain TEXT, instrumental INTEGER NOT NULL);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        Ok(Self { conn })
    }

    /// What the user picked for this file, else what was found for the song.
    pub fn get(&self, track_path: &str, key: &str) -> Result<Option<Saved>, LibraryError> {
        let picked = self
            .conn
            .query_row(
                "SELECT synced, plain, instrumental FROM picks WHERE path = ?1",
                [track_path],
                lyrics,
            )
            .optional()?;
        if let Some(picked) = picked {
            return Ok(Some(Saved::Lyrics(picked)));
        }
        Ok(self
            .conn
            .query_row(
                "SELECT synced, plain, instrumental, missing FROM results
                 WHERE key = ?1 AND (missing = 0 OR saved_at > ?2)",
                params![key, now_secs() - MISSING_FOR_SECS],
                |row| {
                    Ok(if row.get(3)? {
                        Saved::Missing
                    } else {
                        Saved::Lyrics(lyrics(row)?)
                    })
                },
            )
            .optional()?)
    }

    /// Remember an answer. Only for real answers, never for a failure.
    pub fn store(&self, key: &str, saved: &Saved) -> Result<(), LibraryError> {
        self.store_at(key, saved, now_secs(), MAX_RESULTS)
    }

    fn store_at(&self, key: &str, saved: &Saved, at: i64, max: i64) -> Result<(), LibraryError> {
        if key.is_empty() {
            return Ok(());
        }
        let none = SavedLyrics::default();
        let (missing, text) = match saved {
            Saved::Lyrics(text) => (false, text),
            Saved::Missing => (true, &none),
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO results (key, missing, synced, plain, instrumental, saved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key, missing, text.synced, text.plain, text.instrumental, at],
        )?;
        self.conn.execute(
            "DELETE FROM results WHERE key IN (
                 SELECT key FROM results ORDER BY saved_at DESC, rowid DESC LIMIT -1 OFFSET ?1)",
            [max],
        )?;
        Ok(())
    }

    /// Remember the user's choice for one file.
    pub fn pick(&self, track_path: &str, text: &SavedLyrics) -> Result<(), LibraryError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO picks (path, synced, plain, instrumental)
             VALUES (?1, ?2, ?3, ?4)",
            params![track_path, text.synced, text.plain, text.instrumental],
        )?;
        Ok(())
    }

    pub fn clear(&self) -> Result<(), LibraryError> {
        self.conn
            .execute_batch("DELETE FROM results; DELETE FROM picks; VACUUM;")?;
        Ok(())
    }
}

fn lyrics(row: &rusqlite::Row<'_>) -> rusqlite::Result<SavedLyrics> {
    Ok(SavedLyrics {
        synced: row.get(0)?,
        plain: row.get(1)?,
        instrumental: row.get(2)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> LyricsCache {
        LyricsCache::open(Path::new(":memory:")).unwrap()
    }

    fn text(plain: &str) -> SavedLyrics {
        SavedLyrics {
            plain: Some(plain.into()),
            ..Default::default()
        }
    }

    fn found(plain: &str) -> Saved {
        Saved::Lyrics(text(plain))
    }

    #[test]
    fn a_pick_wins_over_an_automatic_result() {
        let cache = cache();
        assert_eq!(cache.get("a.flac", "k").unwrap(), None);
        cache.store("k", &found("auto")).unwrap();
        assert_eq!(cache.get("a.flac", "k").unwrap(), Some(found("auto")));
        cache.pick("a.flac", &text("mine")).unwrap();
        assert_eq!(cache.get("a.flac", "k").unwrap(), Some(found("mine")));
        assert_eq!(cache.get("b.flac", "k").unwrap(), Some(found("auto")));
    }

    #[test]
    fn a_miss_expires_after_seven_days() {
        let cache = cache();
        let week = 7 * 24 * 60 * 60;
        cache
            .store_at("k", &Saved::Missing, now_secs() - week + 60, 10)
            .unwrap();
        assert_eq!(cache.get("a", "k").unwrap(), Some(Saved::Missing));
        cache
            .store_at("k", &Saved::Missing, now_secs() - week - 60, 10)
            .unwrap();
        assert_eq!(cache.get("a", "k").unwrap(), None);
    }

    #[test]
    fn found_lyrics_do_not_expire() {
        let cache = cache();
        cache.store_at("k", &found("x"), 1, 10).unwrap();
        assert_eq!(cache.get("a", "k").unwrap(), Some(found("x")));
    }

    #[test]
    fn the_oldest_automatic_results_go_first() {
        let cache = cache();
        cache.pick("a.flac", &text("mine")).unwrap();
        for at in 1..=3 {
            cache
                .store_at(&format!("k{at}"), &found("x"), at, 2)
                .unwrap();
        }
        assert_eq!(cache.get("z", "k1").unwrap(), None);
        assert!(cache.get("z", "k2").unwrap().is_some());
        assert!(cache.get("z", "k3").unwrap().is_some());
        assert_eq!(cache.get("a.flac", "k1").unwrap(), Some(found("mine")));
    }

    #[test]
    fn clear_removes_picks_and_results() {
        let cache = cache();
        cache.store("k", &found("x")).unwrap();
        cache.pick("a", &text("y")).unwrap();
        cache.clear().unwrap();
        assert_eq!(cache.get("a", "k").unwrap(), None);
    }

    #[test]
    fn a_blank_key_is_not_stored() {
        let cache = cache();
        cache.store("", &found("x")).unwrap();
        assert_eq!(cache.get("a", "").unwrap(), None);
    }

    #[test]
    fn a_locked_file_is_an_error_and_not_a_miss() {
        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lyrics.db");
        let (cache, other) = (
            LyricsCache::open(&path).unwrap(),
            LyricsCache::open(&path).unwrap(),
        );
        other.conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(cache.get("a", "k").unwrap_err().is_busy());
        assert!(cache.store("k", &found("x")).unwrap_err().is_busy());
        drop((cache, other));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn it_survives_a_restart_and_a_damaged_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lyrics.db");
        LyricsCache::open(&path)
            .unwrap()
            .store("k", &found("x"))
            .unwrap();
        let again = LyricsCache::open(&path).unwrap();
        assert_eq!(again.get("a", "k").unwrap(), Some(found("x")));
        drop(again);

        let garbage = b"this is not a database, not even close to one".repeat(40);
        std::fs::write(&path, &garbage).unwrap();
        assert!(LyricsCache::open(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), garbage, "left alone");
        std::fs::remove_dir_all(&dir).ok();
    }
}
