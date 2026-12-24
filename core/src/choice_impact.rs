//! What marking or unmarking a Pack folder, or changing the Library Root,
//! would hide. User choices are kept by Sample identity, so a change that gives
//! Samples new identities leaves their choices behind under the old ones, where
//! they come back only if the change is undone.

use crate::card_record::{card_key, CardRecord};
use crate::card_view::managed_files;
use crate::catalog::{CHOSEN_VERSION_IDS, USER_TAG_AND_OVERRIDE_IDS};
use crate::checks::CHECKED_IDS;
use crate::crates::CRATE_MEMBER_IDS;
use crate::{scanner, Core, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

/// What the next Rescan would hide if a Pack folder were marked or unmarked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackChangeImpact {
    /// Samples with a User Tag, Crate membership, Check, Chosen Version or
    /// Sound Type override, one of whose Versions would belong to a Sample of
    /// another identity.
    pub samples_with_choices: usize,
    /// Samples on the Card (listed in the Record file and present), in however
    /// many Crates' folders, whose Uploaded Version would belong to a Sample of
    /// another identity, which Upload would copy again. `None` while the Card
    /// is not plugged in or cannot be read, so that it never blocks a Pack change.
    pub samples_on_card: Option<usize>,
}

fn choice_ids_sql() -> String {
    [
        USER_TAG_AND_OVERRIDE_IDS,
        CRATE_MEMBER_IDS,
        CHECKED_IDS,
        CHOSEN_VERSION_IDS,
    ]
    .join(" UNION ")
}

impl Core {
    /// What [`Core::mark_pack`] on `folder` would hide at the next Rescan.
    /// Works from the Catalog's Versions; reads nothing from the Library.
    pub fn mark_pack_impact(&self, folder: &Path) -> Result<PackChangeImpact> {
        let folder = self.library_folder(folder)?;
        let mut folders = self.catalog.pack_folders()?;
        if !folders.contains(&folder) {
            folders.push(folder);
        }
        self.pack_change_impact(&folders)
    }

    /// What [`Core::unmark_pack`] on `folder` would hide at the next Rescan.
    pub fn unmark_pack_impact(&self, folder: &Path) -> Result<PackChangeImpact> {
        let folder = self.library_folder(folder)?;
        let mut folders = self.catalog.pack_folders()?;
        folders.retain(|f| *f != folder);
        self.pack_change_impact(&folders)
    }

    /// Whether setting the Library Root to `root` would hide user choices: any
    /// User Tag, Crate membership, Check, Chosen Version or Sound Type
    /// override, all of which stay with the old root's Sample identities.
    pub fn library_root_change_hides_choices(&self, root: &Path) -> Result<bool> {
        if self.catalog.library_root()?.as_deref() == Some(root) {
            return Ok(false);
        }
        let sql = format!("SELECT EXISTS ({})", choice_ids_sql());
        Ok(self.catalog.conn.query_row(&sql, [], |r| r.get(0))?)
    }

    fn pack_change_impact(&self, pack_folders: &[String]) -> Result<PackChangeImpact> {
        let skip_list = self.catalog.skip_list()?;
        let versions = self.catalog.version_samples()?;
        let identity_changes = |path: &str, id: &str| {
            scanner::sample_identity(path, pack_folders, &skip_list).as_deref() != Some(id)
        };
        let moved: HashSet<&str> = versions
            .iter()
            .filter(|(path, id)| identity_changes(path, id))
            .map(|(_, id)| id.as_str())
            .collect();
        let with_choices = self
            .catalog
            .conn
            .prepare(&choice_ids_sql())?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let samples_on_card = self.card().ok().flatten().and_then(|card| {
            let on_disk = managed_files(&card.root).ok()?;
            let record = CardRecord::read(&card.root).ok()?;
            Some(
                record
                    .files
                    .iter()
                    .filter(|f| on_disk.contains_key(&card_key(&f.card_path)))
                    .filter(|f| versions.contains_key(&f.version_path))
                    .filter(|f| identity_changes(&f.version_path, &f.sample_id))
                    .map(|f| f.sample_id.as_str())
                    .collect::<HashSet<_>>()
                    .len(),
            )
        });
        Ok(PackChangeImpact {
            samples_with_choices: with_choices
                .iter()
                .filter(|id| moved.contains(id.as_str()))
                .count(),
            samples_on_card,
        })
    }
}
