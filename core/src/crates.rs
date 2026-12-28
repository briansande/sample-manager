//! Crates: named, user-curated sets of Samples. Membership is kept in the
//! Catalog, keyed by Sample identity, so it survives Rescans; a member that a
//! Rescan no longer finds stays in the Crate, flagged, until it returns or the
//! user removes it. The folder an Upload gives a Crate on the Card is kept here too.
//! Crates never touch the Library or the Card.

use crate::catalog::{taken_from_multisamples, taken_from_pack};
use crate::{Core, Error, Result, RowSelection, SampleRow, SoundType};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A Crate as listed in the Crate panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Crate {
    /// Stable while the Crate exists; commands address a Crate by it.
    pub id: i64,
    pub name: String,
    /// Its folder on the Card, whatever the Crate is called now; `None` before
    /// its first Upload.
    pub folder: Option<String>,
    /// How many Samples the Crate holds, including any missing from the
    /// Library. A joined Multisample counts as one.
    pub sample_count: usize,
}

/// One member of a Crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrateSample {
    /// The Sample's identity, as in [`SampleRow::id`].
    pub id: String,
    /// The Sample as the Library lists it, or `None` if the last Rescan did not
    /// find it.
    pub sample: Option<SampleRow>,
}

/// What adding a Selection to a Crate did, in Samples.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrateAddition {
    pub added: usize,
    pub already_in: usize,
}

/// The Samples of one Sound Type that adding a whole Pack-group to a Crate takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackSoundType {
    pub sound_type: SoundType,
    pub samples: usize,
    /// How many of those the Crate asked about holds.
    pub already_in: usize,
}

pub(crate) fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    // folder: the Crate's in the Managed Folder, fixed at its first Upload.
    conn.execute_batch(
        "-- User choices: kept across Rescans, keyed by Sample identity.
        CREATE TABLE IF NOT EXISTS crates (
            id   INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            folder TEXT
        );
        CREATE TABLE IF NOT EXISTS crate_samples (
            crate_id  INTEGER NOT NULL,
            sample_id TEXT NOT NULL,
            PRIMARY KEY (crate_id, sample_id)
        );
        -- Crates whose folder the running Upload fixed. Temporary, so after a
        -- crash those folders stay fixed: there may be files in them.
        CREATE TEMP TABLE IF NOT EXISTS new_folders (
            crate_id INTEGER PRIMARY KEY
        );",
    )?;
    let has_folder: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('crates') WHERE name = 'folder')",
        [],
        |r| r.get(0),
    )?;
    if !has_folder {
        conn.execute_batch("ALTER TABLE crates ADD COLUMN folder TEXT")?;
    }
    Ok(())
}

/// A Crate's name, and its folder on the Card once an Upload has fixed it.
pub(crate) fn name_and_folder(conn: &Connection, id: i64) -> Result<(String, Option<String>)> {
    conn.query_row("SELECT name, folder FROM crates WHERE id = ?1", [id], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .optional()?
    .ok_or(Error::UnknownCrate(id))
}

pub(crate) fn folders_in_use(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT folder FROM crates WHERE folder IS NOT NULL")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// Fix the folders of the Crates an Upload is about to put files in.
pub(crate) fn fix_folders<'a>(
    conn: &Connection,
    folders: impl Iterator<Item = (i64, &'a str)>,
) -> Result<()> {
    conn.execute("DELETE FROM new_folders", [])?;
    for (id, folder) in folders {
        let fixed = conn.execute(
            "UPDATE crates SET folder = ?1 WHERE id = ?2 AND folder IS NULL",
            params![folder, id],
        )?;
        if fixed == 1 {
            conn.execute("INSERT INTO new_folders (crate_id) VALUES (?1)", [id])?;
        }
    }
    Ok(())
}

/// At the end of an Upload, take back the folders it fixed for these Crates.
/// One deleted or Restored since has nothing to take back, whatever its id is.
pub(crate) fn release_new_folders(conn: &Connection, crates: &HashSet<i64>) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for id in crates {
        tx.execute(
            "UPDATE crates SET folder = NULL
             WHERE id = ?1 AND id IN (SELECT crate_id FROM new_folders)",
            [id],
        )?;
    }
    tx.execute("DELETE FROM new_folders", [])?;
    tx.commit()?;
    Ok(())
}

/// See [`crate::catalog::settle_joined`].
pub(crate) fn settle_joined(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "INSERT OR IGNORE INTO crate_samples (crate_id, sample_id)
         SELECT m.crate_id, j.stand_in_id
         FROM crate_samples m CROSS JOIN joined_notes j ON j.sample_id = m.sample_id;
         DELETE FROM crate_samples WHERE sample_id IN (
            SELECT sample_id FROM joined_notes WHERE sample_id <> stand_in_id);",
    )
}

/// In every Crate, replace the stand-in note of each of these Multisamples, by
/// id, that is no longer joined with the notes adding it takes now.
pub(crate) fn split_joined(conn: &Connection, multisamples: &[String]) -> rusqlite::Result<()> {
    let ids = serde_json::to_string(multisamples).expect("strings serialise");
    let taken = taken_from_multisamples();
    let stood_in: Vec<(i64, String, String)> = conn
        .prepare(
            "SELECT m.crate_id, m.sample_id, n.multisample_id
             FROM crate_samples m JOIN multisample_notes n ON n.sample_id = m.sample_id
             WHERE n.multisample_id IN (SELECT value FROM json_each(?1))
                AND n.sample_id NOT IN (SELECT sample_id FROM joined_notes)",
        )?
        .query_map([&ids], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if stood_in.is_empty() {
        return Ok(());
    }
    let mut taken_by_multisample: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare(&taken)?;
    let mut rows = stmt.query([&ids])?;
    while let Some(r) = rows.next()? {
        let notes = taken_by_multisample.entry(r.get(1)?).or_default();
        notes.push(r.get(0)?);
    }
    for (crate_id, stand_in, multisample) in &stood_in {
        conn.execute(
            "DELETE FROM crate_samples WHERE crate_id = ?1 AND sample_id = ?2",
            params![crate_id, stand_in],
        )?;
        for note in taken_by_multisample.get(multisample).into_iter().flatten() {
            conn.execute(
                "INSERT OR IGNORE INTO crate_samples (crate_id, sample_id) VALUES (?1, ?2)",
                params![crate_id, note],
            )?;
        }
    }
    Ok(())
}

/// Identities of a Crate's Samples, in order, in the Library or not.
pub(crate) fn member_ids(conn: &Connection, id: i64) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT sample_id FROM crate_samples WHERE crate_id = ?1 ORDER BY sample_id")?
        .query_map([id], |r| r.get(0))?
        .collect()
}

/// Every Sample identity in some Crate, in the Library or not.
pub(crate) const CRATE_MEMBER_IDS: &str = "SELECT sample_id FROM crate_samples";

/// The id of the Crate named `name` ignoring case, creating it if there is
/// none; and whether it was created.
pub(crate) fn find_or_create_crate(conn: &Connection, name: &str) -> Result<(i64, bool)> {
    let name = crate_name(name)?;
    let existing = conn
        .query_row(
            "SELECT id FROM crates WHERE name = ?1 COLLATE NOCASE",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok((id, false));
    }
    conn.execute("INSERT INTO crates (name) VALUES (?1)", [name])?;
    Ok((conn.last_insert_rowid(), true))
}

/// Add a Sample to a Crate unless it is in it already; returns whether it was added.
pub(crate) fn add_crate_sample(conn: &Connection, crate_id: i64, sample_id: &str) -> Result<bool> {
    Ok(conn.execute(
        "INSERT OR IGNORE INTO crate_samples (crate_id, sample_id) VALUES (?1, ?2)",
        params![crate_id, sample_id],
    )? == 1)
}

/// A Crate as kept in a Backup: its Samples by identity, in the Library or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CrateContents {
    pub name: String,
    /// Its folder on the Card; `None` before its first Upload, and in Backups
    /// made before Crates had folders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub samples: Vec<String>,
}

/// Every Crate with its Samples, oldest Crate first.
pub(crate) fn all_crates(conn: &Connection) -> rusqlite::Result<Vec<CrateContents>> {
    conn.prepare("SELECT id, name, folder FROM crates ORDER BY id")?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?)))?
        .map(|row| {
            let (id, name, folder) = row?;
            Ok(CrateContents {
                name,
                folder,
                samples: member_ids(conn, id)?,
            })
        })
        .collect()
}

pub(crate) fn replace_crates(conn: &Connection, crates: &[CrateContents]) -> Result<()> {
    conn.execute_batch("DELETE FROM crate_samples; DELETE FROM crates; DELETE FROM new_folders;")?;
    for c in crates {
        conn.execute(
            "INSERT INTO crates (name, folder) VALUES (?1, ?2)",
            params![c.name, c.folder],
        )?;
        let id = conn.last_insert_rowid();
        for sample in &c.samples {
            add_crate_sample(conn, id, sample)?;
        }
    }
    Ok(())
}

/// A Crate name with surrounding spaces removed; it may not be blank.
pub(crate) fn crate_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::BlankCrateName);
    }
    Ok(name)
}

impl Core {
    /// Create an empty Crate. Names are unique, ignoring case.
    pub fn create_crate(&self, name: &str) -> Result<Crate> {
        let name = crate_name(name)?;
        self.ensure_crate_name_free(name, None)?;
        self.catalog
            .conn
            .execute("INSERT INTO crates (name) VALUES (?1)", [name])?;
        Ok(Crate {
            id: self.catalog.conn.last_insert_rowid(),
            name: name.to_string(),
            folder: None,
            sample_count: 0,
        })
    }

    /// Rename a Crate. Its Samples stay in it, and it keeps the folder on the
    /// Card its first Upload gave it, as M8 songs refer to the files there.
    pub fn rename_crate(&self, id: i64, name: &str) -> Result<()> {
        self.ensure_crate(id)?;
        let name = crate_name(name)?;
        self.ensure_crate_name_free(name, Some(id))?;
        self.catalog.conn.execute(
            "UPDATE crates SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        Ok(())
    }

    /// Delete a Crate. Its Samples stay in the Library and in other Crates.
    pub fn delete_crate(&self, id: i64) -> Result<()> {
        self.ensure_crate(id)?;
        let tx = self.catalog.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM crate_samples WHERE crate_id = ?1", [id])?;
        tx.execute("DELETE FROM crates WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM new_folders WHERE crate_id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Every Crate, ordered by name ignoring case.
    pub fn list_crates(&self) -> Result<Vec<Crate>> {
        let mut stmt = self.catalog.conn.prepare(
            "SELECT c.id, c.name, c.folder, COUNT(m.sample_id) FROM crates c
             LEFT JOIN crate_samples m ON m.crate_id = c.id
             GROUP BY c.id ORDER BY c.name, c.id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Crate {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    folder: r.get(2)?,
                    sample_count: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Add Samples to a Crate by identity; ones already in it are left as they
    /// are. Fails, adding none of them, if any is not in the Catalog.
    pub fn add_to_crate(&self, id: i64, sample_ids: &[String]) -> Result<()> {
        self.ensure_crate(id)?;
        let tx = self.catalog.conn.unchecked_transaction()?;
        for sample_id in sample_ids {
            if self.catalog.sample(sample_id)?.is_none() {
                return Err(Error::UnknownSample(sample_id.clone()));
            }
            add_crate_sample(&tx, id, &self.catalog.member_id(sample_id)?)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Add every Sample a Selection takes (see [`RowSelection`]) to a Crate;
    /// ones already in it are left as they are. Fails, adding none, if a named
    /// Sample is not in the Catalog.
    pub fn add_selected_to_crate(
        &self,
        id: i64,
        selection: &RowSelection,
    ) -> Result<CrateAddition> {
        self.ensure_crate(id)?;
        self.known_samples(&selection.samples)?;
        self.add_ids(id, self.catalog.taken_sample_ids(selection)?)
    }

    /// What adding a whole Pack-group, by its path, to a Crate would take, by
    /// Sound Type in their fixed order; `into` is the Crate, or `None` for a new one.
    pub fn pack_sound_types(
        &self,
        pack_group: &str,
        into: Option<i64>,
    ) -> Result<Vec<PackSoundType>> {
        self.ensure_pack(pack_group)?;
        if let Some(id) = into {
            self.ensure_crate(id)?;
        }
        let (taken, mut values) = taken_from_pack(pack_group);
        values.push(into.map_or(Value::Null, Value::Integer));
        let counts: HashMap<String, (usize, usize)> = self
            .catalog
            .conn
            .prepare(&format!(
                "SELECT sound_type, COUNT(*), COUNT(m.sample_id) FROM ({taken}) t
                 LEFT JOIN crate_samples m ON m.sample_id = t.id AND m.crate_id = ?
                 GROUP BY sound_type"
            ))?
            .query_map(params_from_iter(values.iter()), |r| {
                Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(SoundType::ALL
            .into_iter()
            .filter_map(|sound_type| {
                let (samples, already_in) = *counts.get(sound_type.as_str())?;
                Some(PackSoundType {
                    sound_type,
                    samples,
                    already_in,
                })
            })
            .collect())
    }

    /// Create a Crate holding a whole Pack-group, by its path, but for the
    /// Sound Types in `leave_out`. Of each Multisample it takes what its row
    /// does (see [`RowSelection`]); leaving one of those notes out never brings
    /// in another in its place. Creates none if the name is refused.
    pub fn create_crate_from_pack(
        &self,
        name: &str,
        pack_group: &str,
        leave_out: &[SoundType],
    ) -> Result<Crate> {
        let tx = self.catalog.conn.unchecked_transaction()?;
        let mut created = self.create_crate(name)?;
        created.sample_count = self
            .add_pack_to_crate(created.id, pack_group, leave_out)?
            .added;
        tx.commit()?;
        Ok(created)
    }

    /// Add to a Crate what [`Core::create_crate_from_pack`] would put in a new
    /// one; Samples already in it are left as they are.
    pub fn add_pack_to_crate(
        &self,
        id: i64,
        pack_group: &str,
        leave_out: &[SoundType],
    ) -> Result<CrateAddition> {
        self.ensure_crate(id)?;
        self.ensure_pack(pack_group)?;
        let (taken, mut values) = taken_from_pack(pack_group);
        let leave_out = serde_json::to_string(leave_out).expect("Sound Types serialise");
        values.push(Value::Text(leave_out));
        let included = format!(
            "SELECT id FROM ({taken})
             WHERE sound_type NOT IN (SELECT value FROM json_each(?))"
        );
        self.add_ids(id, (included, values))
    }

    /// Add the checked Samples to a Crate. The checks stay as they are.
    pub fn add_checked_to_crate(&self, id: i64) -> Result<()> {
        let checked = self.checked_samples()?;
        self.add_to_crate(id, &checked)
    }

    /// Remove Samples from a Crate by identity, whether or not they are still
    /// in the Library; ones not in it are ignored.
    pub fn remove_from_crate(&self, id: i64, sample_ids: &[String]) -> Result<()> {
        self.ensure_crate(id)?;
        let tx = self.catalog.conn.unchecked_transaction()?;
        for sample_id in sample_ids {
            tx.execute(
                "DELETE FROM crate_samples WHERE crate_id = ?1 AND sample_id = ?2",
                params![id, self.catalog.member_id(sample_id)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A Crate's Samples, ordered by id, each with its Library row unless the
    /// last Rescan did not find it.
    pub fn crate_samples(&self, id: i64) -> Result<Vec<CrateSample>> {
        self.ensure_crate(id)?;
        member_ids(&self.catalog.conn, id)?
            .into_iter()
            .map(|id| {
                Ok(CrateSample {
                    sample: self.catalog.sample(&id)?,
                    id,
                })
            })
            .collect()
    }

    /// Add every Sample a SELECT of identities gives, with its parameters.
    fn add_ids(&self, id: i64, (ids, mut values): (String, Vec<Value>)) -> Result<CrateAddition> {
        let conn = &self.catalog.conn;
        let count: usize = conn.query_row(
            &format!("SELECT COUNT(*) FROM ({ids})"),
            params_from_iter(values.iter()),
            |r| r.get(0),
        )?;
        values.insert(0, Value::Integer(id));
        let added = conn.execute(
            &format!(
                "INSERT OR IGNORE INTO crate_samples (crate_id, sample_id)
                 SELECT ?, id FROM ({ids})"
            ),
            params_from_iter(values.iter()),
        )?;
        Ok(CrateAddition {
            added,
            already_in: count - added,
        })
    }

    fn ensure_pack(&self, pack_group: &str) -> Result<()> {
        if !self.catalog.has_pack_group(pack_group)? {
            return Err(Error::UnknownPack(pack_group.to_string()));
        }
        Ok(())
    }

    fn ensure_crate(&self, id: i64) -> Result<()> {
        self.catalog
            .conn
            .query_row("SELECT 1 FROM crates WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .ok_or(Error::UnknownCrate(id))
    }

    /// Fails if another Crate than `except` has `name`, ignoring case.
    fn ensure_crate_name_free(&self, name: &str, except: Option<i64>) -> Result<()> {
        let taken = self
            .catalog
            .conn
            .query_row(
                "SELECT id FROM crates WHERE name = ?1 COLLATE NOCASE",
                [name],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|other| Some(other) != except);
        if taken {
            return Err(Error::CrateNameTaken(name.to_string()));
        }
        Ok(())
    }
}
