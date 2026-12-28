//! Checking: the set of Samples the user has Checked in the Library view, to
//! add to a Crate. Checks are kept in the Catalog, keyed by Sample
//! identity, so they survive restarts and Rescans.

use crate::catalog::{
    as_members, checked_with_notes, matching_sample_ids, taken_from_multisamples,
    taken_matching_sample_ids,
};
use crate::{Core, Error, LibraryQuery, Result, RowSelection};
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;

/// What is checked, as shown under the Library list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckSummary {
    /// How many checked Samples are in the Library, a joined Multisample as one.
    pub count: usize,
    /// Bytes of the chosen Version of every checked Sample, and of every note of
    /// a joined Multisample.
    pub total_size: u64,
}

pub(crate) fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- User choices: kept across Rescans, keyed by Sample identity.
        CREATE TABLE IF NOT EXISTS checks (
            sample_id TEXT PRIMARY KEY
        );",
    )
}

/// Every Sample identity with a Check, in the Library or not.
pub(crate) const CHECKED_IDS: &str = "SELECT sample_id FROM checks";

/// Checked Samples that are in the Library now. A check on a Sample that a
/// Rescan no longer finds is kept, and counts again if the Sample comes back.
pub(crate) const CHECKED: &str =
    "SELECT s.id, s.default_path FROM checks k JOIN samples s ON s.id = k.sample_id";

/// See [`crate::catalog::settle_joined`].
pub(crate) fn settle_joined(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "INSERT OR IGNORE INTO checks (sample_id)
         SELECT stand_in_id FROM joined_notes
         WHERE sample_id IN (SELECT sample_id FROM checks);
         DELETE FROM checks WHERE sample_id IN (
            SELECT sample_id FROM joined_notes WHERE sample_id <> stand_in_id);",
    )
}

/// Replace the stand-in note of each of these Multisamples, by id, that is no
/// longer joined with the notes Checking it takes now.
pub(crate) fn split_joined(conn: &Connection, multisamples: &[String]) -> rusqlite::Result<()> {
    let taken = taken_from_multisamples();
    let split: Vec<String> = conn
        .prepare(
            "SELECT DISTINCT n.multisample_id FROM checks k
             JOIN multisample_notes n ON n.sample_id = k.sample_id
             WHERE n.multisample_id IN (SELECT value FROM json_each(?1))
                AND n.sample_id NOT IN (SELECT sample_id FROM joined_notes)",
        )?
        .query_map([json(multisamples)], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute(
        "DELETE FROM checks WHERE sample_id IN (
            SELECT stand_in_id FROM multisample_notes
            WHERE multisample_id IN (SELECT value FROM json_each(?1)))",
        [json(&split)],
    )?;
    conn.execute(
        &format!("INSERT OR IGNORE INTO checks (sample_id) SELECT id FROM ({taken})"),
        [json(&split)],
    )?;
    Ok(())
}

fn json(ids: &[String]) -> String {
    serde_json::to_string(ids).expect("strings serialise")
}

/// Every checked Sample identity, in the Library or not, in order.
pub(crate) fn all_checks(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare(&format!("{CHECKED_IDS} ORDER BY sample_id"))?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// Make these Sample identities, in the Library or not, the only checked ones.
pub(crate) fn replace_checks(conn: &Connection, ids: &[String]) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM checks", [])?;
    let mut insert = conn.prepare("INSERT OR IGNORE INTO checks (sample_id) VALUES (?1)")?;
    for id in ids {
        insert.execute([id])?;
    }
    Ok(())
}

impl Core {
    /// Check Samples by identity. Checking a checked Sample changes nothing.
    /// Fails, checking none of them, if any is not in the Catalog.
    pub fn check_samples(&self, ids: &[String]) -> Result<()> {
        let tx = self.catalog.conn.unchecked_transaction()?;
        for id in ids {
            if self.catalog.sample(id)?.is_none() {
                return Err(Error::UnknownSample(id.clone()));
            }
            tx.execute(
                "INSERT OR IGNORE INTO checks (sample_id) VALUES (?1)",
                [self.catalog.member_id(id)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Check what every row matching `query`'s search and filters takes (see
    /// [`RowSelection`]), on every page (its offset and limit are ignored);
    /// returns how many Samples were not checked yet.
    pub fn check_matching(&self, query: &LibraryQuery) -> Result<usize> {
        let (ids, values) = taken_matching_sample_ids(query);
        Ok(self.catalog.conn.execute(
            &format!("INSERT OR IGNORE INTO checks (sample_id) {ids}"),
            params_from_iter(values.iter()),
        )?)
    }

    /// Uncheck every Sample matching `query`, every note of a Multisample
    /// included; returns how many were checked.
    pub fn uncheck_matching(&self, query: &LibraryQuery) -> Result<usize> {
        let (ids, values) = matching_sample_ids(query);
        Ok(self.catalog.conn.execute(
            &format!(
                "DELETE FROM checks WHERE sample_id IN ({})",
                as_members(&ids)
            ),
            params_from_iter(values.iter()),
        )?)
    }

    /// Check every Sample a Selection takes (see [`RowSelection`]); returns how
    /// many were not checked yet. Fails, checking none, if a named Sample is not
    /// in the Catalog.
    pub fn check_selected(&self, selection: &RowSelection) -> Result<usize> {
        self.known_samples(&selection.samples)?;
        let (taken, values) = self.catalog.taken_sample_ids(selection)?;
        Ok(self.catalog.conn.execute(
            &format!("INSERT OR IGNORE INTO checks (sample_id) SELECT id FROM ({taken})"),
            params_from_iter(values.iter()),
        )?)
    }

    /// Uncheck every Sample a Selection reaches; returns how many were checked.
    pub fn uncheck_selected(&self, selection: &RowSelection) -> Result<usize> {
        let (selected, values) = self.catalog.selected_sample_ids(selection)?;
        Ok(self.catalog.conn.execute(
            &format!(
                "DELETE FROM checks WHERE sample_id IN ({})",
                as_members(&selected)
            ),
            params_from_iter(values.iter()),
        )?)
    }

    /// Uncheck Samples by identity; unchecked or unknown ones are ignored.
    pub fn uncheck_samples(&self, ids: &[String]) -> Result<()> {
        let tx = self.catalog.conn.unchecked_transaction()?;
        for id in ids {
            tx.execute(
                "DELETE FROM checks WHERE sample_id = ?1",
                [self.catalog.member_id(id)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Uncheck every Sample.
    pub fn clear_checks(&self) -> Result<()> {
        self.catalog.conn.execute("DELETE FROM checks", [])?;
        Ok(())
    }

    /// Identities of the checked Samples in the Library, ordered by id.
    pub fn checked_samples(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .catalog
            .conn
            .prepare(&format!("{CHECKED} ORDER BY s.id"))?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// How many Samples are checked and the total size of their chosen Versions.
    pub fn check_summary(&self) -> Result<CheckSummary> {
        let (count, total_size): (i64, i64) = self.catalog.conn.query_row(
            &format!(
                "SELECT (SELECT COUNT(*) FROM ({CHECKED})),
                    COALESCE(SUM(COALESCE(v.file_size, s.default_size)), 0)
                 FROM ({}) k
                 JOIN samples s ON s.id = k.id
                 LEFT JOIN chosen_versions c ON c.sample_id = k.id
                 LEFT JOIN versions v ON v.path = c.path AND v.sample_id = k.id",
                checked_with_notes()
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(CheckSummary {
            count: count as usize,
            total_size: total_size as u64,
        })
    }
}
