//! Tags, Sound Types and the Library query: the filtered, paged view of the
//! Catalog's Samples that the Library list shows.

use super::Catalog;
use crate::auto_tagger::{auto_tag, SoundType};
use crate::checks::CHECKED_IDS;
use crate::multisample::{is_joined, MIDDLE_C};
use crate::scanner::ScannedSample;
use crate::series::FoundSeries;
use crate::{
    LibraryFilters, LibraryPage, LibraryQuery, LibraryRow, LibrarySort, MultisampleSummary,
    PackGroup, Result, RowSelection, SeriesSummary, SortColumn, SoundTypeSummary, Tag, TagSource,
};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Every Sample identity with a User Tag or a Sound Type override, in the
/// Library or not.
pub(crate) const USER_TAG_AND_OVERRIDE_IDS: &str =
    "SELECT sample_id FROM tags WHERE source = 'user'
    UNION SELECT sample_id FROM sound_type_overrides";

/// Tables for Tags, Sound Types and Series. Auto rows are rebuilt from every Rescan;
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
        CREATE INDEX IF NOT EXISTS samples_by_pack ON samples (pack);
        -- Rebuilt with the Multisamples after every scan.
        CREATE TABLE IF NOT EXISTS series_hits (
            sample_id   TEXT PRIMARY KEY,
            series_id   TEXT NOT NULL,
            series_name TEXT NOT NULL,
            number      INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS series_hits_by_series
            ON series_hits (series_id, number, sample_id);
        CREATE INDEX IF NOT EXISTS samples_by_pack_group
            ON samples (pack_group, list_key, id);",
    )?;
    let joined_types: Vec<String> = SoundType::ALL
        .into_iter()
        .filter(|t| is_joined(*t))
        .map(|t| format!("'{}'", t.as_str()))
        .collect();
    // Ask it for one Sample at a time, in a subquery: joined to a big query it
    // would be worked out in full.
    conn.execute_batch(&format!(
        "CREATE TEMP VIEW IF NOT EXISTS joined_notes AS
         SELECT n.sample_id, n.stand_in_id FROM multisample_notes n
         WHERE COALESCE(
            (SELECT sound_type FROM sound_type_overrides WHERE sample_id = n.stand_in_id),
            (SELECT sound_type FROM sound_types WHERE sample_id = n.stand_in_id),
            'OTHER') IN ({});",
        joined_types.join(", ")
    ))?;
    Ok(())
}

/// Make `series` the only Series, and each the list entry of its hits.
pub(super) fn replace_series(conn: &Connection, series: &[FoundSeries]) -> Result<()> {
    conn.execute("DELETE FROM series_hits", [])?;
    let mut insert = conn.prepare(
        "INSERT INTO series_hits (sample_id, series_id, series_name, number)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for s in series {
        for h in &s.hits {
            insert.execute(params![h.sample_id, s.id, s.name, h.number])?;
        }
    }
    conn.execute(
        "UPDATE samples SET list_key =
            (SELECT series_id FROM series_hits WHERE sample_id = samples.id)
         WHERE id IN (SELECT sample_id FROM series_hits)",
        [],
    )?;
    Ok(())
}

/// Every User Tag by Sample identity, in the Library or not.
pub(crate) fn all_user_tags(conn: &Connection) -> rusqlite::Result<BTreeMap<String, Vec<String>>> {
    let mut stmt = conn.prepare(
        "SELECT sample_id, name FROM tags WHERE source = 'user' ORDER BY sample_id, name",
    )?;
    let mut rows = stmt.query([])?;
    let mut tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
    while let Some(r) = rows.next()? {
        tags.entry(r.get(0)?).or_default().push(r.get(1)?);
    }
    Ok(tags)
}

/// Auto Tags stay.
pub(crate) fn replace_user_tags(
    conn: &Connection,
    tags: &BTreeMap<String, Vec<String>>,
) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM tags WHERE source = 'user'", [])?;
    let mut insert = conn
        .prepare("INSERT OR IGNORE INTO tags (sample_id, name, source) VALUES (?1, ?2, 'user')")?;
    for (id, names) in tags {
        for name in names {
            insert.execute(params![id, name])?;
        }
    }
    Ok(())
}

/// Every Sound Type override by Sample identity, in the Library or not.
pub(crate) fn all_sound_type_overrides(
    conn: &Connection,
) -> rusqlite::Result<BTreeMap<String, SoundType>> {
    conn.prepare("SELECT sample_id, sound_type FROM sound_type_overrides")?
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?
        .filter_map(|row| {
            row.map(|(id, name)| Some((id, SoundType::from_name(&name)?)))
                .transpose()
        })
        .collect()
}

pub(crate) fn replace_sound_type_overrides(
    conn: &Connection,
    overrides: &BTreeMap<String, SoundType>,
) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM sound_type_overrides", [])?;
    let mut insert =
        conn.prepare("INSERT INTO sound_type_overrides (sample_id, sound_type) VALUES (?1, ?2)")?;
    for (id, sound_type) in overrides {
        insert.execute(params![id, sound_type.as_str()])?;
    }
    Ok(())
}

/// Joins that give a Sample's chosen Version path, `COALESCE(v.path, s.default_path)`.
const CHOSEN_VERSION: &str = "
    LEFT JOIN chosen_versions c ON c.sample_id = s.id
    LEFT JOIN versions v ON v.path = c.path AND v.sample_id = s.id";

/// With `CHOSEN_VERSION`, the chosen Version's size.
const SIZE: &str = "COALESCE(v.file_size, s.default_size)";

/// Joins that give a Sample's effective Sound Type, `SOUND_TYPE`.
const SOUND_TYPES: &str = "
    LEFT JOIN sound_types st ON st.sample_id = s.id
    LEFT JOIN sound_type_overrides o ON o.sample_id = s.id";
const SOUND_TYPE: &str = "COALESCE(o.sound_type, st.sound_type, 'OTHER')";
const INFERRED: &str = "COALESCE(st.sound_type, 'OTHER')";

/// The name the app shows for Sample `s`: its file's, with the BPM only a folder
/// says added while the Sample is a LOOP and no note of a Multisample. Few
/// Samples have such a BPM, so the lookups cost little over the whole Library.
pub(super) const SHOWN_NAME: &str = "CASE WHEN s.folder_bpm IS NOT NULL
    AND 'LOOP' = COALESCE(
        (SELECT sound_type FROM sound_type_overrides WHERE sample_id = s.id),
        (SELECT sound_type FROM sound_types WHERE sample_id = s.id))
    AND NOT EXISTS (SELECT 1 FROM multisample_notes WHERE sample_id = s.id)
    THEN s.name || ' ' || s.folder_bpm ELSE s.name END";

/// True when Sample `s` has the Sound Type given twice as parameters. Driven
/// by the Sound Type indexes rather than joined row by row.
const HAS_SOUND_TYPE: &str = "s.id IN (
    SELECT sample_id FROM sound_types WHERE sound_type = ?
        AND NOT EXISTS (SELECT 1 FROM sound_type_overrides chosen
                        WHERE chosen.sample_id = sound_types.sample_id)
    UNION ALL
    SELECT sample_id FROM sound_type_overrides WHERE sound_type = ?)";

/// The rows of a sorted query in order, kept until the Catalog changes: sorting
/// the whole Library for every page would make scrolling lag.
pub(super) struct Ordering {
    query: LibraryQuery,
    /// SQLite's count of rows ever changed on this connection, the Catalog's only one.
    changes: i64,
    rows: Arc<Vec<i64>>,
}

impl Catalog {
    /// Replace every Auto Tag and inferred Sound Type with what the Auto Tagger
    /// derives for `samples`. User Tags and Sound Type overrides are kept. Run
    /// after `regroup_samples`: a Multisample's notes are tagged as such.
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
                let tagging = auto_tag(
                    &sample.id,
                    &sample.pack,
                    self.note_name(&sample.id)?.is_some(),
                );
                insert_type.execute(params![sample.id, tagging.sound_type.as_str()])?;
                for tag in &tagging.tags {
                    insert_tag.execute(params![sample.id, tag])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// One page of the Library rows matching `query`, and how many match in
    /// all. A Multisample is one row, standing for its matching note nearest
    /// C3, and a Series one standing for its matching hit numbered lowest.
    pub fn query_library(&self, query: &LibraryQuery) -> Result<LibraryPage> {
        let (keys, total) = match query.sort {
            Some(sort) => self.sorted_page(query, sort)?,
            None => self.folder_order_page(query)?,
        };
        let (filter, values) = filter(query);
        let groups: Vec<&str> = keys
            .iter()
            .filter(|(key, id)| key != id)
            .map(|(key, _)| key.as_str())
            .collect();
        let mut hits_by_series = self.matching_hits(&groups, &filter, &values)?;
        let rows = keys
            .into_iter()
            .map(|(key, id)| {
                if key == id {
                    self.library_row(&id)
                } else if let Some(hits) = hits_by_series.remove(&key) {
                    self.series_row(key, hits)
                } else {
                    self.multisample_row(query, key, &filter, &values)
                }
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(LibraryPage { rows, total })
    }

    /// The row of a Multisample: its matching note nearest C3.
    fn multisample_row(
        &self,
        query: &LibraryQuery,
        id: String,
        filter: &str,
        values: &[Value],
    ) -> Result<LibraryRow> {
        let notes = self.matching_notes(&id, filter, values)?;
        let nearest = notes
            .iter()
            .min_by_key(|n| ((n.pitch - MIDDLE_C).abs(), n.pitch))
            .expect("the key was listed, so a note matches");
        let mut row = self.library_row(&nearest.id)?;
        row.size = notes.iter().map(|n| n.size).sum();
        row.multisample = Some(MultisampleSummary {
            taken: self.taken_notes(query, &id)?,
            id,
            name: self.conn.query_row(
                "SELECT multisample_name FROM multisample_notes WHERE sample_id = ?1",
                [&nearest.id],
                |r| r.get(0),
            )?,
            note_count: notes.len(),
        });
        Ok(row)
    }

    /// The row of a Series, given its matching hits, lowest number first.
    fn series_row(&self, id: String, hits: Vec<MatchingHit>) -> Result<LibraryRow> {
        let mut row = self.library_row(&hits[0].id)?;
        row.size = hits.iter().map(|h| h.size).sum();
        row.series = Some(SeriesSummary {
            id,
            name: hits[0].series_name.clone(),
            hit_count: hits.len(),
            taken: hits.into_iter().map(|h| h.id).collect(),
        });
        Ok(row)
    }

    /// The list key and first matching Sample of each row on a page in folder
    /// order, and how many rows match in all.
    fn folder_order_page(&self, query: &LibraryQuery) -> Result<(Vec<RowKey>, usize)> {
        let (filter, values) = filter(query);
        // Filters look only at the samples table and indexes, and a
        // Multisample's notes share one list key, so counting and skipping
        // through 150k Samples walks one index and never joins row by row.
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(DISTINCT s.list_key) FROM samples s WHERE {filter}"),
            params_from_iter(values.iter()),
            |r| r.get(0),
        )?;
        let mut page_values = values.clone();
        page_values.push(Value::Integer(query.limit as i64));
        page_values.push(Value::Integer(query.offset as i64));
        let keys = {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT s.list_key, MIN(s.id) FROM samples s WHERE {filter}
                 GROUP BY s.list_key ORDER BY s.list_key LIMIT ? OFFSET ?"
            ))?;
            let keys = stmt
                .query_map(params_from_iter(page_values.iter()), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            keys
        };
        Ok((keys, total as usize))
    }

    fn sorted_page(&self, query: &LibraryQuery, sort: LibrarySort) -> Result<(Vec<RowKey>, usize)> {
        let ordered = self.sorted_rows(query, sort)?;
        let mut stmt = self
            .conn
            .prepare_cached("SELECT list_key, id FROM samples WHERE rowid = ?1")?;
        let keys = ordered
            .iter()
            .skip(query.offset)
            .take(query.limit)
            .map(|rowid| stmt.query_row([rowid], |r| Ok((r.get(0)?, r.get(1)?))))
            .collect::<rusqlite::Result<_>>()?;
        Ok((keys, ordered.len()))
    }

    /// Every row matching `query` in the order of `sort`, each as the `rowid`
    /// of its first matching Sample.
    fn sorted_rows(&self, query: &LibraryQuery, sort: LibrarySort) -> Result<Arc<Vec<i64>>> {
        let query = LibraryQuery {
            offset: 0,
            limit: 0,
            ..query.clone()
        };
        let changes = self
            .conn
            .prepare_cached("SELECT total_changes()")?
            .query_row([], |r| r.get(0))?;
        if let Some(known) = &*self.ordering.borrow() {
            if known.query == query && known.changes == changes {
                return Ok(known.rows.clone());
            }
        }
        let rows = Arc::new(self.compute_sorted_rows(&query, sort)?);
        *self.ordering.borrow_mut() = Some(Ordering {
            query,
            changes,
            rows: rows.clone(),
        });
        Ok(rows)
    }

    fn compute_sorted_rows(&self, query: &LibraryQuery, sort: LibrarySort) -> Result<Vec<i64>> {
        let (value, joins) = match sort.column {
            SortColumn::Name => (
                format!(
                    "CASE WHEN s.id = s.list_key THEN {SHOWN_NAME} ELSE COALESCE(
                    (SELECT multisample_name FROM multisample_notes WHERE sample_id = s.id),
                    (SELECT series_name FROM series_hits WHERE sample_id = s.id)) END"
                ),
                String::new(),
            ),
            SortColumn::Pack => ("s.pack".to_string(), String::new()),
            SortColumn::Size => (format!("SUM({SIZE})"), CHOSEN_VERSION.to_string()),
        };
        let (filter, values) = filter(query);
        // Beside MIN, SQLite takes the other columns from the row holding it.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT MIN(s.id), s.rowid, {value} FROM samples s {joins} WHERE {filter}
             GROUP BY s.list_key ORDER BY s.list_key"
        ))?;
        let mut rows = stmt.query(params_from_iter(values.iter()))?;
        let mut keyed: Vec<(SortValue, i64)> = Vec::new();
        while let Some(r) = rows.next()? {
            let key = match sort.column {
                SortColumn::Size => SortValue::Size(r.get(2)?),
                SortColumn::Name | SortColumn::Pack => {
                    SortValue::Text(r.get::<_, String>(2)?.to_lowercase())
                }
            };
            keyed.push((key, r.get(1)?));
        }
        // Both sorts are stable, so ties stay in folder order.
        if sort.descending {
            keyed.sort_by(|(a, _), (b, _)| b.cmp(a));
        } else {
            keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
        }
        Ok(keyed.into_iter().map(|(_, rowid)| rowid).collect())
    }

    pub fn library_position(&self, query: &LibraryQuery, id: &str) -> Result<Option<usize>> {
        let (filter, values) = filter(query);
        let sample = Value::Text(id.to_string());
        let params = || params_from_iter(values.iter().chain([&sample]));
        let matches: bool = self.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM samples s WHERE {filter} AND s.id = ?)"),
            params(),
            |r| r.get(0),
        )?;
        if !matches {
            return Ok(None);
        }
        let Some(sort) = query.sort else {
            let before: i64 = self.conn.query_row(
                &format!(
                    "SELECT COUNT(DISTINCT s.list_key) FROM samples s
                     WHERE {filter} AND s.list_key < (SELECT list_key FROM samples WHERE id = ?)"
                ),
                params(),
                |r| r.get(0),
            )?;
            return Ok(Some(before as usize));
        };
        let (_, first): (String, i64) = self.conn.query_row(
            &format!(
                "SELECT MIN(s.id), s.rowid FROM samples s
                 WHERE {filter} AND s.list_key = (SELECT list_key FROM samples WHERE id = ?)"
            ),
            params(),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let rows = self.sorted_rows(query, sort)?;
        Ok(rows.iter().position(|rowid| *rowid == first))
    }

    /// A Multisample's notes matching `filter`, lowest pitch first.
    fn matching_notes(
        &self,
        multisample_id: &str,
        filter: &str,
        values: &[Value],
    ) -> Result<Vec<MatchingNote>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT m.pitch, s.id, {SIZE}
             FROM multisample_notes m JOIN samples s ON s.id = m.sample_id
             {CHOSEN_VERSION}
             WHERE m.multisample_id = ? AND {filter} ORDER BY m.pitch, s.id"
        ))?;
        let id = Value::Text(multisample_id.to_string());
        let notes = stmt
            .query_map(params_from_iter(std::iter::once(&id).chain(values)), |r| {
                Ok(MatchingNote {
                    pitch: r.get(0)?,
                    id: r.get(1)?,
                    size: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(notes)
    }

    /// The hits matching `filter` of each Series among `ids`, lowest number
    /// first. All asked for at once, as SQLite works out a filter on a Tag or
    /// Sound Type anew for every query.
    fn matching_hits(
        &self,
        ids: &[&str],
        filter: &str,
        values: &[Value],
    ) -> Result<HashMap<String, Vec<MatchingHit>>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT h.series_id, h.series_name, s.id, {SIZE}
             FROM series_hits h JOIN samples s ON s.id = h.sample_id
             {CHOSEN_VERSION}
             WHERE h.series_id IN (SELECT value FROM json_each(?)) AND {filter}
             ORDER BY h.series_id, h.number, s.id"
        ))?;
        let ids = Value::Text(serde_json::to_string(ids).expect("strings serialise"));
        let mut rows = stmt.query(params_from_iter(std::iter::once(&ids).chain(values)))?;
        let mut found: HashMap<String, Vec<MatchingHit>> = HashMap::new();
        while let Some(r) = rows.next()? {
            found.entry(r.get(0)?).or_default().push(MatchingHit {
                series_name: r.get(1)?,
                id: r.get(2)?,
                size: r.get(3)?,
            });
        }
        Ok(found)
    }

    /// The hits of a Series matching `query`, lowest number first.
    pub fn series_hits(&self, series_id: &str, query: &LibraryQuery) -> Result<Vec<LibraryRow>> {
        let (filter, values) = filter(query);
        self.matching_hits(&[series_id], &filter, &values)?
            .into_values()
            .flatten()
            .map(|hit| self.library_row(&hit.id))
            .collect()
    }

    /// The notes a Multisample's row takes in a list of `query`, ordered by id.
    fn taken_notes(&self, query: &LibraryQuery, multisample_id: &str) -> Result<Vec<String>> {
        let (filter, mut values) = filter(query);
        values.push(Value::Text(multisample_id.to_string()));
        let taken = taken_by_rows(query, &format!("{filter} AND s.list_key = ?"));
        let ids = self
            .conn
            .prepare_cached(&format!("{taken} ORDER BY 1"))?
            .query_map(params_from_iter(values.iter()), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    /// The notes of a Multisample matching `query`, lowest pitch first.
    pub fn multisample_notes(
        &self,
        multisample_id: &str,
        query: &LibraryQuery,
    ) -> Result<Vec<LibraryRow>> {
        let (filter, values) = filter(query);
        self.matching_notes(multisample_id, &filter, &values)?
            .iter()
            .map(|note| self.library_row(&note.id))
            .collect()
    }

    pub fn selected_samples(&self, selection: &RowSelection) -> Result<Vec<String>> {
        let (selected, values) = self.selected_sample_ids(selection)?;
        let mut stmt = self.conn.prepare(&format!("{selected} ORDER BY 1"))?;
        let ids = stmt
            .query_map(params_from_iter(values.iter()), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn count_selected(&self, selection: &RowSelection) -> Result<usize> {
        self.count_ids(self.selected_sample_ids(selection)?)
    }

    pub fn count_taken(&self, selection: &RowSelection) -> Result<usize> {
        self.count_ids(self.taken_sample_ids(selection)?)
    }

    fn count_ids(&self, (ids, values): (String, Vec<Value>)) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM ({ids})"),
            params_from_iter(values.iter()),
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    /// A SELECT of the identity of every Sample a Selection reaches, each once,
    /// and its parameters. Its named Samples are not looked up.
    pub(crate) fn selected_sample_ids(
        &self,
        selection: &RowSelection,
    ) -> Result<(String, Vec<Value>)> {
        let (selected, values) = self.is_selected(selection)?;
        Ok((
            format!("SELECT s.id FROM samples s WHERE {selected}"),
            values,
        ))
    }

    /// A SELECT of the identity of every Sample that Checking a Selection or
    /// adding it to a Crate takes, each once, and its parameters. Its named
    /// Samples are not looked up.
    pub(crate) fn taken_sample_ids(
        &self,
        selection: &RowSelection,
    ) -> Result<(String, Vec<Value>)> {
        let (in_rows, mut values) = self.is_in_selected_rows(selection)?;
        values.push(named_samples(selection));
        let taken = taken_by_rows(&selection.query, &in_rows);
        Ok((
            as_members(&format!(
                "SELECT id FROM ({taken})
                 UNION SELECT id FROM samples WHERE id IN (SELECT value FROM json_each(?))"
            )),
            values,
        ))
    }

    /// The condition that a Selection reaches Sample `s`, and its parameters.
    fn is_selected(&self, selection: &RowSelection) -> Result<(String, Vec<Value>)> {
        if selection.rows.is_empty() {
            // On its own, this is answered from the index.
            return Ok((
                "s.id IN (SELECT value FROM json_each(?))".to_string(),
                vec![named_samples(selection)],
            ));
        }
        let (in_rows, mut values) = self.is_in_selected_rows(selection)?;
        values.push(named_samples(selection));
        Ok((
            format!("({in_rows} OR s.id IN (SELECT value FROM json_each(?)))"),
            values,
        ))
    }

    /// The condition that Sample `s` matches the query of a Selection in one of
    /// its rows, and its parameters.
    fn is_in_selected_rows(&self, selection: &RowSelection) -> Result<(String, Vec<Value>)> {
        let (filter, mut values) = filter(&selection.query);
        let (in_rows, row_values) = match selection.query.sort {
            Some(sort) => self.is_in_sorted_rows(selection, sort)?,
            None => self.is_in_folder_order_rows(selection)?,
        };
        values.extend(row_values);
        Ok((format!("({filter} AND ({in_rows}))"), values))
    }

    fn is_in_sorted_rows(
        &self,
        selection: &RowSelection,
        sort: LibrarySort,
    ) -> Result<(String, Vec<Value>)> {
        let ordered = self.sorted_rows(&selection.query, sort)?;
        let picked: Vec<i64> = selection
            .rows
            .iter()
            .flat_map(|range| ordered.iter().take(range.end).skip(range.start))
            .copied()
            .collect();
        Ok((
            "s.list_key IN (SELECT list_key FROM samples
                WHERE rowid IN (SELECT value FROM json_each(?)))"
                .to_string(),
            vec![Value::Text(serde_json::to_string(&picked).unwrap())],
        ))
    }

    /// Each range of rows becomes the span of list keys from its first row's
    /// to the row's after it, so selecting every row stays an index scan.
    fn is_in_folder_order_rows(&self, selection: &RowSelection) -> Result<(String, Vec<Value>)> {
        let (filter, values) = filter(&selection.query);
        let mut key_stmt = self.conn.prepare(&format!(
            "SELECT s.list_key FROM samples s WHERE {filter}
             GROUP BY s.list_key ORDER BY s.list_key LIMIT 1 OFFSET ?"
        ))?;
        let mut key_at = |row: usize| -> Result<Option<String>> {
            let params = values.iter().cloned().chain([Value::Integer(row as i64)]);
            Ok(key_stmt
                .query_row(params_from_iter(params), |r| r.get(0))
                .optional()?)
        };
        let mut spans = Vec::new();
        let mut bounds = Vec::new();
        for range in selection.rows.iter().filter(|r| !r.is_empty()) {
            let Some(first) = key_at(range.start)? else {
                continue;
            };
            bounds.push(Value::Text(first));
            match key_at(range.end)? {
                Some(after) => {
                    spans.push("(s.list_key >= ? AND s.list_key < ?)");
                    bounds.push(Value::Text(after));
                }
                None => spans.push("s.list_key >= ?"),
            }
        }
        let spans = if spans.is_empty() {
            "0".to_string()
        } else {
            spans.join(" OR ")
        };
        Ok((spans, bounds))
    }

    /// One Sample as the Library view lists it.
    fn library_row(&self, id: &str) -> Result<LibraryRow> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT s.id, {SHOWN_NAME}, COALESCE(v.path, s.default_path), s.pack, s.version_count,
                {SOUND_TYPE}, n.note, {SIZE},
                (SELECT stand_in_id FROM joined_notes WHERE sample_id = s.id)
             FROM samples s {CHOSEN_VERSION} {SOUND_TYPES}
             LEFT JOIN multisample_notes n ON n.sample_id = s.id
             WHERE s.id = ?1"
        ))?;
        let mut row = stmt.query_row([id], |r| {
            let sound_type: String = r.get(5)?;
            Ok(LibraryRow {
                id: r.get(0)?,
                name: r.get(1)?,
                path: r.get(2)?,
                pack: r.get(3)?,
                version_count: r.get(4)?,
                sound_type: SoundType::from_name(&sound_type).unwrap_or(SoundType::Other),
                tags: Vec::new(),
                size: r.get(7)?,
                note: r.get(6)?,
                stand_in: r.get(8)?,
                multisample: None,
                series: None,
            })
        })?;
        row.tags = self.tags(id)?;
        Ok(row)
    }

    /// A Sample's Tags: Auto Tags first, then User Tags, each by name.
    pub fn tags(&self, id: &str) -> Result<Vec<Tag>> {
        let mut tags = self.conn.prepare_cached(
            "SELECT name, source FROM tags WHERE sample_id = ?1 ORDER BY source, name",
        )?;
        let tags = tags
            .query_map([id], |r| {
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
        Ok(tags)
    }

    /// The Sound Type the Auto Tagger inferred for a Sample, and the user's
    /// override if they made one.
    pub fn sound_type_choice(&self, id: &str) -> Result<(SoundType, Option<SoundType>)> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT (SELECT sound_type FROM sound_types WHERE sample_id = ?1),
                    (SELECT sound_type FROM sound_type_overrides WHERE sample_id = ?1)",
        )?;
        let (inferred, chosen): (Option<String>, Option<String>) =
            stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let parse = |name: Option<String>| name.as_deref().and_then(SoundType::from_name);
        Ok((parse(inferred).unwrap_or(SoundType::Other), parse(chosen)))
    }

    /// The Sound Types of the Samples `sound_type_scope` covers.
    pub fn sound_type_summary(&self, selection: &RowSelection) -> Result<SoundTypeSummary> {
        let (covered, values) = self.sound_type_scope(selection)?;
        let shared = |min: Option<String>, max: Option<String>| {
            if min != max {
                return None;
            }
            SoundType::from_name(&min?)
        };
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*), COUNT(o.sound_type), MIN({SOUND_TYPE}), MAX({SOUND_TYPE}),
                    MIN({INFERRED}), MAX({INFERRED}), COUNT(s.folder_bpm)
                 FROM samples s {SOUND_TYPES} WHERE {covered}"
            ),
            params_from_iter(values.iter()),
            |r| {
                Ok(SoundTypeSummary {
                    samples: r.get::<_, i64>(0)? as usize,
                    is_auto: r.get::<_, i64>(1)? == 0,
                    sound_type: shared(r.get(2)?, r.get(3)?),
                    inferred_sound_type: shared(r.get(4)?, r.get(5)?),
                    may_rename: r.get::<_, i64>(6)? > 0,
                })
            },
        )?)
    }

    /// Set or (with `None`) clear the user's Sound Type for every Sample
    /// `sound_type_scope` covers; returns how many those are.
    pub fn set_sound_type_override(
        &self,
        selection: &RowSelection,
        sound_type: Option<SoundType>,
    ) -> Result<usize> {
        let (covered, mut values) = self.sound_type_scope(selection)?;
        let tx = self.conn.unchecked_transaction()?;
        let joined_before: Vec<String> = tx
            .prepare(&format!(
                "SELECT DISTINCT s.list_key FROM samples s
                 WHERE {covered} AND s.id IN (SELECT sample_id FROM joined_notes)"
            ))?
            .query_map(params_from_iter(values.iter()), |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        // Counted first: clearing deletes only the overrides there are, and
        // may change which rows the Selection's own Sound Type filter matches.
        let count: i64 = tx.query_row(
            &format!("SELECT COUNT(*) FROM samples s WHERE {covered}"),
            params_from_iter(values.iter()),
            |r| r.get(0),
        )?;
        let sql = match sound_type {
            Some(sound_type) => {
                values.insert(0, Value::Text(sound_type.as_str().to_string()));
                format!(
                    "INSERT OR REPLACE INTO sound_type_overrides (sound_type, sample_id)
                     SELECT ?, s.id FROM samples s WHERE {covered}"
                )
            }
            None => format!(
                "DELETE FROM sound_type_overrides
                 WHERE sample_id IN (SELECT s.id FROM samples s WHERE {covered})"
            ),
        };
        tx.execute(&sql, params_from_iter(values.iter()))?;
        crate::checks::split_joined(&tx, &joined_before)?;
        crate::crates::split_joined(&tx, &joined_before)?;
        super::settle_joined(&tx)?;
        tx.commit()?;
        Ok(count as usize)
    }

    /// The condition that a Sound Type choice on `selection` covers Sample
    /// `s`, and its parameters: the Selection reaches it or another note of its
    /// Multisample.
    fn sound_type_scope(&self, selection: &RowSelection) -> Result<(String, Vec<Value>)> {
        let (selected, mut values) = self.is_selected(selection)?;
        values.extend(values.clone());
        Ok((
            format!(
                "({selected} OR s.list_key IN (
                    SELECT s.list_key FROM samples s WHERE {selected}
                        AND s.id IN (SELECT sample_id FROM multisample_notes)))"
            ),
            values,
        ))
    }

    /// The paths of the Pack-groups with some Sample checked, but not every one
    /// that Checking the whole Pack-group takes.
    fn partly_checked_pack_groups(&self) -> Result<HashSet<String>> {
        let has_checks =
            format!("s.pack_group IN (SELECT pack_group FROM samples WHERE id IN ({CHECKED_IDS}))");
        let taken = taken_by_rows(&LibraryQuery::default(), &has_checks);
        let paths = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT pack_group FROM samples
                 WHERE id IN (SELECT id FROM ({taken}) WHERE id NOT IN ({CHECKED_IDS}))"
            ))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(paths)
    }

    /// Every Pack-group with Samples, by name (any case), then path.
    pub fn pack_groups(&self) -> Result<Vec<PackGroup>> {
        let partly_checked = self.partly_checked_pack_groups()?;
        let mut sound_types = self.sound_types_by_pack_group()?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.pack_group, s.pack, COUNT(*), COUNT(DISTINCT s.list_key),
                COUNT(k.sample_id)
             FROM samples s LEFT JOIN ({CHECKED_IDS}) k ON k.sample_id = s.id
             WHERE s.pack_group <> ''
             GROUP BY s.pack_group
             ORDER BY s.pack COLLATE NOCASE, s.pack_group"
        ))?;
        let mut packs = stmt
            .query_map([], |r| {
                let path = r.get(0)?;
                let checked_count = r.get(4)?;
                Ok(PackGroup {
                    fully_checked: checked_count > 0 && !partly_checked.contains(&path),
                    sound_types: sound_types.remove(&path).unwrap_or_default(),
                    path,
                    name: r.get(1)?,
                    shared_name_folder: None,
                    sample_count: r.get(2)?,
                    row_count: r.get(3)?,
                    checked_count,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut named: HashMap<String, usize> = HashMap::new();
        for pack in &packs {
            *named.entry(pack.name.to_lowercase()).or_default() += 1;
        }
        for pack in packs
            .iter_mut()
            .filter(|p| named[&p.name.to_lowercase()] > 1)
        {
            let folder = pack.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            pack.shared_name_folder = Some(folder.to_string());
        }
        Ok(packs)
    }

    fn sound_types_by_pack_group(&self) -> Result<HashMap<String, Vec<(SoundType, usize)>>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.pack_group, {SOUND_TYPE} AS type,
                COUNT(DISTINCT CASE WHEN n.sample_id IS NULL THEN s.id ELSE s.list_key END) AS n
             FROM samples s {SOUND_TYPES}
             LEFT JOIN multisample_notes n ON n.sample_id = s.id
             WHERE s.pack_group <> ''
             GROUP BY s.pack_group, type
             ORDER BY n DESC, type"
        ))?;
        let mut rows = stmt.query([])?;
        let mut by_pack: HashMap<String, Vec<(SoundType, usize)>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            let sound_type = SoundType::from_name(&name).unwrap_or(SoundType::Other);
            by_pack
                .entry(row.get(0)?)
                .or_default()
                .push((sound_type, row.get(2)?));
        }
        Ok(by_pack)
    }

    pub fn has_pack_group(&self, path: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM samples WHERE pack_group = ?1 AND pack_group <> '')",
            [path],
            |r| r.get(0),
        )?)
    }

    /// How many of these Samples each Pack-group has, by its path. Those not in
    /// the Library are not counted.
    pub fn count_by_pack_group(&self, sample_ids: &[String]) -> Result<HashMap<String, usize>> {
        let mut stmt = self.conn.prepare(
            "SELECT pack_group, COUNT(*) FROM samples
             WHERE id IN (SELECT value FROM json_each(?1)) AND pack_group <> ''
             GROUP BY pack_group",
        )?;
        let ids = serde_json::to_string(sample_ids).expect("strings serialise");
        let counts = stmt
            .query_map([ids], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(counts)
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

/// A row's list key and its first matching Sample's id, the same but for a
/// Multisample or Series.
type RowKey = (String, String);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortValue {
    Text(String),
    Size(i64),
}

struct MatchingNote {
    pitch: i32,
    id: String,
    size: u64,
}

struct MatchingHit {
    series_name: String,
    id: String,
    size: u64,
}

/// The pitches of C1 to C5.
const TAKEN_PITCHES: &str = "(36, 48, 60, 72, 84)";

/// A SELECT of the identity of every Sample taken by the rows of a list of
/// `query` when they are Checked or added to a Crate, where `condition` says
/// which Samples `s` the rows stand for. A joined Multisample gives its
/// stand-in note, whichever of its notes match. Any other gives its Cs from C1
/// to C5, or without any the note nearest C3; in a Crate view every note, as
/// they were chosen already. A Series gives every hit.
fn taken_by_rows(query: &LibraryQuery, condition: &str) -> String {
    if query.crate_id.is_some() {
        return as_members(&format!("SELECT s.id FROM samples s WHERE {condition}"));
    }
    as_members(&format!(
        "SELECT id FROM (
            SELECT s.id, n.pitch, ROW_NUMBER() OVER (
                PARTITION BY s.list_key
                ORDER BY n.pitch IN {TAKEN_PITCHES} DESC, ABS(n.pitch - {MIDDLE_C}), n.pitch, s.id
            ) AS place
            FROM samples s LEFT JOIN multisample_notes n ON n.sample_id = s.id
            WHERE {condition})
         WHERE pitch IS NULL OR place = 1 OR pitch IN {TAKEN_PITCHES}"
    ))
}

/// A SELECT of the `id` that each Sample a SELECT of ids gives has among the
/// Checks and in Crates (see [`Catalog::member_id`]), each once.
pub(crate) fn as_members(ids: &str) -> String {
    format!(
        "SELECT DISTINCT COALESCE(
            (SELECT stand_in_id FROM joined_notes WHERE sample_id = t.id), t.id) AS id
         FROM ({ids}) t"
    )
}

/// The condition that Sample `s` is one of `members`, a SELECT of ids, or a
/// note of a joined Multisample that is. It takes the parameters of `members` twice.
fn is_member_of(members: &str) -> String {
    format!(
        "s.id IN ({members} UNION ALL
            SELECT sample_id FROM joined_notes WHERE stand_in_id IN ({members}))"
    )
}

/// A SELECT of the `id` of every Sample checked, with every note of a checked
/// joined Multisample.
pub(crate) fn checked_with_notes() -> String {
    format!(
        "SELECT s.id FROM samples s WHERE {}",
        is_member_of(CHECKED_IDS)
    )
}

/// A SELECT of the `id` and `multisample_id` of every Sample the Multisamples in
/// a JSON list of ids, given as its parameter, give when taken one by one.
pub(crate) fn taken_from_multisamples() -> String {
    let taken = taken_by_rows(
        &LibraryQuery::default(),
        "s.list_key IN (SELECT value FROM json_each(?))",
    );
    format!(
        "SELECT n.sample_id AS id, n.multisample_id
         FROM ({taken}) t JOIN multisample_notes n ON n.sample_id = t.id"
    )
}

fn named_samples(selection: &RowSelection) -> Value {
    Value::Text(serde_json::to_string(&selection.samples).expect("strings serialise"))
}

/// A SELECT of the identity of every Sample matching `query`'s search and
/// filters (each note of a Multisample on its own), and its parameters.
pub(crate) fn matching_sample_ids(query: &LibraryQuery) -> (String, Vec<Value>) {
    let (filter, values) = filter(query);
    (format!("SELECT s.id FROM samples s WHERE {filter}"), values)
}

/// A SELECT of the identity of every Sample that Checking or adding all of
/// `query`'s rows takes, and its parameters.
pub(crate) fn taken_matching_sample_ids(query: &LibraryQuery) -> (String, Vec<Value>) {
    let (filter, values) = filter(query);
    (taken_by_rows(query, &filter), values)
}

/// A SELECT of the `id` and `sound_type` of every Sample that adding a whole
/// Pack-group to a Crate takes, and its parameters.
pub(crate) fn taken_from_pack(pack_group: &str) -> (String, Vec<Value>) {
    let (taken, values) = taken_matching_sample_ids(&LibraryQuery {
        pack_group: Some(pack_group.to_string()),
        ..LibraryQuery::default()
    });
    (
        format!("SELECT s.id, {SOUND_TYPE} AS sound_type FROM ({taken}) s {SOUND_TYPES}"),
        values,
    )
}

/// The SQL condition on Sample `s` for every filter in `query` (`1` if none),
/// and its parameters.
fn filter(query: &LibraryQuery) -> (String, Vec<Value>) {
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
    if let Some(pack_group) = &query.pack_group {
        conditions.push("s.pack_group = ?".into());
        values.push(Value::Text(pack_group.clone()));
    }
    if let Some(sound_type) = query.sound_type {
        conditions.push(HAS_SOUND_TYPE.into());
        let name = Value::Text(sound_type.as_str().to_string());
        values.extend([name.clone(), name]);
    }
    if let Some(crate_id) = query.crate_id {
        conditions.push(is_member_of(
            "SELECT sample_id FROM crate_samples WHERE crate_id = ?",
        ));
        values.extend([Value::Integer(crate_id), Value::Integer(crate_id)]);
    }
    if conditions.is_empty() {
        conditions.push("1".into());
    }
    (conditions.join(" AND "), values)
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
