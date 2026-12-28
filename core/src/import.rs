//! Agent import: an Import file, written by an agent or script, that adds
//! User Tags to Samples and fills Crates. The format is documented in
//! `docs/import-format.md`.

use crate::auto_tagger::auto_tag;
use crate::{Core, Error, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Earlier versions kept imported Tags in their own table and as Auto Tags;
/// turn them into User Tags, once, dropping each Auto copy the Auto Tagger
/// would not make itself.
pub(crate) fn migrate_imported_tags(conn: &Connection) -> rusqlite::Result<()> {
    let has_table: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'imported_tags')",
        [],
        |r| r.get(0),
    )?;
    if has_table {
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "SELECT i.sample_id, i.name, s.pack,
                    s.id IN (SELECT sample_id FROM multisample_notes)
                 FROM imported_tags i
                 JOIN samples s ON s.id = i.sample_id",
            )?;
            let imported = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<Vec<(String, String, String, bool)>>>()?;
            for (id, name, pack, is_note) in imported {
                if !auto_tag(&id, &pack, is_note).tags.contains(&name) {
                    tx.execute(
                        "DELETE FROM tags WHERE sample_id = ?1 AND name = ?2 AND source = 'auto'",
                        params![id, name],
                    )?;
                }
            }
        }
        tx.execute_batch(
            "INSERT OR IGNORE INTO tags (sample_id, name, source)
             SELECT sample_id, name, 'user' FROM imported_tags;
             DROP TABLE imported_tags;",
        )?;
        tx.commit()?;
    }
    Ok(())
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
                summary.tags_added += tx.execute(
                    "INSERT OR IGNORE INTO tags (sample_id, name, source) VALUES (?1, ?2, 'user')",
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
                if crate::crates::add_crate_sample(&tx, crate_id, &self.catalog.member_id(id)?)? {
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
