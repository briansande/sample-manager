//! User Tags: Tags the user applies to Samples, one at a time or in bulk, or
//! that an Import file adds. They are kept in the Catalog's tags table, keyed
//! by Sample identity, beside the Auto Tags; a Rescan regenerates only the
//! Auto Tags, so nothing automatic ever changes or removes a User Tag.

use crate::catalog::checked_with_notes;
use crate::{Core, Error, Result, RowSelection};
use rusqlite::{params, params_from_iter, types::Value, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Which Samples a bulk Tag command applies to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TagTarget {
    /// These Samples, by identity.
    Samples { ids: Vec<String> },
    /// The checked Samples, with every note of a joined Multisample.
    Checked,
    /// Every Sample with a Version inside this folder, at any depth: a full
    /// path inside the Library Root or a path relative to it.
    Folder { path: PathBuf },
    /// Every Sample of this Pack, by name (as in `SampleRow::pack`).
    Pack { name: String },
    /// The Samples a Selection reaches.
    Selection { selection: RowSelection },
}

/// A User Tag and how many Samples of some set have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserTagCount {
    pub name: String,
    pub samples: usize,
}

impl Core {
    /// Add a User Tag to every Sample in `target`; returns how many did not
    /// have it yet. Fails, tagging none, if a named Sample is not in the Catalog.
    ///
    /// The name is trimmed, and if a Tag of that name ignoring case already
    /// exists the new one takes its spelling, so `Techno` and `techno` stay one Tag.
    pub fn add_user_tag(&self, tag: &str, target: &TagTarget) -> Result<usize> {
        let tag = self.tag_name(tag)?;
        if let Some((targeted, values)) = self.target_query(target)? {
            return self.execute_with_tag(
                &format!("INSERT OR IGNORE INTO tags (sample_id, name, source) SELECT id, ?, 'user' FROM ({targeted})"),
                &tag,
                values,
            );
        }
        self.for_each_sample(
            target,
            "INSERT OR IGNORE INTO tags (sample_id, name, source) VALUES (?1, ?2, 'user')",
            &tag,
        )
    }

    /// Remove a User Tag from every Sample in `target`; returns how many had
    /// it. The name is matched trimmed and ignoring case. Auto Tags are never
    /// removed.
    pub fn remove_user_tag(&self, tag: &str, target: &TagTarget) -> Result<usize> {
        if let Some((targeted, values)) = self.target_query(target)? {
            return self.execute_with_tag(
                &format!(
                    "DELETE FROM tags WHERE name = ? COLLATE NOCASE AND source = 'user'
                     AND sample_id IN (SELECT id FROM ({targeted}))"
                ),
                tag.trim(),
                values,
            );
        }
        self.for_each_sample(
            target,
            "DELETE FROM tags WHERE sample_id = ?1 AND name = ?2 COLLATE NOCASE AND source = 'user'",
            tag.trim(),
        )
    }

    /// The User Tags any Sample in `target` has, ordered by name ignoring
    /// case, each with how many of those Samples have it. Fails if a named
    /// Sample is not in the Catalog.
    pub fn user_tags_on(&self, target: &TagTarget) -> Result<Vec<UserTagCount>> {
        let count = |r: &rusqlite::Row| {
            Ok(UserTagCount {
                name: r.get(0)?,
                samples: r.get::<_, i64>(1)? as usize,
            })
        };
        if let Some((targeted, values)) = self.target_query(target)? {
            // One grouped query: thousands of Samples may be checked or selected.
            let mut stmt = self.catalog.conn.prepare(&format!(
                "SELECT MIN(t.name), COUNT(*) FROM ({targeted}) k
                 JOIN tags t ON t.sample_id = k.id AND t.source = 'user'
                 GROUP BY t.name COLLATE NOCASE ORDER BY t.name COLLATE NOCASE"
            ))?;
            let counts = stmt
                .query_map(params_from_iter(values.iter()), count)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            return Ok(counts);
        }
        let ids = self.tag_target(target)?;
        let mut stmt = self
            .catalog
            .conn
            .prepare_cached("SELECT name FROM tags WHERE sample_id = ?1 AND source = 'user'")?;
        let mut counts: BTreeMap<String, UserTagCount> = BTreeMap::new();
        for id in &ids {
            for name in stmt.query_map([id], |r| r.get::<_, String>(0))? {
                let name = name?;
                counts
                    .entry(name.to_lowercase())
                    .or_insert(UserTagCount { name, samples: 0 })
                    .samples += 1;
            }
        }
        Ok(counts.into_values().collect())
    }

    /// Every User Tag name some Sample in the Catalog has, ordered ignoring
    /// case: the names to suggest when adding a User Tag.
    pub fn user_tag_names(&self) -> Result<Vec<String>> {
        let mut stmt = self.catalog.conn.prepare(
            "SELECT MIN(t.name) FROM tags t JOIN samples s ON s.id = t.sample_id
             WHERE t.source = 'user'
             GROUP BY t.name COLLATE NOCASE ORDER BY t.name COLLATE NOCASE",
        )?;
        let names = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(names)
    }

    /// Run `sql` with (Sample id, `tag`) for every Sample in `target`, in one
    /// transaction; returns how many rows it changed.
    fn for_each_sample(&self, target: &TagTarget, sql: &str, tag: &str) -> Result<usize> {
        let ids = self.tag_target(target)?;
        let tx = self.catalog.conn.unchecked_transaction()?;
        let mut changed = 0;
        {
            let mut stmt = tx.prepare(sql)?;
            for id in &ids {
                changed += stmt.execute(params![id, tag])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The checked Samples or a Selection, which may be the whole Library, as
    /// a SELECT of their ids and its parameters; None for other targets. Fails
    /// if a Sample the Selection names is not in the Catalog.
    fn target_query(&self, target: &TagTarget) -> Result<Option<(String, Vec<Value>)>> {
        match target {
            TagTarget::Checked => Ok(Some((checked_with_notes(), Vec::new()))),
            TagTarget::Selection { selection } => {
                self.known_samples(&selection.samples)?;
                Ok(Some(self.catalog.selected_sample_ids(selection)?))
            }
            _ => Ok(None),
        }
    }

    /// Run `sql`, whose first parameter is `tag` and the rest `values`;
    /// returns how many rows it changed.
    fn execute_with_tag(&self, sql: &str, tag: &str, values: Vec<Value>) -> Result<usize> {
        let params = std::iter::once(Value::Text(tag.to_string())).chain(values);
        Ok(self.catalog.conn.execute(sql, params_from_iter(params))?)
    }

    /// `tag` trimmed, spelled as an existing Tag of the same name ignoring case.
    pub(crate) fn tag_name(&self, tag: &str) -> Result<String> {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(Error::BlankTagName);
        }
        let existing: Option<String> = self
            .catalog
            .conn
            .query_row(
                "SELECT name FROM tags WHERE name = ?1 COLLATE NOCASE
                 ORDER BY name = ?1 DESC LIMIT 1",
                [tag],
                |r| r.get(0),
            )
            .optional()?;
        Ok(existing.unwrap_or_else(|| tag.to_string()))
    }

    /// Identities of the Samples in `target`.
    fn tag_target(&self, target: &TagTarget) -> Result<Vec<String>> {
        match target {
            TagTarget::Samples { ids } => {
                for id in ids {
                    if self.catalog.sample(id)?.is_none() {
                        return Err(Error::UnknownSample(id.clone()));
                    }
                }
                Ok(ids.clone())
            }
            TagTarget::Checked => self.checked_samples(),
            TagTarget::Selection { selection } => self.selected_samples(selection),
            TagTarget::Folder { path } => {
                let folder = self.library_folder(path)?;
                // Paths inside `folder` sort from "folder/" up to (not
                // including) "folder0", '0' being the character after '/'.
                self.sample_ids(
                    "SELECT DISTINCT sample_id FROM versions
                     WHERE path >= ?1 || '/' AND path < ?1 || '0' ORDER BY sample_id",
                    &folder,
                )
            }
            TagTarget::Pack { name } => {
                self.sample_ids("SELECT id FROM samples WHERE pack = ?1 ORDER BY id", name)
            }
        }
    }

    pub(crate) fn sample_ids(&self, sql: &str, param: &str) -> Result<Vec<String>> {
        let mut stmt = self.catalog.conn.prepare(sql)?;
        let ids = stmt
            .query_map([param], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }
}
