//! Tags, Sound Types and the Library query: the filtered, paged view of the
//! Catalog's Samples that the Library list shows.

use super::Catalog;
use crate::auto_tagger::{auto_tag, SoundType};
use crate::scanner::ScannedSample;
use crate::{LibraryFilters, LibraryPage, LibraryQuery, LibraryRow, Result, Tag, TagSource};
use rusqlite::{params, params_from_iter, types::Value, Connection};

/// Tables for Tags and Sound Types. Auto rows are rebuilt from every Rescan;
/// User Tags and Sound Type overrides are the user's and are never touched by it.
pub(super) fn create_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS tags (
            sample_id TEXT NOT NULL,
            name      TEXT NOT NULL,
            source    TEXT NOT NULL CHECK (source IN ('auto', 'user')),
            PRIMARY KEY (sample_id, name, source)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS tags_by_name ON tags (name, sample_id);
        -- The Sound Type the Auto Tagger inferred.
        CREATE TABLE IF NOT EXISTS sound_types (
            sample_id  TEXT PRIMARY KEY,
            sound_type TEXT NOT NULL
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS sound_types_by_type ON sound_types (sound_type, sample_id);
        -- The user's choice of Sound Type, which wins over the inferred one.
        CREATE TABLE IF NOT EXISTS sound_type_overrides (
            sample_id  TEXT PRIMARY KEY,
            sound_type TEXT NOT NULL
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS samples_by_pack ON samples (pack);",
    )?;
    Ok(())
}

/// Joins that give a Sample's chosen Version path, `COALESCE(v.path, s.default_path)`.
const CHOSEN_VERSION: &str = "
    LEFT JOIN chosen_versions c ON c.sample_id = s.id
    LEFT JOIN versions v ON v.path = c.path AND v.sample_id = s.id";

/// Joins that give a Sample's effective Sound Type, `SOUND_TYPE`.
const SOUND_TYPES: &str = "
    LEFT JOIN sound_types st ON st.sample_id = s.id
    LEFT JOIN sound_type_overrides o ON o.sample_id = s.id";
const SOUND_TYPE: &str = "COALESCE(o.sound_type, st.sound_type, 'OTHER')";

/// True when Sample `s` has the Sound Type given twice as parameters. Driven
/// by the Sound Type indexes rather than joined row by row.
const HAS_SOUND_TYPE: &str = "s.id IN (
    SELECT sample_id FROM sound_types WHERE sound_type = ?
        AND sample_id NOT IN (SELECT sample_id FROM sound_type_overrides)
    UNION ALL
    SELECT sample_id FROM sound_type_overrides WHERE sound_type = ?)";

impl Catalog {
    /// Replace every Auto Tag and inferred Sound Type with what the Auto Tagger
    /// derives for `samples`. User Tags and Sound Type overrides are kept.
    pub fn replace_auto_tags(&self, samples: &[ScannedSample]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM tags WHERE source = 'auto'; DELETE FROM sound_types;")?;
        {
            let mut insert_tag = tx.prepare(
                "INSERT OR IGNORE INTO tags (sample_id, name, source) VALUES (?1, ?2, 'auto')",
            )?;
            let mut insert_type =
                tx.prepare("INSERT INTO sound_types (sample_id, sound_type) VALUES (?1, ?2)")?;
            for sample in samples {
                let tagging = auto_tag(&sample.id, &sample.pack);
                insert_type.execute(params![sample.id, tagging.sound_type.as_str()])?;
                for tag in &tagging.tags {
                    insert_tag.execute(params![sample.id, tag])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// One page of the Samples matching `query`, ordered by id, and how many
    /// match in all.
    pub fn query_library(&self, query: &LibraryQuery) -> Result<LibraryPage> {
        let mut conditions: Vec<String> = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        for word in query.search.split_whitespace() {
            // The id is the Sample's path (Pack-group plus path in the Pack),
            // and ends in its name.
            conditions.push("s.id LIKE ? ESCAPE '\\'".into());
            values.push(Value::Text(format!("%{}%", escape_like(word))));
        }
        for tag in &query.tags {
            conditions.push("s.id IN (SELECT sample_id FROM tags WHERE name = ?)".into());
            values.push(Value::Text(tag.clone()));
        }
        if let Some(pack) = &query.pack {
            conditions.push("s.pack = ?".into());
            values.push(Value::Text(pack.clone()));
        }
        if let Some(sound_type) = query.sound_type {
            conditions.push(HAS_SOUND_TYPE.into());
            let name = Value::Text(sound_type.as_str().to_string());
            values.extend([name.clone(), name]);
        }
        // Filters look only at the samples table and indexes, so counting and
        // skipping through 150k Samples never joins row by row.
        let mut from = String::from("samples s");
        if !conditions.is_empty() {
            from.push_str(" WHERE ");
            from.push_str(&conditions.join(" AND "));
        }

        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM {from}"),
            params_from_iter(values.iter()),
            |r| r.get(0),
        )?;

        let mut page_values = values;
        page_values.push(Value::Integer(query.limit as i64));
        page_values.push(Value::Integer(query.offset as i64));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.id, s.name, COALESCE(v.path, s.default_path), s.pack, s.version_count,
                {SOUND_TYPE}
             FROM (SELECT s.id FROM {from} ORDER BY s.id LIMIT ? OFFSET ?) page
             JOIN samples s ON s.id = page.id {CHOSEN_VERSION} {SOUND_TYPES}
             ORDER BY s.id"
        ))?;
        let mut rows = stmt
            .query_map(params_from_iter(page_values.iter()), |r| {
                let sound_type: String = r.get(5)?;
                Ok(LibraryRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    path: r.get(2)?,
                    pack: r.get(3)?,
                    version_count: r.get(4)?,
                    sound_type: SoundType::from_name(&sound_type).unwrap_or(SoundType::Other),
                    tags: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut tags = self.conn.prepare_cached(
            "SELECT name, source FROM tags WHERE sample_id = ?1 ORDER BY source, name",
        )?;
        for row in &mut rows {
            row.tags = tags
                .query_map([&row.id], |r| {
                    let source: String = r.get(1)?;
                    Ok(Tag {
                        name: r.get(0)?,
                        source: if source == "user" {
                            TagSource::User
                        } else {
                            TagSource::Auto
                        },
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }
        Ok(LibraryPage {
            rows,
            total: total as usize,
        })
    }

    /// The Tags, Packs and Sound Types the Library's Samples have, for the
    /// filter controls.
    pub fn library_filters(&self) -> Result<LibraryFilters> {
        let strings = |sql: &str| -> Result<Vec<String>> {
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        };
        // Each distinct name from the index, kept if some Sample still has it.
        let tags = strings(
            "SELECT n.name FROM (SELECT DISTINCT name FROM tags) n
             WHERE EXISTS (SELECT 1 FROM tags t JOIN samples s ON s.id = t.sample_id
                           WHERE t.name = n.name)
             ORDER BY n.name COLLATE NOCASE",
        )?;
        let packs = strings(
            "SELECT DISTINCT pack FROM samples WHERE pack <> '' ORDER BY pack COLLATE NOCASE",
        )?;
        let mut has_sound_type = self.conn.prepare(&format!(
            "SELECT EXISTS (SELECT 1 FROM samples s WHERE {HAS_SOUND_TYPE})"
        ))?;
        let mut sound_types = Vec::new();
        for sound_type in SoundType::ALL {
            let name = sound_type.as_str();
            if has_sound_type.query_row([name, name], |r| r.get(0))? {
                sound_types.push(sound_type);
            }
        }
        Ok(LibraryFilters {
            tags,
            packs,
            sound_types,
        })
    }
}

/// `text` with LIKE's wildcards escaped, so it matches literally.
fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
