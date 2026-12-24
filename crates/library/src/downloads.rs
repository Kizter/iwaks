//! Rows for the download queue (issue #49).
//!
//! Only storage: `iwaks-extensions` does the downloading.

use rusqlite::{params, OptionalExtension, Row};

use crate::db::{Library, LibraryError};

/// A song the user asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewDownload {
    pub extension_id: String,
    /// The extension's own id for the song and for the chosen quality.
    pub song_id: String,
    pub option_id: String,
    /// The chosen quality as it was shown.
    pub quality: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    /// The music folder at the time, so a later change does not split a song.
    pub folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    /// Waiting, or being worked on right now.
    Queued,
    Saved,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRow {
    pub id: i64,
    pub song: NewDownload,
    pub state: DownloadState,
    pub error: Option<String>,
    /// What the server calls this version of the file.
    pub validator: Option<String>,
    /// `None` until it is saved, and after it left the library.
    pub track_id: Option<i64>,
}

const COLUMNS: &str = "id, extension_id, song_id, option_id, quality, title, artist, album, \
                       cover_url, folder, state, error, validator, track_id";

fn download_row(row: &Row<'_>) -> rusqlite::Result<DownloadRow> {
    Ok(DownloadRow {
        id: row.get(0)?,
        song: NewDownload {
            extension_id: row.get(1)?,
            song_id: row.get(2)?,
            option_id: row.get(3)?,
            quality: row.get(4)?,
            title: row.get(5)?,
            artist: row.get(6)?,
            album: row.get(7)?,
            cover_url: row.get(8)?,
            folder: row.get(9)?,
        },
        state: match row.get_ref(10)?.as_str()? {
            "queued" => DownloadState::Queued,
            "saved" => DownloadState::Saved,
            "cancelled" => DownloadState::Cancelled,
            _ => DownloadState::Failed,
        },
        error: row.get(11)?,
        validator: row.get(12)?,
        track_id: row.get(13)?,
    })
}

impl Library {
    /// Put a song in the queue. One that is waiting there already is not added
    /// again. Returns its id.
    pub fn add_download(&self, song: &NewDownload) -> Result<i64, LibraryError> {
        let waiting = self
            .conn()
            .query_row(
                "SELECT id FROM downloads WHERE state = 'queued'
                 AND extension_id = ?1 AND song_id = ?2 AND option_id = ?3",
                [&song.extension_id, &song.song_id, &song.option_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = waiting {
            return Ok(id);
        }
        self.conn().execute(
            "INSERT INTO downloads (extension_id, song_id, option_id, quality, title, artist,
                                    album, cover_url, folder)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                song.extension_id,
                song.song_id,
                song.option_id,
                song.quality,
                song.title,
                song.artist,
                song.album,
                song.cover_url,
                song.folder
            ],
        )?;
        Ok(self.conn().last_insert_rowid())
    }

    /// Everything that was not dismissed, oldest first.
    pub fn downloads(&self) -> Result<Vec<DownloadRow>, LibraryError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM downloads WHERE dismissed = 0 ORDER BY id"
        ))?;
        let rows = stmt.query_map([], download_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn download(&self, id: i64) -> Result<Option<DownloadRow>, LibraryError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM downloads WHERE id = ?1"),
                [id],
                download_row,
            )
            .optional()?)
    }

    /// The song that has waited longest and is not one of `busy`.
    pub fn next_download(&self, busy: &[i64]) -> Result<Option<DownloadRow>, LibraryError> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM downloads WHERE state = 'queued'
                     AND id NOT IN (SELECT value FROM json_each(?1)) ORDER BY id LIMIT 1"
                ),
                [serde_json::to_string(busy)?],
                download_row,
            )
            .optional()?)
    }

    pub fn set_download_validator(
        &self,
        id: i64,
        validator: Option<&str>,
    ) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE downloads SET validator = ?2 WHERE id = ?1",
            params![id, validator],
        )?;
        Ok(())
    }

    pub fn download_saved(&self, id: i64, track_id: i64) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE downloads SET state = 'saved', error = NULL, track_id = ?2 WHERE id = ?1",
            params![id, track_id],
        )?;
        Ok(())
    }

    pub fn download_failed(&self, id: i64, error: &str) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE downloads SET state = 'failed', error = ?2 WHERE id = ?1 AND state = 'queued'",
            params![id, error],
        )?;
        Ok(())
    }

    /// Whether there was something to cancel.
    pub fn cancel_download(&self, id: i64) -> Result<bool, LibraryError> {
        let changed = self.conn().execute(
            "UPDATE downloads SET state = 'cancelled' WHERE id = ?1 AND state = 'queued'",
            [id],
        )?;
        Ok(changed > 0)
    }

    /// Put a failed or cancelled song back in the queue.
    pub fn retry_download(&self, id: i64) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE downloads SET state = 'queued', error = NULL
             WHERE id = ?1 AND state IN ('failed', 'cancelled')",
            [id],
        )?;
        Ok(())
    }

    /// Take a finished song off the list. A saved one is only hidden, so that
    /// Search still knows it. Nothing happens to one in the queue.
    pub fn dismiss_download(&self, id: i64) -> Result<(), LibraryError> {
        self.conn().execute(
            "DELETE FROM downloads WHERE id = ?1 AND state IN ('failed', 'cancelled')",
            [id],
        )?;
        self.conn().execute(
            "UPDATE downloads SET dismissed = 1 WHERE id = ?1 AND state = 'saved'",
            [id],
        )?;
        Ok(())
    }

    /// Extension and song id of what was downloaded and is still in the library.
    pub fn downloaded_songs(&self) -> Result<Vec<(String, String)>, LibraryError> {
        let mut stmt = self.conn().prepare(
            "SELECT DISTINCT extension_id, song_id FROM downloads WHERE track_id IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
