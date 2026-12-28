//! The Card view: what is actually on the Card, read fresh each time and
//! reconciled with the record file.

use crate::card_record::{
    card_key, is_record_file, on_card, CardRecord, RecordedFile, MANAGED_FOLDER,
};
use crate::crates::member_ids;
use crate::{Core, Crate, Error, Result, SoundType};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What is on the Card now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardContents {
    /// The Managed Folder: each folder directly in it that holds files, by name.
    pub managed: Vec<CrateFolder>,
    /// Every file outside the Managed Folder, by path: shown, never touched.
    pub outside: Vec<OutsideFile>,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// A file on the Card outside the Managed Folder, such as a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutsideFile {
    /// From the Card root, e.g. `/Songs/Techno Jam.m8s`.
    pub path: String,
    pub size: u64,
}

/// One folder directly in the Managed Folder, such as `Techno Kit`: a Crate's,
/// or one no Crate has (its Crate was deleted, or it was put there by hand).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrateFolder {
    /// The folder's name on the Card; empty for files directly in `/LIB`.
    pub name: String,
    /// The Crate whose folder it is, by its name now.
    pub crate_name: Option<String>,
    pub totals: FolderTotals,
    /// By Sound Type in the fixed list's order, any other name after.
    pub folders: Vec<CardFolder>,
}

/// What a [`CrateFolder`] says without listing its files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct FolderTotals {
    /// Every file listed, Missing ones too.
    pub files: usize,
    /// Bytes on the Card, where a Missing file takes none.
    pub size: u64,
    pub missing: usize,
    pub unrecognised: usize,
    /// A Missing file can be counted here as well.
    pub left_crate: usize,
}

impl FolderTotals {
    fn of(folders: &[CardFolder]) -> FolderTotals {
        let mut totals = FolderTotals::default();
        for file in folders.iter().flat_map(|f| &f.files) {
            totals.files += 1;
            match file.state {
                CardFileState::Present => totals.size += file.size,
                CardFileState::Missing => totals.missing += 1,
                CardFileState::Unrecognised => {
                    totals.size += file.size;
                    totals.unrecognised += 1;
                }
            }
            totals.left_crate += usize::from(file.left_crate);
        }
        totals
    }
}

/// One folder inside a Crate's, such as `KICK`. A Sample in it can have another
/// Sound Type by now (ADR 0001).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardFolder {
    /// From the Crate's folder; empty for files directly in that.
    pub name: String,
    pub files: Vec<CardFile>,
}

/// One file of the Managed Folder, on the Card or recorded as there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardFile {
    /// From the Card root, e.g. `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
    pub card_path: String,
    pub name: String,
    /// Bytes on the Card, or as recorded for a missing file.
    pub size: u64,
    pub state: CardFileState,
    /// The identity of the Sample it holds; `None` if unrecognised.
    pub sample_id: Option<String>,
    /// Whether it holds a joined Multisample, `sample_id` being its stand-in note.
    pub joined: bool,
    /// Library-relative path of the Version that was copied; `None` if unrecognised.
    pub origin: Option<String>,
    /// Whether its Sample was taken out of the Crate whose folder it is in, or
    /// is there now as a joined Multisample where this is one note, or the
    /// other way round. A
    /// Sample the last Rescan did not find is still in its Crate.
    pub left_crate: bool,
}

/// How a file of the Managed Folder agrees with the record file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardFileState {
    /// Recorded and on the Card.
    Present,
    /// Recorded, but not on the Card.
    Missing,
    /// On the Card, but not recorded: not put there by an Upload.
    Unrecognised,
}

impl Core {
    /// Read the Card: its Managed Folder reconciled with the record file. The
    /// Card must be chosen and plugged in. Reads only.
    pub fn card_contents(&self) -> Result<CardContents> {
        let card = self.plugged_in_card()?;
        let mut on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        let mut files: Vec<CardFile> = record
            .files
            .iter()
            .map(|file| {
                let found = match on_disk.remove(&card_key(&file.card_path)) {
                    Some((_, size)) => Some(size),
                    // A running Upload may have put it there since the listing.
                    None => std::fs::metadata(on_card(&card.root, &file.card_path))
                        .ok()
                        .filter(|m| m.is_file())
                        .map(|m| m.len()),
                };
                CardFile {
                    name: file_name(&file.card_path).to_string(),
                    card_path: file.card_path.clone(),
                    size: found.unwrap_or(file.size),
                    state: match found {
                        Some(_) => CardFileState::Present,
                        None => CardFileState::Missing,
                    },
                    sample_id: Some(file.sample_id.clone()),
                    joined: file.joined,
                    origin: Some(file.version_path.clone()),
                    left_crate: false,
                }
            })
            .collect();
        files.extend(on_disk.into_values().map(|(card_path, size)| CardFile {
            name: file_name(&card_path).to_string(),
            card_path,
            size,
            state: CardFileState::Unrecognised,
            sample_id: None,
            joined: false,
            origin: None,
            left_crate: false,
        }));

        let mut managed = by_crate_folder(files);
        self.match_to_crates(&mut managed)?;
        for folder in &mut managed {
            folder.totals = FolderTotals::of(&folder.folders);
        }
        Ok(CardContents {
            managed,
            outside: outside_files(&card.root),
            used_bytes: card.total_bytes.saturating_sub(card.free_bytes),
            free_bytes: card.free_bytes,
            total_bytes: card.total_bytes,
        })
    }

    /// Fill in what the Crates say about their folders. A Crate not yet Uploaded
    /// has none, even where its first Upload would carry on in one of these.
    fn match_to_crates(&self, folders: &mut [CrateFolder]) -> Result<()> {
        let _reads = self.catalog.conn.unchecked_transaction()?;
        let owners: HashMap<String, Crate> = self
            .list_crates()?
            .into_iter()
            .filter_map(|c| Some((card_key(c.folder.as_deref()?), c)))
            .collect();
        for folder in folders {
            let Some(owner) = owners.get(&card_key(&folder.name)) else {
                continue;
            };
            folder.crate_name = Some(owner.name.clone());
            let members: HashSet<String> = member_ids(&self.catalog.conn, owner.id)?
                .into_iter()
                .collect();
            for file in folder.folders.iter_mut().flat_map(|f| &mut f.files) {
                file.left_crate = match &file.sample_id {
                    Some(id) => !members.contains(id) || !self.is_as_uploaded(id, file.joined)?,
                    None => false,
                };
            }
        }
        Ok(())
    }

    /// Whether a file Uploaded for a Sample, `joined` or not, is still what an
    /// Upload would put there. A Sample not in the Library can't be told.
    fn is_as_uploaded(&self, id: &str, joined: bool) -> Result<bool> {
        let joined_now = self.catalog.stand_in(id)?.is_some();
        Ok(joined == joined_now || (joined && self.catalog.sample(id)?.is_none()))
    }

    /// How many Samples of each Pack-group are on the Card now, by
    /// [`PackGroup::path`](crate::PackGroup::path), leaving out Pack-groups with
    /// none. Empty while the Card is unplugged.
    pub fn packs_on_card(&self) -> Result<HashMap<String, usize>> {
        self.catalog.count_by_pack_group(&self.samples_on_card()?)
    }

    /// Identities of the Samples on the Card now (recorded and present), in
    /// order, for the Library view's marker; each once, in however many Crates'
    /// folders it is. None while the Card is unplugged.
    pub fn samples_on_card(&self) -> Result<Vec<String>> {
        let Some(card) = self.card()? else {
            return Ok(Vec::new());
        };
        let on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        self.present_samples(&record.files, &on_disk)
    }

    /// [`Core::samples_on_card`], but only what a Crate's own folder holds, for
    /// that Crate's view: the rest is still to Upload.
    pub fn crate_samples_on_card(&self, crate_id: i64) -> Result<Vec<String>> {
        let Some(card) = self.card()? else {
            return Ok(Vec::new());
        };
        let folder = self.crate_folder(crate_id, &card.root)?;
        let on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        let in_folder = record.in_crate_folder(&folder);
        self.present_samples(in_folder.into_values(), &on_disk)
    }

    /// Identities of the Samples whose recorded file is on the Card and still
    /// what an Upload would put there, in order, each once.
    fn present_samples<'a>(
        &self,
        recorded: impl IntoIterator<Item = &'a RecordedFile>,
        on_disk: &HashMap<String, (String, u64)>,
    ) -> Result<Vec<String>> {
        let _reads = self.catalog.conn.unchecked_transaction()?;
        let mut present: BTreeSet<&str> = BTreeSet::new();
        for file in recorded {
            if on_disk.contains_key(&card_key(&file.card_path))
                && self.is_as_uploaded(&file.sample_id, file.joined)?
            {
                present.insert(&file.sample_id);
            }
        }
        Ok(present.into_iter().map(str::to_string).collect())
    }

    /// The file to play to audition a file of the Managed Folder, straight
    /// from the Card. Only a file in the Managed Folder is handed out, so the
    /// player can never be pointed elsewhere.
    pub fn card_preview_file(&self, card_path: &str) -> Result<PathBuf> {
        let card = self.plugged_in_card()?;
        let on_disk = managed_files(&card.root)?;
        let (found, _) = on_disk
            .get(&card_key(card_path))
            .ok_or_else(|| Error::NotInManagedFolder(card_path.to_string()))?;
        Ok(on_card(&card.root, found))
    }

    /// Remove: erase files from the Managed Folder and forget them in the
    /// record file; the only way anything leaves the Card. `card_paths` are as
    /// [`CardFile::card_path`] lists them; a missing file is only forgotten.
    /// Refused, changing nothing, if any is not in the Managed Folder.
    pub fn remove_from_card(&self, card_paths: &[String]) -> Result<()> {
        let card = self.plugged_in_card()?;
        let on_disk = managed_files(&card.root)?;
        let record = CardRecord::read(&card.root)?;
        let recorded: HashSet<String> = record
            .files
            .iter()
            .map(|f| card_key(&f.card_path))
            .collect();
        if let Some(stranger) = card_paths.iter().find(|path| {
            let key = card_key(path);
            !on_disk.contains_key(&key) && !recorded.contains(&key)
        }) {
            return Err(Error::NotInManagedFolder(stranger.clone()));
        }
        // Before anything is erased, so that what an interrupted Upload left
        // beside the Record file cannot bring a removed file back into it.
        let record = CardRecord::settle(&card.root)?;
        let mut gone = Vec::new();
        for path in card_paths {
            if let Some((found, _)) = on_disk.get(&card_key(path)) {
                if let Err(e) = std::fs::remove_file(on_card(&card.root, found)) {
                    // What was erased must leave the record even so.
                    record.forget(&gone, &card.root)?;
                    return Err(e.into());
                }
            }
            gone.push(path.clone());
        }
        record.forget(&gone, &card.root)
    }
}

/// Every file in the Managed Folder but the app's own, by the [`card_key`] of
/// its Card path: that path and its size.
pub(crate) fn managed_files(card_root: &Path) -> Result<HashMap<String, (String, u64)>> {
    let mut found = HashMap::new();
    let managed = card_root.join(MANAGED_FOLDER);
    if !managed.is_dir() {
        return Ok(found);
    }
    let mut folders = vec![(managed, format!("/{MANAGED_FOLDER}"))];
    while let Some((folder, card_folder)) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let card_path = format!("{card_folder}/{name}");
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                folders.push((entry.path(), card_path));
            } else if !is_record_file(&card_path) {
                found.insert(card_key(&card_path), (card_path, metadata.len()));
            }
        }
    }
    Ok(found)
}

/// Every file on the Card outside the Managed Folder, by path (any case). A
/// folder that cannot be read, such as Windows' own `System Volume
/// Information`, is left out.
fn outside_files(card_root: &Path) -> Vec<OutsideFile> {
    let mut found = Vec::new();
    let mut folders = vec![(card_root.to_path_buf(), String::new())];
    while let Some((folder, card_folder)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{card_folder}/{name}");
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                if !(card_folder.is_empty() && name.eq_ignore_ascii_case(MANAGED_FOLDER)) {
                    folders.push((entry.path(), path));
                }
            } else {
                found.push(OutsideFile {
                    path,
                    size: metadata.len(),
                });
            }
        }
    }
    found.sort_by_key(|f| f.path.to_lowercase());
    found
}

fn file_name(card_path: &str) -> &str {
    card_path.rsplit('/').next().unwrap_or_default()
}

/// A Card path's folder directly in the Managed Folder, and its folder inside
/// that: `Techno Kit` and `KICK` for `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
/// Empty where the file is not that deep.
fn folders_of(card_path: &str) -> (&str, &str) {
    let inside = card_path
        .strip_prefix('/')
        .and_then(|p| p.split_once('/'))
        .map_or(card_path, |(_, inside)| inside);
    let folder = inside.rsplit_once('/').map_or("", |(folder, _)| folder);
    folder.split_once('/').unwrap_or((folder, ""))
}

fn by_crate_folder(files: Vec<CardFile>) -> Vec<CrateFolder> {
    // The Card's file system ignores case, so the Record file and the Card can
    // write one folder differently.
    let mut crate_folders: BTreeMap<String, (String, BTreeMap<_, CardFolder>)> = BTreeMap::new();
    for file in files {
        let (crate_folder, folder) = folders_of(&file.card_path);
        let (_, folders) = crate_folders
            .entry(card_key(crate_folder))
            .or_insert_with(|| (crate_folder.to_string(), BTreeMap::new()));
        folders
            .entry(sound_type_order(folder))
            .or_insert_with(|| CardFolder {
                name: folder.to_string(),
                files: Vec::new(),
            })
            .files
            .push(file);
    }
    crate_folders
        .into_values()
        .map(|(name, folders)| CrateFolder {
            name,
            crate_name: None,
            totals: FolderTotals::default(),
            folders: folders
                .into_values()
                .map(|mut folder| {
                    folder.files.sort_by_key(|f| f.name.to_lowercase());
                    folder
                })
                .collect(),
        })
        .collect()
}

fn sound_type_order(folder: &str) -> (usize, String) {
    let key = card_key(folder);
    let position = SoundType::ALL
        .iter()
        .position(|t| t.as_str() == key)
        .unwrap_or(SoundType::ALL.len());
    (position, key)
}
