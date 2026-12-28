//! The Catalog: the app's local SQLite database.

mod library_query;

pub(crate) use library_query::{
    all_sound_type_overrides, all_user_tags, as_members, checked_with_notes, matching_sample_ids,
    replace_sound_type_overrides, replace_user_tags, taken_from_multisamples, taken_from_pack,
    taken_matching_sample_ids, USER_TAG_AND_OVERRIDE_IDS,
};

use crate::scanner::{KnownHeader, RankFacts, ScannedSample, DEFAULT_SKIP_LIST};
use crate::{
    bpm, multisample, series, CardChoice, Multisample, MultisampleNote, Result, SampleRow,
};
use library_query::SHOWN_NAME;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

const LIBRARY_ROOT: &str = "library_root";
const PREVIEW_VOLUME: &str = "preview_volume";
const DEFAULT_PREVIEW_VOLUME: f64 = 0.8;
const AUDIO_CACHE_LIMIT: &str = "audio_cache_limit";
const DEFAULT_AUDIO_CACHE_LIMIT: u64 = 500 * 1024 * 1024;
const SKIP_LIST: &str = "skip_list";
const CARD_VOLUME_ID: &str = "card_volume_id";
const CARD_LABEL: &str = "card_label";
const BACKUP_FOLDER: &str = "backup_folder";
const COLUMN_WIDTHS: &str = "column_widths";

/// The settings a Backup holds; `None` where the user has not set one, so that
/// a Restore puts it back to its default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChosenSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_list: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<CardChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_cache_limit: Option<u64>,
}

/// A query for Samples with their chosen Versions: the user's choice while that
/// file is still one of its Versions, otherwise the default (best) Version.
fn sample_rows(which: &str) -> String {
    format!(
        "SELECT s.id, {SHOWN_NAME}, COALESCE(v.path, s.default_path), s.pack, s.version_count
         FROM samples s
         LEFT JOIN chosen_versions c ON c.sample_id = s.id
         LEFT JOIN versions v ON v.path = c.path AND v.sample_id = s.id
         {which}"
    )
}

fn sample_row(r: &rusqlite::Row) -> rusqlite::Result<SampleRow> {
    Ok(SampleRow {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        pack: r.get(3)?,
        version_count: r.get(4)?,
    })
}

/// Every Sample identity with a Chosen Version, in the Library or not.
pub(crate) const CHOSEN_VERSION_IDS: &str = "SELECT sample_id FROM chosen_versions";

/// One Version of a Sample as the Catalog records it.
pub struct VersionRecord {
    pub path: String,
    pub pack: String,
}

pub struct Catalog {
    pub(crate) conn: Connection,
    ordering: RefCell<Option<library_query::Ordering>>,
}

/// Give a Catalog made before `default_size` or `folder_bpm` that column, and
/// its index, without needing a Rescan.
fn upgrade_samples_table(conn: &Connection) -> rusqlite::Result<()> {
    let has_column = |name: &str| -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('samples') WHERE name = ?1)",
            [name],
            |r| r.get(0),
        )
    };
    let tx = conn.unchecked_transaction()?;
    if !has_column("default_size")? {
        tx.execute_batch(
            "ALTER TABLE samples ADD COLUMN default_size INTEGER NOT NULL DEFAULT 0;
             UPDATE samples SET default_size =
                (SELECT file_size FROM versions WHERE path = samples.default_path);",
        )?;
    }
    if !has_column("folder_bpm")? {
        tx.execute_batch("ALTER TABLE samples ADD COLUMN folder_bpm TEXT;")?;
        fill_folder_bpms(&tx)?;
    }
    tx.execute_batch(
        "DROP INDEX IF EXISTS samples_by_list_key;
         CREATE INDEX IF NOT EXISTS samples_by_list_key_with_size
            ON samples (list_key, id, default_size);",
    )?;
    tx.commit()
}

/// Drop the notes of a Catalog made before Multisamples had a stand-in note;
/// returns whether it did, so that they are grouped anew without a Rescan.
fn drop_notes_without_stand_in(conn: &Connection) -> rusqlite::Result<bool> {
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('multisample_notes')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let outdated = !columns.is_empty() && !columns.iter().any(|c| c == "stand_in_id");
    if outdated {
        conn.execute_batch("DROP TABLE multisample_notes;")?;
    }
    Ok(outdated)
}

/// Make every joined Multisample with a note among the Checks or in a Crate one
/// member there, its stand-in note. Needed after anything that changes which
/// Multisamples are joined, or that brings in members from outside.
pub(crate) fn settle_joined(conn: &Connection) -> rusqlite::Result<()> {
    crate::checks::settle_joined(conn)?;
    crate::crates::settle_joined(conn)
}

fn fill_folder_bpms(conn: &Connection) -> rusqlite::Result<()> {
    let mut update = conn.prepare("UPDATE samples SET folder_bpm = ?2 WHERE id = ?1")?;
    let samples = conn
        .prepare("SELECT id, pack_group, name FROM samples WHERE id LIKE '%bpm%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    for (id, pack_group, name) in samples {
        if let Some(bpm) = bpm::only_in_folders(&id, &pack_group, &name) {
            update.execute([id, bpm])?;
        }
    }
    Ok(())
}

/// Schema version of the scan results. Scan results can always be rebuilt by a
/// Rescan, so an older layout is simply dropped; user choices are kept.
const SCHEMA_VERSION: i64 = 4;

impl Catalog {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS samples;
                 DROP TABLE IF EXISTS versions;
                 PRAGMA user_version = {SCHEMA_VERSION};"
            ))?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS samples (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                pack          TEXT NOT NULL,
                pack_group    TEXT NOT NULL,
                default_path  TEXT NOT NULL,
                version_count INTEGER NOT NULL,
                -- Bytes of the Version at default_path, here so that sorting
                -- by Size needs no lookup per Sample.
                default_size  INTEGER NOT NULL DEFAULT 0,
                -- The BPM a folder says and the name does not.
                folder_bpm    TEXT,
                -- Where the Sample sits in the Library list: its own id, or
                -- for a Multisample's note or a Series' hit the id of that
                -- group, so a group is one entry (set by regroup_samples).
                list_key      TEXT NOT NULL
            );
            -- rank orders a Sample's Versions best first (0 = the default).
            CREATE TABLE IF NOT EXISTS versions (
                path      TEXT PRIMARY KEY,
                sample_id TEXT NOT NULL,
                pack      TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                rank      INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS versions_by_sample ON versions (sample_id, rank);
            -- User choices: kept across Rescans, keyed by Sample identity.
            CREATE TABLE IF NOT EXISTS pack_folders (
                path TEXT PRIMARY KEY
            );
            CREATE TABLE IF NOT EXISTS chosen_versions (
                sample_id TEXT PRIMARY KEY,
                path      TEXT NOT NULL
            );
            -- Scan results: WAV header facts by file, reused by the next Rescan
            -- while the file's size and modification time are unchanged.
            CREATE TABLE IF NOT EXISTS scan_headers (
                path            TEXT PRIMARY KEY,
                file_size       INTEGER NOT NULL,
                modified        INTEGER NOT NULL,
                bits_per_sample INTEGER,
                sample_rate     INTEGER
            );",
        )?;
        upgrade_samples_table(&conn)?;
        crate::checks::create_tables(&conn)?;
        crate::crates::create_tables(&conn)?;
        let ungrouped = drop_notes_without_stand_in(&conn)?;
        conn.execute_batch(
            "-- Multisample grouping: rebuilt from the samples table after every scan.
            CREATE TABLE IF NOT EXISTS multisample_notes (
                sample_id        TEXT PRIMARY KEY,
                multisample_id   TEXT NOT NULL,
                multisample_name TEXT NOT NULL,
                note             TEXT NOT NULL,
                pitch            INTEGER NOT NULL,
                -- The note that stands for the whole Multisample where it is
                -- joined (see joined_notes).
                stand_in_id      TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS multisample_notes_by_multisample
                ON multisample_notes (multisample_id, pitch);
            CREATE INDEX IF NOT EXISTS multisample_notes_by_stand_in
                ON multisample_notes (stand_in_id);",
        )?;
        library_query::create_tables(&conn)?;
        crate::import::migrate_imported_tags(&conn)?;
        let catalog = Catalog {
            conn,
            ordering: RefCell::new(None),
        };
        if ungrouped {
            catalog.regroup_samples()?;
            settle_joined(&catalog.conn)?;
        }
        Ok(catalog)
    }

    /// Replace every Sample with the result of a full scan.
    pub fn replace_samples(&self, samples: &[ScannedSample]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM samples; DELETE FROM versions; DELETE FROM scan_headers;")?;
        {
            let mut insert_header = tx.prepare(
                "INSERT INTO scan_headers (path, file_size, modified, bits_per_sample, sample_rate)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            let mut insert_sample = tx.prepare(
                "INSERT INTO samples (id, name, pack, pack_group, default_path, version_count, list_key, default_size, folder_bpm)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?1, ?7, ?8)",
            )?;
            let mut insert_version = tx.prepare(
                "INSERT INTO versions (path, sample_id, pack, file_size, rank)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for sample in samples {
                insert_sample.execute(params![
                    sample.id,
                    sample.name,
                    sample.pack,
                    sample.pack_group,
                    sample.versions[0].path,
                    sample.versions.len(),
                    sample.versions[0].file_size,
                    bpm::only_in_folders(&sample.id, &sample.pack_group, &sample.name)
                ])?;
                for (rank, version) in sample.versions.iter().enumerate() {
                    insert_version.execute(params![
                        version.path,
                        sample.id,
                        version.pack,
                        version.file_size,
                        rank
                    ])?;
                    if let Some(h) = version.header {
                        insert_header.execute(params![
                            version.path,
                            h.file_size,
                            h.modified,
                            h.facts.map(|f| f.bits_per_sample),
                            h.facts.map(|f| f.sample_rate)
                        ])?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Header facts recorded by the last scan, by Library-relative path.
    pub fn known_headers(&self) -> Result<HashMap<String, KnownHeader>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, file_size, modified, bits_per_sample, sample_rate FROM scan_headers",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let bits: Option<u16> = r.get(3)?;
                let rate: Option<u32> = r.get(4)?;
                Ok((
                    r.get(0)?,
                    KnownHeader {
                        file_size: r.get(1)?,
                        modified: r.get(2)?,
                        facts: bits
                            .zip(rate)
                            .map(|(bits_per_sample, sample_rate)| RankFacts {
                                bits_per_sample,
                                sample_rate,
                            }),
                    },
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    pub fn samples(&self) -> Result<Vec<SampleRow>> {
        let mut stmt = self.conn.prepare(&sample_rows("ORDER BY s.id"))?;
        let rows = stmt
            .query_map([], sample_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The Sample with identity `id`, if the Catalog has one.
    pub fn sample(&self, id: &str) -> Result<Option<SampleRow>> {
        Ok(self
            .conn
            .prepare_cached(&sample_rows("WHERE s.id = ?1"))?
            .query_row([id], sample_row)
            .optional()?)
    }

    /// A Sample's name as its file has it, and the BPM only its folder says.
    pub fn original_name(&self, id: &str) -> Result<(String, Option<String>)> {
        Ok(self
            .conn
            .prepare_cached("SELECT name, folder_bpm FROM samples WHERE id = ?1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// The note name of a Sample that is a note of a Multisample.
    pub fn note_name(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT note FROM multisample_notes WHERE sample_id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?)
    }

    /// The id a Sample has among the Checks and in Crates: for a note of a
    /// joined Multisample its stand-in note's, else its own.
    pub fn member_id(&self, id: &str) -> Result<String> {
        Ok(self.stand_in(id)?.unwrap_or_else(|| id.to_string()))
    }

    /// The stand-in note of the joined Multisample a Sample is a note of, if any.
    pub fn stand_in(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT stand_in_id FROM joined_notes WHERE sample_id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?)
    }

    /// The pitch and Chosen Version's path and size of every note of the joined
    /// Multisample `stand_in` stands for, lowest first.
    pub fn joined_versions(&self, stand_in: &str) -> Result<Vec<(i32, String, u64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.pitch, COALESCE(v.path, s.default_path), COALESCE(v.file_size, s.default_size)
             FROM multisample_notes n JOIN samples s ON s.id = n.sample_id
             LEFT JOIN chosen_versions c ON c.sample_id = s.id
             LEFT JOIN versions v ON v.path = c.path AND v.sample_id = s.id
             WHERE n.stand_in_id = ?1 ORDER BY n.pitch, s.id",
        )?;
        let notes = stmt
            .query_map([stand_in], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(notes)
    }

    /// A Sample's Versions, best first.
    pub fn versions(&self, sample_id: &str) -> Result<Vec<VersionRecord>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, pack FROM versions WHERE sample_id = ?1 ORDER BY rank")?;
        let rows = stmt
            .query_map([sample_id], |r| {
                Ok(VersionRecord {
                    path: r.get(0)?,
                    pack: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every Version's Library-relative path with its Sample's identity.
    pub fn version_samples(&self) -> Result<HashMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT path, sample_id FROM versions")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// The size in bytes of the Version at a Library-relative path, as last scanned.
    pub fn version_size(&self, path: &str) -> Result<u64> {
        Ok(self
            .conn
            .prepare_cached("SELECT file_size FROM versions WHERE path = ?1")?
            .query_row([path], |r| r.get(0))?)
    }

    pub fn choose_version(&self, sample_id: &str, path: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO chosen_versions (sample_id, path) VALUES (?1, ?2)
             ON CONFLICT(sample_id) DO UPDATE SET path = excluded.path",
            params![sample_id, path],
        )?;
        Ok(())
    }

    /// Every Chosen Version's path by Sample identity, in the Library or not.
    pub fn chosen_versions(&self) -> Result<BTreeMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT sample_id, path FROM chosen_versions")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn replace_chosen_versions(
        conn: &Connection,
        chosen: &BTreeMap<String, String>,
    ) -> Result<()> {
        conn.execute("DELETE FROM chosen_versions", [])?;
        let mut insert =
            conn.prepare("INSERT INTO chosen_versions (sample_id, path) VALUES (?1, ?2)")?;
        for (id, path) in chosen {
            insert.execute([id, path])?;
        }
        Ok(())
    }

    pub fn replace_pack_folders(conn: &Connection, folders: &[String]) -> Result<()> {
        conn.execute("DELETE FROM pack_folders", [])?;
        let mut insert = conn.prepare("INSERT OR IGNORE INTO pack_folders (path) VALUES (?1)")?;
        for folder in folders {
            insert.execute([folder])?;
        }
        Ok(())
    }

    /// Folders marked as Packs, Library-relative, in order.
    pub fn pack_folders(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM pack_folders ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn mark_pack(&self, folder: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO pack_folders (path) VALUES (?1)",
            [folder],
        )?;
        Ok(())
    }

    pub fn unmark_pack(&self, folder: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pack_folders WHERE path = ?1", [folder])?;
        Ok(())
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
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

    pub fn chosen_settings(&self) -> Result<ChosenSettings> {
        Ok(ChosenSettings {
            library_root: self.setting(LIBRARY_ROOT)?,
            skip_list: match self.setting(SKIP_LIST)? {
                Some(_) => Some(self.skip_list()?),
                None => None,
            },
            card: self.card_choice()?,
            preview_volume: self.setting(PREVIEW_VOLUME)?.and_then(|v| v.parse().ok()),
            audio_cache_limit: self
                .setting(AUDIO_CACHE_LIMIT)?
                .and_then(|v| v.parse().ok()),
        })
    }

    /// Make every setting a Backup holds what `settings` says. A different
    /// Library Root drops the old root's Samples.
    pub fn replace_settings(&self, tx: &Connection, settings: &ChosenSettings) -> Result<()> {
        if self.setting(LIBRARY_ROOT)? != settings.library_root {
            Self::forget_scan(tx)?;
        }
        let card = settings.card.as_ref();
        for (key, value) in [
            (LIBRARY_ROOT, settings.library_root.clone()),
            (SKIP_LIST, settings.skip_list.as_ref().map(|l| l.join("\n"))),
            (CARD_VOLUME_ID, card.map(|c| c.volume_id.clone())),
            (CARD_LABEL, card.map(|c| c.label.clone())),
            (
                PREVIEW_VOLUME,
                settings.preview_volume.map(|v| v.to_string()),
            ),
            (
                AUDIO_CACHE_LIMIT,
                settings.audio_cache_limit.map(|b| b.to_string()),
            ),
        ] {
            match value {
                Some(value) => Self::set_setting(tx, key, &value)?,
                None => {
                    tx.execute("DELETE FROM settings WHERE key = ?1", [key])?;
                }
            }
        }
        Ok(())
    }

    /// The skip list: the user's, or the default until they edit it. Entries
    /// are stored one per line (folder names cannot hold a line break).
    pub fn skip_list(&self) -> Result<Vec<String>> {
        Ok(match self.setting(SKIP_LIST)? {
            Some(list) => list.lines().map(str::to_string).collect(),
            None => DEFAULT_SKIP_LIST.iter().map(|e| e.to_string()).collect(),
        })
    }

    pub fn set_skip_list(&self, entries: &[String]) -> Result<()> {
        Self::set_setting(&self.conn, SKIP_LIST, &entries.join("\n"))
    }

    /// The user's chosen Card, if any.
    pub fn card_choice(&self) -> Result<Option<CardChoice>> {
        Ok(match self.setting(CARD_VOLUME_ID)? {
            Some(volume_id) => Some(CardChoice {
                volume_id,
                label: self.setting(CARD_LABEL)?.unwrap_or_default(),
            }),
            None => None,
        })
    }

    /// Remember the user's chosen Card.
    pub fn set_card_choice(&self, choice: &CardChoice) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        Self::set_setting(&tx, CARD_VOLUME_ID, &choice.volume_id)?;
        Self::set_setting(&tx, CARD_LABEL, &choice.label)?;
        tx.commit()?;
        Ok(())
    }

    pub fn backup_folder(&self) -> Result<Option<PathBuf>> {
        Ok(self.setting(BACKUP_FOLDER)?.map(PathBuf::from))
    }

    pub fn set_backup_folder(&self, folder: &Path) -> Result<()> {
        Self::set_setting(&self.conn, BACKUP_FOLDER, &folder.to_string_lossy())
    }

    /// The Sample list's column widths, without any that are damaged.
    pub fn column_widths(&self) -> Result<BTreeMap<String, u32>> {
        let stored: BTreeMap<String, serde_json::Value> = self
            .setting(COLUMN_WIDTHS)?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        Ok(stored
            .into_iter()
            .filter_map(|(column, width)| Some((column, width.as_u64()?.try_into().ok()?)))
            .collect())
    }

    pub fn set_column_widths(&self, widths: &BTreeMap<String, u32>) -> Result<()> {
        let widths = serde_json::to_string(widths).expect("widths serialise");
        Self::set_setting(&self.conn, COLUMN_WIDTHS, &widths)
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
        Self::forget_scan(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn forget_scan(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "DELETE FROM samples; DELETE FROM versions; DELETE FROM scan_headers;
             DELETE FROM multisample_notes;",
        )?;
        library_query::replace_series(conn, &[])?;
        Ok(())
    }

    /// Regroup every Sample in the Catalog into Multisamples, and the Samples
    /// left over into Series, replacing the previous grouping. Works from the
    /// whole samples table, however it was filled, so it stays right after a
    /// partial (incremental) scan too.
    pub fn regroup_samples(&self) -> Result<()> {
        let samples: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare("SELECT id, name FROM samples")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        let names = || {
            samples
                .iter()
                .map(|(id, name)| (id.as_str(), name.as_str()))
        };
        let mut multisamples = multisample::group(names());
        let notes: HashSet<&str> = multisamples
            .iter()
            .flat_map(|m| m.notes.iter().map(|n| n.sample_id.as_str()))
            .collect();
        let series = series::group(names().filter(|(id, _)| !notes.contains(id)));
        let (midi_numbered, series) = multisample::take_midi_numbered(series);
        multisamples.extend(midi_numbered);
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM multisample_notes", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO multisample_notes
                    (sample_id, multisample_id, multisample_name, note, pitch, stand_in_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for m in &multisamples {
                let stand_in = &m.stand_in().sample_id;
                for n in &m.notes {
                    insert.execute(params![
                        n.sample_id,
                        m.id,
                        m.name,
                        n.note,
                        n.pitch,
                        stand_in
                    ])?;
                }
            }
        }
        tx.execute_batch(
            "UPDATE samples SET list_key = id WHERE list_key <> id;
             UPDATE samples SET list_key =
                (SELECT multisample_id FROM multisample_notes WHERE sample_id = samples.id)
             WHERE id IN (SELECT sample_id FROM multisample_notes);",
        )?;
        library_query::replace_series(&tx, &series)?;
        tx.commit()?;
        Ok(())
    }

    /// Every Multisample, ordered by id, with its notes in pitch order.
    pub fn multisamples(&self) -> Result<Vec<Multisample>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.multisample_id, m.multisample_name, s.pack, m.sample_id, m.note, m.pitch
             FROM multisample_notes m JOIN samples s ON s.id = m.sample_id
             ORDER BY m.multisample_id, m.pitch",
        )?;
        let mut rows = stmt.query([])?;
        let mut out: Vec<Multisample> = Vec::new();
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            if out.last().is_none_or(|m| m.id != id) {
                out.push(Multisample {
                    id,
                    name: r.get(1)?,
                    pack: r.get(2)?,
                    notes: Vec::new(),
                });
            }
            out.last_mut()
                .expect("pushed above")
                .notes
                .push(MultisampleNote {
                    sample_id: r.get(3)?,
                    note: r.get(4)?,
                    pitch: r.get(5)?,
                });
        }
        Ok(out)
    }
}
