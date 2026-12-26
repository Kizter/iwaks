//! SQLite storage for the track library.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use iwaks_core::track::Track;
use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

/// Schema v1: denormalized tracks table + FTS5 external-content index.
/// Albums/artists stay frontend-derived (grouping) — no join tables needed.
const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS tracks (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    path         TEXT    NOT NULL UNIQUE,
    title        TEXT    NOT NULL,
    artist       TEXT,
    album        TEXT,
    album_artist TEXT,
    genre        TEXT,
    year         INTEGER,
    track_no     INTEGER,
    disc_no      INTEGER,
    duration_ms  INTEGER NOT NULL DEFAULT 0,
    sample_rate  INTEGER,
    bit_depth    INTEGER,
    bitrate      INTEGER,
    format       TEXT    NOT NULL,
    file_size    INTEGER NOT NULL DEFAULT 0,
    modified_at  INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist);
CREATE INDEX IF NOT EXISTS idx_tracks_album  ON tracks(album);

CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(
    title, artist, album,
    content = 'tracks',
    content_rowid = 'id'
);

CREATE TRIGGER IF NOT EXISTS tracks_ai AFTER INSERT ON tracks BEGIN
    INSERT INTO tracks_fts(rowid, title, artist, album)
    VALUES (new.id, new.title, coalesce(new.artist, ''), coalesce(new.album, ''));
END;

CREATE TRIGGER IF NOT EXISTS tracks_ad AFTER DELETE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album)
    VALUES ('delete', old.id, old.title, coalesce(old.artist, ''), coalesce(old.album, ''));
END;

CREATE TRIGGER IF NOT EXISTS tracks_au AFTER UPDATE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album)
    VALUES ('delete', old.id, old.title, coalesce(old.artist, ''), coalesce(old.album, ''));
    INSERT INTO tracks_fts(rowid, title, artist, album)
    VALUES (new.id, new.title, coalesce(new.artist, ''), coalesce(new.album, ''));
END;
";

/// Schema v2: playlists (M4 slice 1). Track order lives in
/// `playlist_tracks.position`; the (playlist_id, track_id) primary key
/// dedupes entries. Foreign keys cascade deletes both ways.
const SCHEMA_V2: &str = "
CREATE TABLE IF NOT EXISTS playlists (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT    NOT NULL,
    m3u_path TEXT
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);

CREATE INDEX IF NOT EXISTS idx_playlist_tracks_pos ON playlist_tracks(playlist_id, position);
";

/// Schema v3: app settings + the album-art lookup cache.
///
/// `settings` is a plain key/value store so features can persist their own
/// flags without a migration each; values are text (`"true"` / `"false"`).
/// `cover_cache` stores a NULL `artwork_url` to remember "the provider has no
/// such album" so the lookup is not retried on every track.
const SCHEMA_V3: &str = "
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cover_cache (
    album_key   TEXT PRIMARY KEY,
    artwork_url TEXT
);
";

/// Schema v4: indexes backing the genre / decade filters (issue #20).
///
/// Purely additive — every existing database keeps its rows; the filters only
/// become usable because `genre` and `year` can now be narrowed by index
/// instead of scanned.
const SCHEMA_V4: &str = "
CREATE INDEX IF NOT EXISTS idx_tracks_genre ON tracks(genre);
CREATE INDEX IF NOT EXISTS idx_tracks_year  ON tracks(year);
";

/// Schema v5: when a track joined the library, and the play history (issue #35).
///
/// Rows from before v5 have no such date, so they take the file's own, capped at
/// now: a file dated in the future would sit on top of the list forever.
const SCHEMA_V5: &str = "
ALTER TABLE tracks ADD COLUMN added_at INTEGER NOT NULL DEFAULT 0;
UPDATE tracks SET added_at = min(modified_at, CAST(strftime('%s', 'now') AS INTEGER));

CREATE TABLE play_history (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id  INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    played_at INTEGER NOT NULL
);

CREATE INDEX idx_play_history_track ON play_history(track_id);
";

/// Schema v6: repos and installed extensions (issue #44).
///
/// `extensions.repo_url` is not a foreign key: removing a repo leaves what was
/// installed from it in place.
const SCHEMA_V6: &str = "
CREATE TABLE repos (
    url      TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    registry TEXT NOT NULL
);

CREATE TABLE extensions (
    id       TEXT PRIMARY KEY,
    repo_url TEXT    NOT NULL,
    manifest TEXT    NOT NULL,
    icon     BLOB,
    enabled  INTEGER NOT NULL,
    script   TEXT    NOT NULL,
    storage  TEXT    NOT NULL DEFAULT '{}'
);

CREATE TABLE extension_settings (
    extension_id TEXT NOT NULL REFERENCES extensions(id) ON DELETE CASCADE,
    key          TEXT NOT NULL,
    value        BLOB NOT NULL,
    PRIMARY KEY (extension_id, key)
);
";

/// Schema v7: downloads (issue #49).
///
/// The song is described here because its extension may be gone by the time it
/// is shown. `state` never says "downloading": that is known only while it
/// happens, so after a crash nothing here is wrong.
const SCHEMA_V7: &str = "
CREATE TABLE downloads (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    extension_id TEXT    NOT NULL,
    song_id      TEXT    NOT NULL,
    option_id    TEXT    NOT NULL,
    quality      TEXT    NOT NULL,
    title        TEXT    NOT NULL,
    artist       TEXT,
    album        TEXT,
    cover_url    TEXT,
    folder       TEXT    NOT NULL,
    state        TEXT    NOT NULL DEFAULT 'queued',
    error        TEXT,
    validator    TEXT,
    track_id     INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
    dismissed    INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_downloads_track ON downloads(track_id);
";

/// Schema v8: when a cover was looked up, so that "there is none" can be
/// asked again. Rows from before count as old.
const SCHEMA_V8: &str = "
ALTER TABLE cover_cache ADD COLUMN checked_at INTEGER NOT NULL DEFAULT 0;
";

/// Every step in order: `SCHEMAS[n]` takes a database from v`n` to v`n + 1`.
/// Released steps are frozen; a change to the schema is a new step.
const SCHEMAS: [&str; 8] = [
    SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6, SCHEMA_V7, SCHEMA_V8,
];
const LATEST_SCHEMA: i32 = SCHEMAS.len() as i32;

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("unsupported schema version {0} (this build supports v{LATEST_SCHEMA})")]
    UnsupportedSchema(i32),
    #[error("could not back up the library before updating it: {0}")]
    Backup(String),
}

impl LibraryError {
    /// Another connection is writing, for instance a scan; try again later.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Sql(e) if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy))
    }
}

/// Optional narrowing applied to every track query (issue #20).
///
/// Both fields are `None` for "no narrowing", which is what every existing
/// caller gets. `genre` is matched against the exact spelling the library
/// stores, so the predicate stays a plain equality and can use its index.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFilter {
    pub genre: Option<String>,
    /// Inclusive start of a decade — `Some(1990)` matches 1990–1999.
    pub decade: Option<i64>,
}

/// Order the track list is returned in (issue #21).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackSort {
    /// Artist → album → track number → title (the historical order).
    #[default]
    ArtistAlbum,
    Album,
    Title,
    /// Most recently added to the library first; files added together are
    /// ordered by their own date.
    Added,
    Longest,
}

/// Column list shared by every track query.
pub(crate) const TRACK_COLUMNS: &str =
    "id, path, title, artist, album, album_artist, genre, year, \
     track_no, disc_no, duration_ms, sample_rate, bit_depth, bitrate, format, \
     file_size, modified_at";
/// Same list for the FTS join, where the bare names would be ambiguous.
pub(crate) const TRACK_COLUMNS_T: &str =
    "t.id, t.path, t.title, t.artist, t.album, t.album_artist, \
     t.genre, t.year, t.track_no, t.disc_no, t.duration_ms, t.sample_rate, t.bit_depth, \
     t.bitrate, t.format, t.file_size, t.modified_at";
/// The browse order, kept identical to the pre-v4 `all_tracks` query.
const ORDER_ARTIST_ALBUM: &str =
    "lower(coalesce(artist, '')), lower(coalesce(album, '')), track_no IS NULL, \
     track_no, lower(title)";

impl TrackSort {
    /// `ORDER BY` body, `alias`-prefixed for the FTS join (where bare column
    /// names would be ambiguous against `tracks_fts`).
    pub(crate) fn order_by(self, alias: &str) -> String {
        let col = |name: &str| {
            if alias.is_empty() {
                name.to_string()
            } else {
                format!("{alias}.{name}")
            }
        };
        match self {
            Self::ArtistAlbum => {
                if alias.is_empty() {
                    ORDER_ARTIST_ALBUM.to_string()
                } else {
                    format!(
                        "lower(coalesce({}, '')), lower(coalesce({}, '')), {} IS NULL, {}, lower({})",
                        col("artist"),
                        col("album"),
                        col("track_no"),
                        col("track_no"),
                        col("title")
                    )
                }
            }
            Self::Album => format!(
                "{0} IS NULL, lower({0}), {1}, {2}, lower({3})",
                col("album"),
                col("disc_no"),
                col("track_no"),
                col("title")
            ),
            Self::Title => format!("lower({})", col("title")),
            Self::Added => format!(
                "{} DESC, {} DESC, lower({})",
                col("added_at"),
                col("modified_at"),
                col("title")
            ),
            Self::Longest => format!("{} DESC, lower({})", col("duration_ms"), col("title")),
        }
    }
}

impl TrackFilter {
    /// Append this filter's predicates (and their bound values) to a query
    /// under construction. Values are always bound, never interpolated.
    fn push_sql(&self, clauses: &mut Vec<String>, params: &mut Vec<Box<dyn rusqlite::ToSql>>) {
        if let Some(genre) = &self.genre {
            params.push(Box::new(genre.clone()));
            clauses.push(format!("genre = ?{}", params.len()));
        }
        if let Some(decade) = self.decade {
            let first = params.len() + 1;
            params.push(Box::new(decade));
            params.push(Box::new(decade + 10));
            clauses.push(format!("year >= ?{first} AND year < ?{}", first + 1));
        }
    }
}

/// A single SQLite connection to the library database (WAL mode).
/// Not `Sync` — open per thread / per call as needed.
#[derive(Debug)]
pub struct Library {
    conn: Connection,
}

impl Library {
    /// Open (creating + migrating) the library at `path`.
    /// Pass `":memory:"` for an ephemeral database (tests).
    pub fn open(path: &str) -> Result<Self, LibraryError> {
        if path != ":memory:" {
            let dir = Path::new(path).parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(dir)?;
        }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;

        migrate(&mut conn, path)?;
        // Cascade playlist entries / playlist rows when a track or playlist
        // is deleted from the library (scan pruning, playlist removal).
        conn.pragma_update(None, "foreign_keys", true)?;
        Ok(Library { conn })
    }

    pub(crate) fn transaction(&mut self) -> rusqlite::Result<rusqlite::Transaction<'_>> {
        self.conn.transaction()
    }

    /// Insert or update a track by its unique `path`. Returns the row id.
    ///
    /// Uniqueness is decided on the *normalized* path (lowercase, `/`⇄`\`), so
    /// a path that differs from the stored one only by case or separator
    /// updates the same row instead of inserting a duplicate.
    pub fn upsert_track(&mut self, t: &Track) -> Result<i64, LibraryError> {
        self.upsert_track_at(t, now_secs())
    }

    /// [`Self::upsert_track`] with an explicit "added" time (unix seconds). A
    /// scan passes one time for the whole pass, so its files count as added
    /// together. A track that is already stored keeps its original time.
    pub fn upsert_track_at(&mut self, t: &Track, added_at: i64) -> Result<i64, LibraryError> {
        self.rekey_normalized_path(&t.path)?;
        self.upsert_exact(t, added_at)
    }

    /// [`Self::upsert_track_at`] for a caller that knows that no stored path
    /// differs from this one only by case or separator. Finding that out takes
    /// a look at every row, which a scan cannot afford for each file.
    pub(crate) fn upsert_exact(&mut self, t: &Track, added_at: i64) -> Result<i64, LibraryError> {
        self.conn
            .prepare_cached(
                "INSERT INTO tracks
                    (path, title, artist, album, album_artist, genre, year, track_no,
                     disc_no, duration_ms, sample_rate, bit_depth, bitrate, format,
                     file_size, modified_at, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17)
                 ON CONFLICT(path) DO UPDATE SET
                     title = excluded.title, artist = excluded.artist,
                     album = excluded.album, album_artist = excluded.album_artist,
                     genre = excluded.genre, year = excluded.year,
                     track_no = excluded.track_no, disc_no = excluded.disc_no,
                     duration_ms = excluded.duration_ms, sample_rate = excluded.sample_rate,
                     bit_depth = excluded.bit_depth, bitrate = excluded.bitrate,
                     format = excluded.format, file_size = excluded.file_size,
                     modified_at = excluded.modified_at
                 RETURNING id",
            )?
            .query_row(
                rusqlite::params![
                    t.path,
                    t.title,
                    t.artist,
                    t.album,
                    t.album_artist,
                    t.genre,
                    t.year,
                    t.track_no,
                    t.disc_no,
                    t.duration_ms,
                    t.sample_rate,
                    t.bit_depth,
                    t.bitrate,
                    t.format,
                    t.file_size,
                    t.modified_at,
                    added_at
                ],
                |r| r.get(0),
            )
            .map_err(Into::into)
    }

    /// Move a stored row onto `path` when it already exists under a path that
    /// differs only by case or separator. Keeps the row id (and therefore any
    /// playlist membership) intact, so the following upsert updates it rather
    /// than inserting a duplicate.
    fn rekey_normalized_path(&mut self, path: &str) -> Result<(), LibraryError> {
        let id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM tracks
                 WHERE lower(replace(path, '\\', '/')) = lower(replace(?1, '\\', '/'))
                   AND path <> ?1",
                [path],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            self.conn
                .prepare("UPDATE tracks SET path = ?1 WHERE id = ?2")?
                .execute(rusqlite::params![path, id])?;
        }
        Ok(())
    }

    /// All tracks, sorted by artist → album → title (case-insensitive).
    pub fn all_tracks(&self) -> Result<Vec<Track>, LibraryError> {
        self.tracks_filtered(None, &TrackFilter::default(), TrackSort::default())
    }

    /// Tracks narrowed by `filter` and ordered by `sort`; `query` switches
    /// from the plain listing to FTS5 full-text search.
    ///
    /// Every value is bound, never interpolated, so a genre with a quote in it
    /// is just data. With no filter and the default sort this is exactly the
    /// historical `all_tracks` / `search` behaviour, including keeping FTS
    /// relevance as the order whenever the user has not asked for one.
    pub fn tracks_filtered(
        &self,
        query: Option<&str>,
        filter: &TrackFilter,
        sort: TrackSort,
    ) -> Result<Vec<Track>, LibraryError> {
        let mut clauses: Vec<String> = Vec::new();
        let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        let (from, columns, alias) = match query {
            Some(q) => {
                // A query that FTS cannot express (punctuation only) matches
                // nothing, exactly like the old `search` did.
                let Some(fts) = iwaks_core::fts::build_fts_query(q) else {
                    return Ok(Vec::new());
                };
                params.push(Box::new(fts));
                clauses.push("tracks_fts MATCH ?1".to_string());
                (
                    "tracks_fts f JOIN tracks t ON t.id = f.rowid",
                    TRACK_COLUMNS_T,
                    "t",
                )
            }
            None => ("tracks", TRACK_COLUMNS, ""),
        };
        filter.push_sql(&mut clauses, &mut params);

        let mut sql = format!("SELECT {columns} FROM {from}");
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY ");
        // Relevance wins only while the user has not picked an order.
        if query.is_some() && sort == TrackSort::default() {
            sql.push_str("rank");
        } else {
            sql.push_str(&sort.order_by(alias));
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Every genre present in the library, for the filter chips: distinct,
    /// blanks and `NULL` excluded, case-insensitively deduped on a spelling
    /// that is actually stored (so the value can be bound back as-is). `MIN`
    /// picks that spelling deterministically when the library holds e.g. both
    /// `Rock` and `rock`.
    pub fn genres(&self) -> Result<Vec<String>, LibraryError> {
        let mut stmt = self.conn.prepare(
            "SELECT MIN(genre) FROM tracks
             WHERE genre IS NOT NULL AND trim(genre) <> ''
             GROUP BY lower(genre)
             ORDER BY lower(genre)",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Decades that hold at least one dated track, newest first.
    pub fn decades(&self) -> Result<Vec<i64>, LibraryError> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT (year / 10) * 10 FROM tracks
             WHERE year IS NOT NULL AND year > 0
             ORDER BY 1 DESC",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Full-text search over title/artist/album. `query` is free-text user
    /// input; an empty/meaningless query yields an empty result (callers
    /// fall back to `all_tracks` when the input is blank).
    pub fn search(&self, query: &str) -> Result<Vec<Track>, LibraryError> {
        self.tracks_filtered(Some(query), &TrackFilter::default(), TrackSort::default())
    }

    /// Every stored (original path, modified_at, file_size) triple.
    pub fn existing_files(&self) -> Result<Vec<(String, i64, i64)>, LibraryError> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, modified_at, file_size FROM tracks")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Delete tracks by exact stored path. Returns number deleted.
    pub fn delete_tracks(&mut self, paths: &[String]) -> Result<usize, LibraryError> {
        let mut stmt = self.conn.prepare("DELETE FROM tracks WHERE path = ?1")?;
        let mut deleted = 0;
        for p in paths {
            deleted += stmt.execute([p])?;
        }
        Ok(deleted)
    }

    /// Wait until nothing else is writing, or fail when that takes too long.
    pub fn wait_for_writers(&mut self) -> Result<(), LibraryError> {
        self.conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?
            .commit()?;
        Ok(())
    }

    /// Where the file of a track is, or `None` when it left the library.
    pub fn track_path(&self, id: i64) -> Result<Option<String>, LibraryError> {
        Ok(self
            .conn
            .query_row("SELECT path FROM tracks WHERE id = ?1", [id], |r| r.get(0))
            .optional()?)
    }

    pub fn track_count(&self) -> Result<i64, LibraryError> {
        Ok(self
            .conn
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get(0))?)
    }

    /// Low-level access for power tooling and tests (e.g. schema checks).
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Mutable low-level access (crate-internal — used by playlist
    /// transactions today).
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn schema_version(conn: &Connection) -> rusqlite::Result<i32> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
}

/// Bring the database up to [`LATEST_SCHEMA`], all steps or none.
///
/// An existing file is backed up first, because an older Iwaks refuses a newer
/// schema and the backup is then the only way back.
fn migrate(conn: &mut Connection, path: &str) -> Result<(), LibraryError> {
    let version = schema_version(conn)?;
    if version == LATEST_SCHEMA {
        return Ok(());
    }
    if !(0..LATEST_SCHEMA).contains(&version) {
        return Err(LibraryError::UnsupportedSchema(version));
    }
    if version > 0 && path != ":memory:" {
        back_up(conn, path, version)?;
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Read again under the write lock: another connection may have got here first.
    let version = schema_version(&tx)?;
    for step in SCHEMAS.iter().skip(version as usize) {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", LATEST_SCHEMA.max(version))?;
    tx.commit()?;
    Ok(())
}

/// Copy the library to `<path>.v<version>.bak` next to it.
///
/// `VACUUM INTO` rather than a file copy: recent writes may still be in the
/// `-wal` file. The copy is finished under a temporary name, so an interrupted
/// one never replaces a good backup.
fn back_up(conn: &Connection, path: &str, version: i32) -> Result<(), LibraryError> {
    let failed = |e: &dyn std::fmt::Display| LibraryError::Backup(e.to_string());
    let target = format!("{path}.v{version}.bak");
    // Unique per attempt: several threads can open the library at once.
    static ATTEMPT: AtomicU32 = AtomicU32::new(0);
    let partial = format!(
        "{target}.{}-{}.tmp",
        std::process::id(),
        ATTEMPT.fetch_add(1, Ordering::Relaxed)
    );
    let _ = std::fs::remove_file(&partial);
    let copied = conn
        .execute("VACUUM INTO ?1", [&partial])
        .and_then(|_| schema_version(&Connection::open(&partial)?));
    match copied {
        Ok(v) if v == version => std::fs::rename(&partial, &target).map_err(|e| failed(&e)),
        // Another connection migrated in the meantime and made its own backup.
        Ok(_) => {
            let _ = std::fs::remove_file(&partial);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(failed(&e))
        }
    }
}

pub(crate) fn row_to_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        album_artist: row.get(5)?,
        genre: row.get(6)?,
        year: row.get(7)?,
        track_no: row.get(8)?,
        disc_no: row.get(9)?,
        duration_ms: row.get(10)?,
        sample_rate: row.get(11)?,
        bit_depth: row.get(12)?,
        bitrate: row.get(13)?,
        format: row.get(14)?,
        file_size: row.get(15)?,
        modified_at: row.get(16)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDb(PathBuf);
    impl TempDb {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("iwaks-migrate-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDb(dir)
        }
        fn path(&self) -> String {
            self.0.join("iwaks.db").to_string_lossy().to_string()
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
                .collect();
            names.sort();
            names
        }
    }
    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A database exactly as the build that shipped `version` left it, with two
    /// tracks. The connection is returned open, so its writes are still in the
    /// `-wal` file.
    fn old_database(path: &str, version: usize) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        for step in &SCHEMAS[..version] {
            conn.execute_batch(step).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO tracks (path, title, artist, format, modified_at) VALUES
                ('/m/a.flac', 'Alpha', 'Ann', 'flac', 100),
                ('/m/b.flac', 'Bravo', 'Bob', 'flac', 99999999999);",
        )
        .unwrap();
        if version >= 2 {
            conn.execute_batch(
                "INSERT INTO playlists (name) VALUES ('Mix');
                 INSERT INTO playlist_tracks VALUES (1, 2, 0);",
            )
            .unwrap();
        }
        if version >= 3 {
            conn.execute_batch("INSERT INTO settings VALUES ('ui.theme', 'dark');")
                .unwrap();
        }
        conn.pragma_update(None, "user_version", version as i32)
            .unwrap();
        conn
    }

    #[test]
    fn every_older_database_opens_with_its_data() {
        for version in 1..SCHEMAS.len() {
            let tmp = TempDb::new(&format!("v{version}"));
            drop(old_database(&tmp.path(), version));

            let lib = Library::open(&tmp.path()).unwrap();
            assert_eq!(schema_version(lib.conn()).unwrap(), LATEST_SCHEMA);
            assert_eq!(lib.track_count().unwrap(), 2, "v{version} tracks");
            assert_eq!(lib.search("bravo").unwrap().len(), 1, "v{version} search");
            if version >= 2 {
                let mix = lib.get_playlist_tracks(1).unwrap().unwrap();
                assert_eq!(mix[0].title, "Bravo", "v{version} playlist");
            }
            if version >= 3 {
                assert_eq!(lib.setting("ui.theme").unwrap().as_deref(), Some("dark"));
            }
            assert!(lib.recently_played(10).unwrap().is_empty());
        }
    }

    #[test]
    fn older_tracks_take_the_file_date_but_never_a_future_one() {
        let tmp = TempDb::new("backfill");
        drop(old_database(&tmp.path(), 4));
        let lib = Library::open(&tmp.path()).unwrap();
        let added = |title: &str| -> i64 {
            lib.conn()
                .query_row(
                    "SELECT added_at FROM tracks WHERE title = ?1",
                    [title],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(added("Alpha"), 100);
        assert!((1..=now_secs()).contains(&added("Bravo")));
    }

    #[test]
    fn the_backup_is_a_complete_v4_database() {
        let tmp = TempDb::new("backup");
        let still_open = old_database(&tmp.path(), 4);
        Library::open(&tmp.path()).unwrap();
        drop(still_open);

        assert_eq!(tmp.files(), ["iwaks.db", "iwaks.db.v4.bak"]);
        let backup = Connection::open(format!("{}.v4.bak", tmp.path())).unwrap();
        assert_eq!(schema_version(&backup).unwrap(), 4, "0.3.0 accepts it");
        let tracks: i64 = backup
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tracks, 2, "including writes that were still in the WAL");
        let found: i64 = backup
            .query_row(
                "SELECT count(*) FROM tracks_fts WHERE tracks_fts MATCH 'alpha'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, 1, "search index intact");
    }

    #[test]
    fn a_new_library_needs_no_backup() {
        let tmp = TempDb::new("fresh");
        drop(Library::open(&tmp.path()).unwrap());
        drop(Library::open(&tmp.path()).unwrap());
        assert_eq!(tmp.files(), ["iwaks.db"]);
    }

    #[test]
    fn without_a_backup_the_library_is_left_alone() {
        let tmp = TempDb::new("no-backup");
        drop(old_database(&tmp.path(), 4));
        // A folder in the way makes the final rename fail.
        std::fs::create_dir(format!("{}.v4.bak", tmp.path())).unwrap();

        let err = Library::open(&tmp.path()).unwrap_err();
        assert!(matches!(err, LibraryError::Backup(_)), "{err}");
        let conn = Connection::open(tmp.path()).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 4, "not migrated");
    }

    #[test]
    fn a_failed_step_leaves_the_old_version_untouched() {
        let tmp = TempDb::new("rollback");
        let conn = old_database(&tmp.path(), 4);
        // Makes v5 fail after it has already added its column.
        conn.execute_batch("CREATE TABLE play_history (x);")
            .unwrap();
        drop(conn);

        assert!(Library::open(&tmp.path()).is_err());
        let conn = Connection::open(tmp.path()).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 4);
        assert!(
            conn.prepare("SELECT added_at FROM tracks").is_err(),
            "the half-applied column is gone"
        );
    }

    #[test]
    fn connections_racing_to_migrate_all_succeed() {
        let tmp = TempDb::new("race");
        drop(old_database(&tmp.path(), 4));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let path = tmp.path();
                std::thread::spawn(move || Library::open(&path).unwrap().track_count().unwrap())
            })
            .collect();
        for t in threads {
            assert_eq!(t.join().unwrap(), 2);
        }
        let backup = Connection::open(format!("{}.v4.bak", tmp.path())).unwrap();
        assert_eq!(schema_version(&backup).unwrap(), 4);
    }
}
