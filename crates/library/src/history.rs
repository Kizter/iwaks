//! Play history (issue #35): what was listened to, and when.

use iwaks_core::track::Track;

use crate::db::{row_to_track, Library, LibraryError, TRACK_COLUMNS_T};

impl Library {
    /// Log one listen of `track_id` at `played_at` (unix seconds).
    ///
    /// Returns `false` when the track is no longer in the library: it can be
    /// removed by a scan while it is still playing, which is not an error.
    pub fn record_play(&self, track_id: i64, played_at: i64) -> Result<bool, LibraryError> {
        let inserted = self.conn().execute(
            "INSERT INTO play_history (track_id, played_at)
             SELECT id, ?2 FROM tracks WHERE id = ?1",
            [track_id, played_at],
        )?;
        Ok(inserted > 0)
    }

    /// The last `limit` different tracks played, most recent first.
    ///
    /// Ordered by row id rather than `played_at`, so correcting the system
    /// clock cannot reshuffle the list.
    pub fn recently_played(&self, limit: u32) -> Result<Vec<Track>, LibraryError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {TRACK_COLUMNS_T} FROM tracks t
             JOIN (SELECT track_id, max(id) AS latest FROM play_history GROUP BY track_id) h
               ON h.track_id = t.id
             ORDER BY h.latest DESC
             LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit], row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}
