//! The Catalog: the app's local SQLite database.

use crate::{Result, SampleRow};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

const LIBRARY_ROOT: &str = "library_root";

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

    pub fn library_root(&self) -> Result<Option<PathBuf>> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [LIBRARY_ROOT],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value.map(PathBuf::from))
    }

    /// Set the Library Root. A different root drops the old root's Samples,
    /// whose paths no longer mean anything, until the next Rescan.
    pub fn set_library_root(&self, root: &Path) -> Result<()> {
        if self.library_root()?.as_deref() == Some(root) {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![LIBRARY_ROOT, root.to_string_lossy()],
        )?;
        tx.execute("DELETE FROM samples", [])?;
        tx.commit()?;
        Ok(())
    }
}
