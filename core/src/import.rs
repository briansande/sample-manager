//! Agent import: an Import file, written by an agent or script, that tags
//! Samples with Auto Tags and fills Crates. The format is documented in
//! `docs/import-format.md`.

use crate::{Core, Error, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- Imported Auto Tags, kept across Rescans by Sample identity; every
        -- Rescan adds them back to the tags table as Auto Tags.
        CREATE TABLE IF NOT EXISTS imported_tags (
            sample_id TEXT NOT NULL,
            name      TEXT NOT NULL,
            PRIMARY KEY (sample_id, name)
        ) WITHOUT ROWID;",
    )
}

/// Every Sample identity an Import file tagged, in the Library or not.
pub(crate) const IMPORTED_TAG_IDS: &str = "SELECT sample_id FROM imported_tags";

/// Add every imported Auto Tag of a Sample in the Catalog back to the tags
/// table, after a Rescan has rebuilt the Auto Tags.
pub(crate) fn restore_imported_tags(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "INSERT OR IGNORE INTO tags (sample_id, name, source)
         SELECT i.sample_id, i.name, 'auto' FROM imported_tags i
         JOIN samples s ON s.id = i.sample_id",
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportFile {
    #[serde(default)]
    tags: Vec<TagAssignment>,
    #[serde(default)]
    crates: Vec<CrateEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CrateEntry {
    name: String,
    samples: Vec<SampleRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagAssignment {
    #[serde(flatten)]
    sample: SampleRef,
    tags: Vec<String>,
}

/// How an Import file names a Sample: a path inside a Pack, or without `pack`
/// a Library-relative path of any of its Versions.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleRef {
    pack: Option<String>,
    path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportSummary {
    pub tags_added: usize,
    pub crates_created: Vec<String>,
    pub crate_samples_added: usize,
    /// The entries left out because they name no one Sample, in file order.
    pub unmatched: Vec<Unmatched>,
}

/// An Import file entry that names no Sample, or several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unmatched {
    pub pack: Option<String>,
    pub path: String,
    /// The Crate the entry was to go in; `None` for a tag assignment.
    pub crate_name: Option<String>,
    /// How many Samples the entry matches: 0, or more than one.
    pub matches: usize,
}

impl Core {
    /// Apply an Import file's contents, as `docs/import-format.md` describes.
    pub fn import(&self, json: &str) -> Result<ImportSummary> {
        let file: ImportFile =
            serde_json::from_str(json).map_err(|e| Error::BadImport(e.to_string()))?;
        let mut summary = ImportSummary::default();
        let tx = self.catalog.conn.unchecked_transaction()?;
        for assignment in &file.tags {
            let tags = assignment
                .tags
                .iter()
                .map(|tag| self.tag_name(tag))
                .collect::<Result<Vec<_>>>()?;
            let Some(id) = self.matched_sample(&assignment.sample, None, &mut summary)? else {
                continue;
            };
            for tag in &tags {
                tx.execute(
                    "INSERT OR IGNORE INTO imported_tags (sample_id, name) VALUES (?1, ?2)",
                    params![id, tag],
                )?;
                summary.tags_added += tx.execute(
                    "INSERT OR IGNORE INTO tags (sample_id, name, source) VALUES (?1, ?2, 'auto')",
                    params![id, tag],
                )?;
            }
        }
        for entry in &file.crates {
            let name = crate::crates::crate_name(&entry.name)?;
            let mut ids = Vec::new();
            for sample in &entry.samples {
                ids.extend(self.matched_sample(sample, Some(name), &mut summary)?);
            }
            if ids.is_empty() {
                continue;
            }
            let (crate_id, created) = crate::crates::find_or_create_crate(&tx, name)?;
            if created {
                summary.crates_created.push(name.to_string());
            }
            for id in &ids {
                if crate::crates::add_crate_sample(&tx, crate_id, id)? {
                    summary.crate_samples_added += 1;
                }
            }
        }
        tx.commit()?;
        Ok(summary)
    }

    /// [`Core::import`] the Import file at `path`.
    pub fn import_file(&self, path: &Path) -> Result<ImportSummary> {
        self.import(&std::fs::read_to_string(path)?)
    }

    /// The identity of the one Sample `sample` names, or `None` after noting
    /// it in `summary` as unmatched.
    fn matched_sample(
        &self,
        sample: &SampleRef,
        crate_name: Option<&str>,
        summary: &mut ImportSummary,
    ) -> Result<Option<String>> {
        let path = sample.path.replace('\\', "/");
        let ids = match &sample.pack {
            Some(pack) => {
                let inside = format!("{pack}/{path}");
                let suffix = format!("/{inside}");
                self.sample_ids("SELECT id FROM samples WHERE pack = ?1", pack)?
                    .into_iter()
                    .filter(|id| *id == inside || id.ends_with(&suffix))
                    .collect()
            }
            None => self.sample_ids("SELECT sample_id FROM versions WHERE path = ?1", &path)?,
        };
        if let [id] = ids.as_slice() {
            return Ok(Some(id.clone()));
        }
        summary.unmatched.push(Unmatched {
            pack: sample.pack.clone(),
            path: sample.path.clone(),
            crate_name: crate_name.map(str::to_string),
            matches: ids.len(),
        });
        Ok(None)
    }
}
