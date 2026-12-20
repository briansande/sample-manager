//! The Catalog: the app's local SQLite database.

use crate::{Result, SampleRow};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

const LIBRARY_ROOT: &str = "library_root";
const PREVIEW_VOLUME: &str = "preview_volume";
const DEFAULT_PREVIEW_VOLUME: f64 = 0.8;
const AUDIO_CACHE_LIMIT: &str = "audio_cache_limit";
const DEFAULT_AUDIO_CACHE_LIMIT: u64 = 500 * 1024 * 1024;

pub struct Catalog {
    conn: Connection,
}

impl Catalog {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS samples (
                path TEXT PRIMARY KEY,
                name TEXT NOT NULL
            );",
        )?;
        Ok(Catalog { conn })
    }

    /// Replace every Sample with the result of a full scan.
    pub fn replace_samples(&self, rows: &[SampleRow]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM samples", [])?;
        {
            let mut insert = tx.prepare("INSERT INTO samples (path, name) VALUES (?1, ?2)")?;
            for row in rows {
                insert.execute(params![row.path, row.name])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn samples(&self) -> Result<Vec<SampleRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, path FROM samples ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SampleRow {
                    name: r.get(0)?,
                    path: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The Sample at a Library-relative path, if the Catalog has one.
    pub fn sample(&self, path: &str) -> Result<Option<SampleRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT name, path FROM samples WHERE path = ?1",
                [path],
                |r| {
                    Ok(SampleRow {
                        name: r.get(0)?,
                        path: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn library_root(&self) -> Result<Option<PathBuf>> {
        Ok(self.setting(LIBRARY_ROOT)?.map(PathBuf::from))
    }

    pub fn preview_volume(&self) -> Result<f64> {
        Ok(self
            .setting(PREVIEW_VOLUME)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_PREVIEW_VOLUME))
    }

    pub fn set_preview_volume(&self, volume: f64) -> Result<()> {
        Self::set_setting(&self.conn, PREVIEW_VOLUME, &volume.to_string())
    }

    /// The most bytes of recently played audio kept locally.
    pub fn audio_cache_limit(&self) -> Result<u64> {
        Ok(self
            .setting(AUDIO_CACHE_LIMIT)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_AUDIO_CACHE_LIMIT))
    }

    pub fn set_audio_cache_limit(&self, bytes: u64) -> Result<()> {
        Self::set_setting(&self.conn, AUDIO_CACHE_LIMIT, &bytes.to_string())
    }

    /// Set the Library Root. A different root drops the old root's Samples,
    /// whose paths no longer mean anything, until the next Rescan.
    pub fn set_library_root(&self, root: &Path) -> Result<()> {
        if self.library_root()?.as_deref() == Some(root) {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        Self::set_setting(&tx, LIBRARY_ROOT, &root.to_string_lossy())?;
        tx.execute("DELETE FROM samples", [])?;
        tx.commit()?;
        Ok(())
    }
}
