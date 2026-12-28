//! Backups: the user's choices, copied to a small file so that a lost Catalog
//! costs only a Rescan. Everything is kept by Sample identity, whether or not
//! the Sample is in the Library now.

use crate::card_namer::crate_folder_name;
use crate::card_record::card_key;
use crate::catalog::{
    all_sound_type_overrides, all_user_tags, replace_sound_type_overrides, replace_user_tags,
    settle_joined, Catalog, ChosenSettings,
};
use crate::checks::{all_checks, replace_checks};
use crate::crates::{all_crates, crate_name, replace_crates, CrateContents};
use crate::{Core, Error, Result, SoundType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

const FORMAT: &str = "sample-library-backup";
const VERSION: u32 = 1;
const AUTOMATIC_BACKUPS_KEPT: usize = 10;

/// A date and time on the PC's clock, as `2026-07-01 09:30:05`: sorts in time
/// order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct LocalTime(String);

impl LocalTime {
    pub fn now() -> Result<Self> {
        // SQLite knows the PC's time zone, which the standard library does not.
        let now: String = rusqlite::Connection::open_in_memory()?.query_row(
            "SELECT datetime('now', 'localtime')",
            [],
            |r| r.get(0),
        )?;
        Ok(LocalTime(now))
    }

    /// The time written as `2026-07-01 09:30:05`.
    pub fn parse(text: &str) -> Option<Self> {
        const SHAPE: &[u8] = b"0000-00-00 00:00:00";
        let fits = text.len() == SHAPE.len()
            && text.bytes().zip(SHAPE).all(|(c, shape)| match shape {
                b'0' => c.is_ascii_digit(),
                _ => c == *shape,
            });
        fits.then(|| LocalTime(text.to_string()))
    }

    fn day(&self) -> &str {
        &self.0[..10]
    }

    /// The time as file names have it, which cannot hold a colon.
    fn stamp(&self) -> String {
        self.0.replace(':', "-")
    }
}

impl From<LocalTime> for String {
    fn from(time: LocalTime) -> String {
        time.0
    }
}

impl TryFrom<String> for LocalTime {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Self, String> {
        LocalTime::parse(&text).ok_or_else(|| format!("{text:?} is not a date and time"))
    }
}

/// Everything a Restore replaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    settings: ChosenSettings,
    pack_folders: Vec<String>,
    user_tags: BTreeMap<String, Vec<String>>,
    crates: Vec<CrateContents>,
    checks: Vec<String>,
    chosen_versions: BTreeMap<String, String>,
    sound_types: BTreeMap<String, SoundType>,
}

impl Choices {
    /// Whether nothing was chosen for any Sample, Crate or Pack: a new
    /// Catalog, or a lost one, whatever its settings.
    fn is_empty(&self) -> bool {
        // Destructured so that a new kind of choice cannot be forgotten here.
        let Choices {
            settings: _,
            pack_folders,
            user_tags,
            crates,
            checks,
            chosen_versions,
            sound_types,
        } = self;
        pack_folders.is_empty()
            && user_tags.is_empty()
            && crates.is_empty()
            && checks.is_empty()
            && chosen_versions.is_empty()
            && sound_types.is_empty()
    }

    /// Why a Restore could not save these, if so.
    fn fault(&self) -> Option<String> {
        for (i, c) in self.crates.iter().enumerate() {
            if crate_name(&c.name).is_err() {
                return Some("a Crate has no name".to_string());
            }
            let same = |other: &CrateContents| other.name.eq_ignore_ascii_case(&c.name);
            if self.crates[..i].iter().any(same) {
                return Some(format!("two Crates are named {:?}", c.name));
            }
            let Some(folder) = &c.folder else { continue };
            // An Upload writes there, so it must not lead out of the Managed Folder.
            if crate_folder_name(folder, "") != *folder {
                return Some(format!("a Crate cannot have the folder {folder:?}"));
            }
            let shares = |other: &CrateContents| {
                let theirs = other.folder.as_deref().map(card_key);
                theirs == Some(card_key(folder))
            };
            if self.crates[..i].iter().any(shares) {
                return Some(format!("two Crates have the folder {folder:?}"));
            }
        }
        None
    }
}

/// Why a Backup was written, which decides whether it may be deleted again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Manual,
    Automatic,
    BeforeRestore,
}

impl Kind {
    /// What the file name says after the time.
    fn suffix(self) -> &'static str {
        match self {
            Kind::Manual => "",
            Kind::Automatic => " (automatic)",
            Kind::BeforeRestore => " (before restore)",
        }
    }

    fn suffix_and_extension(self) -> String {
        format!("{}.json", self.suffix())
    }
}

/// When an automatic Backup of this file name was made, and its number among
/// those of the same second; `None` for any other file's name.
fn automatic_backup_time(name: &str) -> Option<(LocalTime, u32)> {
    let rest = name
        .strip_prefix("Backup ")?
        .strip_suffix(Kind::Automatic.suffix_and_extension().as_str())?;
    let (stamp, number) = rest.split_at_checked("2026-07-01 09-30-05".len())?;
    let (day, time) = stamp.split_at("2026-07-01".len());
    let time = LocalTime::parse(&format!("{day}{}", time.replace('-', ":")))?;
    let number = match number {
        "" => 1,
        _ => number.strip_prefix(' ')?.parse().ok()?,
    };
    Some((time, number))
}

/// The part of a Backup every format version has.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupFile {
    format: String,
    version: u32,
    kind: Kind,
    created: LocalTime,
    choices: Choices,
}

impl BackupFile {
    fn read(path: &Path) -> Result<Self> {
        let bad = |why: String| Error::BadBackup(path.to_path_buf(), why);
        let text = fs::read(path)?;
        let header: Header = serde_json::from_slice(&text).map_err(|e| bad(e.to_string()))?;
        if header.format != FORMAT {
            return Err(bad(format!("its format is {:?}", header.format)));
        }
        if header.version > VERSION {
            return Err(Error::NewerBackup(path.to_path_buf()));
        }
        let file: BackupFile = serde_json::from_slice(&text).map_err(|e| bad(e.to_string()))?;
        match file.choices.fault() {
            Some(why) => Err(bad(why)),
            None => Ok(file),
        }
    }
}

/// What a Backup holds, for the user to confirm before restoring it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupDescription {
    pub created: LocalTime,
    /// How many Samples have a User Tag. Like every count here, it includes
    /// Samples not in the Library now.
    pub tagged_samples: usize,
    pub crates: usize,
    pub checks: usize,
    pub chosen_versions: usize,
    pub sound_types: usize,
    pub pack_folders: usize,
    pub library_root: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreSummary {
    /// The Backup made of the choices the Restore replaced.
    pub previous: PathBuf,
    /// Whether the Library Root, Pack marks or skip list changed, which only
    /// apply from the next Rescan.
    pub rescan_needed: bool,
}

/// A Backup ready to be written, taken out of the core so that a slow Backup
/// folder does not hold up other commands.
pub struct BackupJob {
    folder: Option<PathBuf>,
    library_root: Option<PathBuf>,
    card_root: Option<PathBuf>,
    file: BackupFile,
}

impl BackupJob {
    pub fn run(self) -> Result<PathBuf> {
        let folder = self.usable_folder()?;
        self.write(folder)
            .map_err(|e| Error::BackupNotWritten(folder.clone(), e))
    }

    /// The Backup folder, checked each time: the Library Root or the Card may
    /// have changed since the folder was chosen.
    fn usable_folder(&self) -> Result<&PathBuf> {
        let folder = self.folder.as_ref().ok_or(Error::NoBackupFolder)?;
        let (library, card) = (self.library_root.as_deref(), self.card_root.as_deref());
        check_backup_folder(folder, library, card)?;
        Ok(folder)
    }

    fn write(&self, folder: &Path) -> std::io::Result<PathBuf> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_vec_pretty(&self.file).expect("a Backup serialises");
        let path = self.free_path(folder);
        // Written under another name first, so an interrupted write never
        // leaves a file that looks like a Backup.
        let partial = path.with_extension("partial");
        let mut file = File::create_new(&partial)?;
        let written = file.write_all(&text).and_then(|()| file.sync_all());
        drop(file);
        if let Err(e) = written.and_then(|()| fs::rename(&partial, &path)) {
            let _ = fs::remove_file(&partial);
            return Err(e);
        }
        Ok(path)
    }

    /// A path no file has yet, named after the Backup's time and kind.
    fn free_path(&self, folder: &Path) -> PathBuf {
        let stamp = self.file.created.stamp();
        let end = self.file.kind.suffix_and_extension();
        std::iter::once(String::new())
            .chain((2..).map(|n| format!(" {n}")))
            .map(|n| folder.join(format!("Backup {stamp}{n}{end}")))
            .find(|path| !path.exists() && !path.with_extension("partial").exists())
            .expect("some number is free")
    }
}

pub struct AutomaticBackupJob(BackupJob);

impl AutomaticBackupJob {
    /// Write the Backup and delete the oldest automatic ones beyond the ten
    /// newest. Returns `None`, writing nothing, if there is one from today
    /// already, the choices are those of the newest one, or there are none.
    /// One dated later than this one was made while the clock was wrong: it
    /// says nothing about what changed since, and is the first to be deleted.
    pub fn run_if_due(self) -> Result<Option<PathBuf>> {
        let BackupFile {
            choices, created, ..
        } = &self.0.file;
        if choices.is_empty() {
            return Ok(None);
        }
        let folder = self.0.usable_folder()?.clone();
        let now = created.clone();
        let earlier = automatic_backups(&folder, &now)
            .map_err(|e| Error::BackupFolderUnreadable(folder.clone(), e))?;
        let unchanged = earlier
            .first()
            .is_some_and(|b| b.time <= now && b.file.choices == *choices);
        if unchanged || earlier.iter().any(|b| b.time.day() == now.day()) {
            return Ok(None);
        }
        let path = self.0.run()?;
        if let Ok(backups) = automatic_backups(&folder, &now) {
            for old in backups.iter().skip(AUTOMATIC_BACKUPS_KEPT) {
                // One that can't be deleted now is tried again next time.
                let _ = fs::remove_file(&old.path);
            }
        }
        Ok(Some(path))
    }
}

struct AutomaticBackup {
    time: LocalTime,
    path: PathBuf,
    file: BackupFile,
}

/// The automatic Backups in `folder`, newest first, with those dated after
/// `now` at the end. A file must have both the name and the contents of one,
/// so that no other file is ever deleted.
fn automatic_backups(folder: &Path, now: &LocalTime) -> std::io::Result<Vec<AutomaticBackup>> {
    let mut found = Vec::new();
    match fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                if let Some(time) = name.to_str().and_then(automatic_backup_time) {
                    found.push((time, entry.path()));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    found.sort_by(|a, b| b.cmp(a));
    found.sort_by_key(|((time, _), _)| time > now);
    Ok(found
        .into_iter()
        .filter_map(|((time, _), path)| {
            let file = BackupFile::read(&path).ok()?;
            (file.kind == Kind::Automatic).then_some(AutomaticBackup { time, path, file })
        })
        .collect())
}

fn check_backup_folder(
    folder: &Path,
    library_root: Option<&Path>,
    card_root: Option<&Path>,
) -> Result<()> {
    if library_root.is_some_and(|root| is_inside(folder, root)) {
        return Err(Error::BackupFolderInLibrary(folder.to_path_buf()));
    }
    if card_root.is_some_and(|root| is_inside(folder, root)) {
        return Err(Error::BackupFolderOnCard(folder.to_path_buf()));
    }
    Ok(())
}

/// Whether `path` is `folder` or in it, however each is written: any case, a
/// mapped drive letter or a network path, through a link.
fn is_inside(path: &Path, folder: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        real_path(p)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    parts(path).starts_with(&parts(folder))
}

/// `path` with its links and drive letter resolved as far as it exists.
fn real_path(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let resolved = path.ancestors().find_map(|existing| {
        let real = existing.canonicalize().ok()?;
        Some(real.join(path.strip_prefix(existing).ok()?))
    });
    resolved.unwrap_or(path)
}

impl Core {
    /// Choose where Backups are written. The folder is created when first
    /// needed. Refused inside the Library Root or on the Card.
    pub fn set_backup_folder(&self, folder: &Path) -> Result<()> {
        let folder = std::path::absolute(folder)?;
        let library_root = self.catalog.library_root()?;
        let card = self.card()?.map(|card| card.root);
        check_backup_folder(&folder, library_root.as_deref(), card.as_deref())?;
        self.catalog.set_backup_folder(&folder)
    }

    pub(crate) fn backup_folder(&self) -> Result<Option<PathBuf>> {
        Ok(self
            .catalog
            .backup_folder()?
            .or_else(|| self.default_backup_folder.clone()))
    }

    /// Write the automatic Backup if one is due: call it when the app opens.
    /// Returns its path, or `None` if none was due.
    pub fn back_up_if_due(&self, now: &LocalTime) -> Result<Option<PathBuf>> {
        self.start_automatic_backup(now)?.run_if_due()
    }

    pub fn start_automatic_backup(&self, now: &LocalTime) -> Result<AutomaticBackupJob> {
        Ok(AutomaticBackupJob(self.backup_job(Kind::Automatic, now)?))
    }

    /// Write the user's choices to a new file in the Backup folder; returns its
    /// path. `now` names and dates it.
    pub fn back_up_now(&self, now: &LocalTime) -> Result<PathBuf> {
        self.start_backup(now)?.run()
    }

    /// Everything [`Core::back_up_now`] needs from the Catalog, to
    /// [run](BackupJob::run) without holding the core.
    pub fn start_backup(&self, now: &LocalTime) -> Result<BackupJob> {
        self.backup_job(Kind::Manual, now)
    }

    fn backup_job(&self, kind: Kind, now: &LocalTime) -> Result<BackupJob> {
        Ok(BackupJob {
            folder: self.backup_folder()?,
            library_root: self.catalog.library_root()?,
            card_root: self.card()?.map(|card| card.root),
            file: BackupFile {
                format: FORMAT.to_string(),
                version: VERSION,
                kind,
                created: now.clone(),
                choices: self.choices()?,
            },
        })
    }

    /// What the Backup at `path` holds. Fails as [`Core::restore`] would if the
    /// file is no Backup, is damaged or was made by a newer version. Needs no
    /// core, so a slow file does not hold up other commands.
    pub fn describe_backup(path: &Path) -> Result<BackupDescription> {
        let BackupFile {
            created, choices, ..
        } = BackupFile::read(path)?;
        Ok(BackupDescription {
            created,
            tagged_samples: choices.user_tags.len(),
            crates: choices.crates.len(),
            checks: choices.checks.len(),
            chosen_versions: choices.chosen_versions.len(),
            sound_types: choices.sound_types.len(),
            pack_folders: choices.pack_folders.len(),
            library_root: choices.settings.library_root.map(PathBuf::from),
        })
    }

    /// Replace all the user's choices with those in the Backup at `path`, after
    /// backing up the current ones. Changes nothing if either fails. The Backup
    /// folder stays as it is: it belongs to this PC.
    pub fn restore(&self, path: &Path, now: &LocalTime) -> Result<RestoreSummary> {
        let file = BackupFile::read(path)?;
        let previous = self
            .backup_job(Kind::BeforeRestore, now)
            .and_then(BackupJob::run)
            .map_err(|e| Error::RestoreNotBackedUp(Box::new(e)))?;
        let before = self.get_settings()?;
        self.replace_choices(&file.choices)?;
        let after = self.get_settings()?;
        // The Restore is done; the next preview evicts anyway if this fails.
        let _ = self.preview.evict_audio(after.audio_cache_limit);
        Ok(RestoreSummary {
            previous,
            rescan_needed: before.library_root != after.library_root
                || before.pack_folders != after.pack_folders
                || before.skip_list != after.skip_list,
        })
    }

    fn choices(&self) -> Result<Choices> {
        let conn = &self.catalog.conn;
        Ok(Choices {
            settings: self.catalog.chosen_settings()?,
            pack_folders: self.catalog.pack_folders()?,
            user_tags: all_user_tags(conn)?,
            crates: all_crates(conn)?,
            checks: all_checks(conn)?,
            chosen_versions: self.catalog.chosen_versions()?,
            sound_types: all_sound_type_overrides(conn)?,
        })
    }

    fn replace_choices(&self, choices: &Choices) -> Result<()> {
        let Choices {
            settings,
            pack_folders,
            user_tags,
            crates,
            checks,
            chosen_versions,
            sound_types,
        } = choices;
        let tx = self.catalog.conn.unchecked_transaction()?;
        self.catalog.replace_settings(&tx, settings)?;
        Catalog::replace_pack_folders(&tx, pack_folders)?;
        replace_user_tags(&tx, user_tags)?;
        replace_crates(&tx, crates)?;
        replace_checks(&tx, checks)?;
        Catalog::replace_chosen_versions(&tx, chosen_versions)?;
        replace_sound_type_overrides(&tx, sound_types)?;
        settle_joined(&tx)?;
        tx.commit()?;
        Ok(())
    }
}
