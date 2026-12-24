//! The Card view: what is actually on the Card, read fresh each time and
//! reconciled with the record file.

use crate::card_record::{is_record_file, on_card, CardRecord, RecordedFile, MANAGED_FOLDER};
use crate::{Core, Error, Result, SoundType};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What is on the Card now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardContents {
    /// The Managed Folder: one entry per folder holding files, by Crate folder,
    /// then Sound Type in the fixed list's order (any other name after).
    pub managed: Vec<CardFolder>,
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

/// One folder of the Managed Folder, such as `Techno Kit/KICK`. Its name is the
/// folder's on the Card, whose Sound Type can differ from its Samples' Sound
/// Type now (ADR 0001).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardFolder {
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
    /// Library-relative path of the Version that was copied; `None` if unrecognised.
    pub origin: Option<String>,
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
                let found = match on_disk.remove(&file.card_path.to_lowercase()) {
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
                    origin: Some(file.version_path.clone()),
                }
            })
            .collect();
        files.extend(on_disk.into_values().map(|(card_path, size)| CardFile {
            name: file_name(&card_path).to_string(),
            card_path,
            size,
            state: CardFileState::Unrecognised,
            sample_id: None,
            origin: None,
        }));

        let mut folders: Vec<CardFolder> = Vec::new();
        for file in files {
            let folder_name = folder_of(&file.card_path);
            match folders.iter_mut().find(|f| f.name == folder_name) {
                Some(folder) => folder.files.push(file),
                None => folders.push(CardFolder {
                    name: folder_name,
                    files: vec![file],
                }),
            }
        }
        for folder in &mut folders {
            folder.files.sort_by_key(|f| f.name.to_lowercase());
        }
        folders.sort_by_key(|f| folder_order(&f.name));
        Ok(CardContents {
            managed: folders,
            outside: outside_files(&card.root),
            used_bytes: card.total_bytes.saturating_sub(card.free_bytes),
            free_bytes: card.free_bytes,
            total_bytes: card.total_bytes,
        })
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
        Ok(present_samples(&record.files, &on_disk))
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
        Ok(present_samples(in_folder.into_values(), &on_disk))
    }

    /// The file to play to audition a file of the Managed Folder, straight
    /// from the Card. Only a file in the Managed Folder is handed out, so the
    /// player can never be pointed elsewhere.
    pub fn card_preview_file(&self, card_path: &str) -> Result<PathBuf> {
        let card = self.plugged_in_card()?;
        let on_disk = managed_files(&card.root)?;
        let (found, _) = on_disk
            .get(&card_path.to_lowercase())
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
            .map(|f| f.card_path.to_lowercase())
            .collect();
        if let Some(stranger) = card_paths.iter().find(|path| {
            let key = path.to_lowercase();
            !on_disk.contains_key(&key) && !recorded.contains(&key)
        }) {
            return Err(Error::NotInManagedFolder(stranger.clone()));
        }
        // Before anything is erased, so that what an interrupted Upload left
        // beside the Record file cannot bring a removed file back into it.
        let record = CardRecord::settle(&card.root)?;
        let mut gone = Vec::new();
        for path in card_paths {
            if let Some((found, _)) = on_disk.get(&path.to_lowercase()) {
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

/// Identities of the Samples whose recorded file is on the Card, in order,
/// each once.
fn present_samples<'a>(
    recorded: impl IntoIterator<Item = &'a RecordedFile>,
    on_disk: &HashMap<String, (String, u64)>,
) -> Vec<String> {
    let present: BTreeSet<&str> = recorded
        .into_iter()
        .filter(|f| on_disk.contains_key(&f.card_path.to_lowercase()))
        .map(|f| f.sample_id.as_str())
        .collect();
    present.into_iter().map(str::to_string).collect()
}

/// Every file in the Managed Folder but the app's own, keyed by its Card
/// path lower-cased (the Card's file system ignores case): its Card path and size.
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
                found.insert(card_path.to_lowercase(), (card_path, metadata.len()));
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

/// The folder inside the Managed Folder of a Card path: `Techno Kit/KICK` for
/// `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
fn folder_of(card_path: &str) -> String {
    let prefix = format!("/{MANAGED_FOLDER}/");
    let inside = card_path.strip_prefix(&prefix).unwrap_or(card_path);
    match inside.rsplit_once('/') {
        Some((folder, _)) => folder.to_string(),
        None => String::new(),
    }
}

fn folder_order(name: &str) -> (String, usize, String) {
    let (crate_folder, sound_type) = name.split_once('/').unwrap_or((name, ""));
    let position = SoundType::ALL
        .iter()
        .position(|t| t.as_str() == sound_type)
        .unwrap_or(SoundType::ALL.len());
    (
        crate_folder.to_lowercase(),
        position,
        sound_type.to_lowercase(),
    )
}
