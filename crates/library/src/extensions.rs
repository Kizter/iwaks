//! Rows for repos and installed extensions (issue #44).
//!
//! Only storage: `iwaks-extensions` decides what may be put here and what the
//! JSON in it means. An extension's code lives in the database too, so replacing
//! it is one transaction and a failed update leaves the old version whole.

use rusqlite::{params, OptionalExtension, Row};

use crate::db::{Library, LibraryError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRow {
    pub url: String,
    pub name: String,
    /// The registry as last downloaded.
    pub registry: String,
}

/// An installed extension, without its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionRow {
    pub id: String,
    pub repo_url: String,
    pub manifest: String,
    pub icon: Option<Vec<u8>>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionCode {
    pub script: String,
    /// What the extension stored itself, as JSON.
    pub storage: String,
}

fn extension_row(row: &Row<'_>) -> rusqlite::Result<ExtensionRow> {
    Ok(ExtensionRow {
        id: row.get(0)?,
        repo_url: row.get(1)?,
        manifest: row.get(2)?,
        icon: row.get(3)?,
        enabled: row.get(4)?,
    })
}

const EXTENSION_COLUMNS: &str = "id, repo_url, manifest, icon, enabled";

impl Library {
    /// Repos in the order they were added.
    pub fn repos(&self) -> Result<Vec<RepoRow>, LibraryError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT url, name, registry FROM repos ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| {
            Ok(RepoRow {
                url: row.get(0)?,
                name: row.get(1)?,
                registry: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Add a repo, or replace what is known about it.
    pub fn save_repo(&self, repo: &RepoRow) -> Result<(), LibraryError> {
        self.conn().execute(
            "INSERT INTO repos (url, name, registry) VALUES (?1, ?2, ?3)
             ON CONFLICT(url) DO UPDATE SET name = excluded.name, registry = excluded.registry",
            params![repo.url, repo.name, repo.registry],
        )?;
        Ok(())
    }

    /// Extensions installed from it stay.
    pub fn remove_repo(&self, url: &str) -> Result<(), LibraryError> {
        self.conn()
            .execute("DELETE FROM repos WHERE url = ?1", [url])?;
        Ok(())
    }

    pub fn extensions(&self) -> Result<Vec<ExtensionRow>, LibraryError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {EXTENSION_COLUMNS} FROM extensions ORDER BY rowid"
        ))?;
        let rows = stmt.query_map([], extension_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn extension(&self, id: &str) -> Result<Option<ExtensionRow>, LibraryError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {EXTENSION_COLUMNS} FROM extensions WHERE id = ?1"),
                [id],
                extension_row,
            )
            .optional()?)
    }

    pub fn extension_code(&self, id: &str) -> Result<Option<ExtensionCode>, LibraryError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT script, storage FROM extensions WHERE id = ?1",
                [id],
                |row| {
                    Ok(ExtensionCode {
                        script: row.get(0)?,
                        storage: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Install or update, all or nothing. An update keeps the extension's
    /// storage, whether it is enabled, and the settings named in `keep`.
    pub fn install_extension(
        &mut self,
        row: &ExtensionRow,
        script: &str,
        keep: &[String],
    ) -> Result<(), LibraryError> {
        let tx = self.transaction()?;
        tx.execute(
            "INSERT INTO extensions (id, repo_url, manifest, icon, enabled, script)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET repo_url = excluded.repo_url,
                 manifest = excluded.manifest, icon = excluded.icon, script = excluded.script",
            params![
                row.id,
                row.repo_url,
                row.manifest,
                row.icon,
                row.enabled,
                script
            ],
        )?;
        tx.execute(
            "DELETE FROM extension_settings
             WHERE extension_id = ?1 AND key NOT IN (SELECT value FROM json_each(?2))",
            params![row.id, serde_json::to_string(keep)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE extensions SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        Ok(())
    }

    /// Remove an extension with its settings and storage.
    pub fn remove_extension(&self, id: &str) -> Result<(), LibraryError> {
        self.conn()
            .execute("DELETE FROM extensions WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn save_extension_storage(&self, id: &str, storage: &str) -> Result<(), LibraryError> {
        self.conn().execute(
            "UPDATE extensions SET storage = ?2 WHERE id = ?1",
            params![id, storage],
        )?;
        Ok(())
    }

    pub fn extension_settings(&self, id: &str) -> Result<Vec<(String, Vec<u8>)>, LibraryError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT key, value FROM extension_settings WHERE extension_id = ?1")?;
        let rows = stmt.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `None` removes the value.
    pub fn set_extension_setting(
        &self,
        id: &str,
        key: &str,
        value: Option<&[u8]>,
    ) -> Result<(), LibraryError> {
        match value {
            Some(value) => self.conn().execute(
                "INSERT INTO extension_settings (extension_id, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT(extension_id, key) DO UPDATE SET value = excluded.value",
                params![id, key, value],
            )?,
            None => self.conn().execute(
                "DELETE FROM extension_settings WHERE extension_id = ?1 AND key = ?2",
                [id, key],
            )?,
        };
        Ok(())
    }
}
