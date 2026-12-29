//! The Sample Library core: every piece of domain behaviour sits behind the
//! [`Core`] command interface, which the UI calls over IPC and tests call directly.

mod auto_tagger;
mod backup;
mod bpm;
mod card;
mod card_namer;
mod card_record;
mod card_view;
mod catalog;
mod checks;
mod choice_impact;
mod crates;
mod import;
mod joined;
mod multisample;
mod preview;
mod scanner;
mod series;
mod upload;
mod user_tags;
mod wav;

pub use auto_tagger::SoundType;
pub use backup::{AutomaticBackupJob, BackupDescription, BackupJob, LocalTime, RestoreSummary};
pub use card::{CardChoice, Drive, Drives, SystemDrives};
pub use card_view::{
    CardContents, CardFile, CardFileState, CardFolder, CrateFolder, FolderTotals, OutsideFile,
};
use catalog::Catalog;
pub use checks::CheckSummary;
pub use choice_impact::PackChangeImpact;
pub use crates::{Crate, CrateAddition, CrateSample, PackSoundType};
pub use import::{ImportSummary, Unmatched};
use preview::PreviewCache;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
pub use upload::{
    CratePlan, EndedUpload, FailedUpload, PlannedFile, UploadJob, UploadPlan, UploadPreview,
    UploadProgress, UploadSummary, UploadedFile,
};
pub use user_tags::{TagTarget, UserTagCount};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Library Root is set")]
    NoLibraryRoot,
    #[error("catalog error: {0}")]
    Catalog(#[from] rusqlite::Error),
    #[error("no Sample at {0:?} in the Catalog")]
    UnknownSample(String),
    #[error("{path:?} is not a Version of the Sample {sample:?}")]
    UnknownVersion { sample: String, path: String },
    #[error("{0:?} is not a folder inside the Library Root")]
    OutsideLibraryRoot(PathBuf),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("no Crate with id {0}")]
    UnknownCrate(i64),
    #[error("no Pack at {0:?} in the Library")]
    UnknownPack(String),
    #[error("a Crate named {0:?} already exists")]
    CrateNameTaken(String),
    #[error("a Crate needs a name")]
    BlankCrateName,
    #[error("the Library Root changed during the Rescan; Rescan again")]
    LibraryRootChanged,
    #[error("a Tag needs a name")]
    BlankTagName,
    #[error("no drive with volume identity {0:?} is plugged in")]
    UnknownDrive(String),
    #[error("no M8 Card is chosen yet; choose one first")]
    NoCardChosen,
    #[error("the M8 Card {0:?} is not plugged in")]
    CardNotPlugged(String),
    #[error(
        "the Upload needs {} but the Card has only {} free; nothing was copied",
        megabytes(*needed),
        megabytes(*free)
    )]
    CardFull { needed: u64, free: u64 },
    #[error("the Card's record file {0:?} cannot be read ({1}); nothing was copied")]
    BadCardRecord(PathBuf, String),
    #[error("{0:?} is not in the Card's Managed Folder; nothing was removed")]
    NotInManagedFolder(String),
    #[error("the Import file cannot be read: {0}; nothing was imported")]
    BadImport(String),
    #[error("no Backup folder is set; choose one first")]
    NoBackupFolder,
    #[error("no Backup could be written to {}: {}", .0.display(), .1)]
    BackupNotWritten(PathBuf, std::io::Error),
    #[error("the Backup folder {} could not be read: {}", .0.display(), .1)]
    BackupFolderUnreadable(PathBuf, std::io::Error),
    #[error("{} is not a Sample Library Backup, or is damaged ({}); nothing was restored", .0.display(), .1)]
    BadBackup(PathBuf, String),
    #[error("the Backup folder {} is inside the Library Root, where nothing may be written; choose another", .0.display())]
    BackupFolderInLibrary(PathBuf),
    #[error("the Backup folder {} is on the M8 Card; choose another", .0.display())]
    BackupFolderOnCard(PathBuf),
    #[error("{} was made by a newer version of Sample Library; nothing was restored", .0.display())]
    NewerBackup(PathBuf),
    #[error("the current choices could not be backed up first, so nothing was restored: {0}")]
    RestoreNotBackedUp(Box<Error>),
}

/// Bytes as megabytes with one decimal, for messages.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    pub library_root: Option<PathBuf>,
    /// Loudness of Sample previews, from 0.0 (silent) to 1.0 (full).
    pub preview_volume: f64,
    /// The most bytes of recently played audio kept in the local cache.
    pub audio_cache_limit: u64,
    /// Folders the user marked as Packs, relative to the Library Root,
    /// `/`-separated, in order.
    pub pack_folders: Vec<String>,
    /// Folder names skipped inside Packs, in the user's order. An entry ending
    /// in `*` matches any folder name starting with it; matching ignores case.
    pub skip_list: Vec<String>,
    /// The user's M8 Card, once chosen; see [`Core::card`] for where it is now.
    pub card: Option<CardChoice>,
    /// Where Backups are written, created when first needed. `None` if the PC
    /// has no Documents folder for the default and the user has chosen none.
    pub backup_folder: Option<PathBuf>,
    /// The Sample list's column widths in pixels, by column; a column left at
    /// its default has none. They suit this PC's screen, so Backups leave them out.
    pub column_widths: BTreeMap<String, u32>,
}

/// One Sample as listed in the Library view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SampleRow {
    /// The Sample's identity, stable across Rescans: its Pack-group plus its
    /// relative path inside the Pack, `/`-separated. Commands address a Sample by it.
    pub id: String,
    /// The name the app shows: the file name without extension, plus the BPM
    /// only its folder says while the Sample is a LOOP and not a note of a
    /// Multisample.
    pub name: String,
    /// Library-relative path of the Sample's chosen Version, `/`-separated.
    pub path: String,
    /// Name of the Pack the Sample belongs to (without any format suffix).
    pub pack: String,
    /// How many Versions the Sample has; more than one earns a badge.
    pub version_count: usize,
}

/// The facts about one Sample shown in the detail panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleDetail {
    /// The Sample's identity, as in [`SampleRow::id`].
    pub id: String,
    /// As in [`SampleRow::name`].
    pub name: String,
    /// Name of the Pack the Sample belongs to.
    pub pack: String,
    /// Library-relative path of the chosen Version, `/`-separated. The facts
    /// below are about this file.
    pub path: String,
    /// The file's full path on the PC.
    pub original_path: PathBuf,
    /// File size in bytes.
    pub file_size: u64,
    /// What the WAV header says, or `None` if the header can't be read.
    pub audio: Option<AudioFacts>,
    /// Every Version of the Sample, best first.
    pub versions: Vec<VersionDetail>,
    /// The Sample's Sound Type: the user's override if set, else the inferred one.
    pub sound_type: SoundType,
    /// The Sound Type the Auto Tagger inferred.
    pub inferred_sound_type: SoundType,
    /// The user's choice of Sound Type, which wins over the inferred one.
    pub sound_type_override: Option<SoundType>,
    /// Every Tag on the Sample: Auto Tags first, then User Tags, each by name.
    pub tags: Vec<Tag>,
}

/// One Version of a Sample, as shown in the Version picker.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VersionDetail {
    /// Path relative to the Library Root, `/`-separated.
    pub path: String,
    /// Folder name of the Pack holding this file (with any format suffix).
    pub pack: String,
    pub file_size: u64,
    pub audio: Option<AudioFacts>,
    /// Whether this is the Sample's chosen Version.
    pub chosen: bool,
}

/// Facts read from a WAV header.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioFacts {
    pub channels: u16,
    pub bits_per_sample: u16,
    pub sample_rate: u32,
    /// Length in sample frames (one frame holds a sample for every channel).
    pub frames: u64,
    pub length_seconds: f64,
}

/// A Sample's waveform, drawn in the detail panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waveform {
    /// One peak per equal stretch of the audio, in order: [`WAVEFORM_POINTS`]
    /// of them, or one per frame for shorter Samples. Empty if the WAV can't be
    /// read.
    pub peaks: Vec<Peak>,
}

/// The lowest and highest sample, over every channel, in one stretch of a
/// Sample's audio, from -1.0 to 1.0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

/// How many peaks a waveform has (unless the Sample has fewer frames).
pub const WAVEFORM_POINTS: usize = 512;

/// A group of Samples that are the same sound recorded at successive pitches,
/// found in one folder by their shared base name and note-name suffixes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Multisample {
    /// The Multisample's identity: its notes' folder plus its name, `/`-separated.
    pub id: String,
    /// The notes' shared base name, e.g. "DeepPlanet_SH5".
    pub name: String,
    /// Name of the Pack its notes belong to.
    pub pack: String,
    /// Its notes, lowest pitch first.
    pub notes: Vec<MultisampleNote>,
}

/// One note of a Multisample: an ordinary Sample, addressed by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MultisampleNote {
    /// The note's Sample identity, as in [`SampleRow::id`].
    pub sample_id: String,
    /// The note name as written in the file name, e.g. "F#6" or "C-2".
    pub note: String,
    /// Semitones above C-2; orders the notes.
    pub pitch: i32,
}

/// What the Library view asks for: one page of the Samples that match every
/// given filter. Empty filters match everything. A Multisample is one row,
/// listed when any of its notes matches; see [`LibraryRow::multisample`]. So
/// is a Series; see [`LibraryRow::series`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LibraryQuery {
    /// Words that must each appear in the Sample's name or path (any case).
    pub search: String,
    /// Tag names the Sample must all have (Auto or User).
    pub tags: Vec<String>,
    /// Only Samples of this Pack.
    pub pack: Option<String>,
    /// Only Samples of the Pack-group at this path (see [`PackGroup::path`]).
    pub pack_group: Option<String>,
    /// Only Samples of this Sound Type.
    pub sound_type: Option<SoundType>,
    /// Only Samples in this Crate (the Crate view).
    pub crate_id: Option<i64>,
    /// The order of the rows; `None` is folder order.
    pub sort: Option<LibrarySort>,
    /// How many matching rows to skip, in list order.
    pub offset: usize,
    /// The most rows to return.
    pub limit: usize,
}

/// Rows that tie are in folder order in both directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct LibrarySort {
    pub column: SortColumn,
    pub descending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortColumn {
    Name,
    Pack,
    Size,
}

/// Rows of the Library view picked together: a Selection.
///
/// It *reaches* every note of a Multisample's row that matches the query: those
/// are Unchecked, tagged and given a Sound Type. Checking it or adding it to a
/// Crate *takes* a joined Multisample whole, as its stand-in note
/// ([`LibraryRow::stand_in`]), whichever of its notes match or are named. Of
/// any other it takes only the Cs from C1 to C5 among them, or without any the
/// one nearest C3; in a Crate view all of them. A Series' row reaches and takes
/// every hit that matches the query. A Sample named in `samples` is
/// always both reached and taken.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RowSelection {
    /// What the list showed when the rows were picked; offset and limit are ignored.
    pub query: LibraryQuery,
    /// Ranges of the query's rows by index in list order, end excluded.
    pub rows: Vec<std::ops::Range<usize>>,
    /// Single Samples by identity, such as notes or hits under an
    /// expanded row.
    pub samples: Vec<String>,
}

/// What the Sound Type picker shows for a Selection: the Samples a choice there
/// would change (see [`Core::set_sound_type`]) and what they have in common.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SoundTypeSummary {
    pub samples: usize,
    /// The Sound Type they all have now; `None` if they differ.
    pub sound_type: Option<SoundType>,
    /// The Sound Type inferred for all of them; `None` if it differs.
    pub inferred_sound_type: Option<SoundType>,
    /// No override on any of them.
    pub is_auto: bool,
    /// Whether a choice can change a shown name: one of them has a BPM only in
    /// its folder, which is shown while it is a LOOP.
    pub may_rename: bool,
}

/// One page of the Library query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryPage {
    pub rows: Vec<LibraryRow>,
    /// How many rows match the query, over every page: a Multisample or
    /// Series counts once.
    pub total: usize,
}

/// One row of the Library view: a Sample with its Sound Type and Tags, or a
/// collapsed Multisample or Series.
///
/// A Multisample's row stands for its matching note nearest C3 (the lower one
/// on a tie): every Sample field below (id, path, Pack, Sound Type, Tags) is
/// that note's, so selecting the row auditions it, and `multisample` says which
/// Multisample it is and how many of its notes match. A Series' row stands in
/// the same way for its matching hit with the lowest number, and has `series`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryRow {
    /// The Sample's identity, as in [`SampleRow::id`].
    pub id: String,
    /// As in [`SampleRow::name`].
    pub name: String,
    /// Library-relative path of the Sample's chosen Version, `/`-separated.
    pub path: String,
    /// Name of the Pack the Sample belongs to (without any format suffix).
    pub pack: String,
    /// How many Versions the Sample has.
    pub version_count: usize,
    /// The user's choice of Sound Type if they made one, else the inferred one.
    pub sound_type: SoundType,
    /// Every Tag on the Sample: Auto Tags first, then User Tags, each by name.
    pub tags: Vec<Tag>,
    /// Bytes of the Sample's chosen Version; for a collapsed Multisample or
    /// Series, the total of its matching notes' or hits'.
    pub size: u64,
    /// The note name, e.g. "F#6", if the Sample is a note of a Multisample.
    pub note: Option<String>,
    /// The Sample that is checked and put in Crates in this one's place, if it
    /// is a note of a joined Multisample: the note nearest C3.
    pub stand_in: Option<String>,
    /// Set when the row is a collapsed Multisample.
    pub multisample: Option<MultisampleSummary>,
    /// Set when the row is a collapsed Series.
    pub series: Option<SeriesSummary>,
}

/// The Multisample a collapsed Library row stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MultisampleSummary {
    /// As in [`Multisample::id`].
    pub id: String,
    pub name: String,
    /// How many of its notes match the query.
    pub note_count: usize,
    /// The notes its row takes when Checked (see [`RowSelection`]), by Sample
    /// identity.
    pub taken: Vec<String>,
}

/// The Series a collapsed Library row stands for: Samples in one folder whose
/// names are the same apart from a number at the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeriesSummary {
    /// Its hits' folder, `/`, and what their names share, then `*`.
    pub id: String,
    pub name: String,
    /// How many of its hits match the query.
    pub hit_count: usize,
    /// Those hits by Sample identity, lowest number first: its row takes all
    /// of them when Checked.
    pub taken: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub name: String,
    pub source: TagSource,
}

/// Who applied a Tag: the app (an Auto Tag, regenerated on every Rescan) or
/// the user or an Import file (a User Tag, which nothing automatic changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TagSource {
    Auto,
    User,
}

/// A Pack-group as a card of the Pack view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackGroup {
    /// Library-relative path, which tells it from others of the same name.
    pub path: String,
    pub name: String,
    /// The folder holding it, given only when another Pack-group has the same
    /// name (any case); empty for the Library Root.
    pub shared_name_folder: Option<String>,
    pub sample_count: usize,
    /// How many rows its Samples take in the Library list, where a Multisample
    /// or Series is one row.
    pub row_count: usize,
    pub checked_count: usize,
    /// Whether every Sample that Checking the whole Pack-group takes is checked.
    pub fully_checked: bool,
    /// How many sounds of each Sound Type it has, most first. A Multisample
    /// counts once, so its many notes don't drown out the rest.
    pub sound_types: Vec<(SoundType, usize)>,
}

/// The choices offered by the Library view's filters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryFilters {
    /// Every Tag name on some Sample, alphabetically.
    pub tags: Vec<String>,
    /// Every Pack with Samples, alphabetically.
    pub packs: Vec<String>,
    /// Every Sound Type some Sample has, in the fixed list's order.
    pub sound_types: Vec<SoundType>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanSummary {
    pub samples_found: usize,
    /// How many WAV headers the Rescan read from disk. Files unchanged since
    /// the last Rescan (same size and modification time) are not read again.
    pub headers_read: usize,
}

/// How far a Rescan has got, reported as it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum ScanProgress {
    /// Walking the Library Root.
    Finding {
        folders_searched: usize,
        wavs_found: usize,
    },
    /// Reading the headers needed to rank Versions.
    Reading {
        headers_read: usize,
        headers_to_read: usize,
    },
    /// Writing the results to the Catalog.
    Saving { samples_found: usize },
}

/// A Rescan's slow part, taken out of the core so that it can run without
/// holding it: start with [`Core::start_rescan`], [`RescanJob::run`] it, then
/// hand the result to [`Core::finish_rescan`].
pub struct RescanJob {
    root: PathBuf,
    pack_folders: Vec<String>,
    skip_list: Vec<String>,
    known_headers: std::collections::HashMap<String, scanner::KnownHeader>,
}

/// What a [`RescanJob`] found, ready to be saved by [`Core::finish_rescan`].
pub struct FinishedScan {
    root: PathBuf,
    scan: scanner::Scan,
}

impl RescanJob {
    /// Walk the Library Root, reporting progress. Reads only; touches no Catalog.
    pub fn run(self, mut progress: impl FnMut(ScanProgress)) -> Result<FinishedScan> {
        let options = scanner::ScanOptions {
            pack_folders: &self.pack_folders,
            skip_list: &self.skip_list,
            known_headers: &self.known_headers,
        };
        let scan = scanner::scan(&self.root, &options, &mut progress)?;
        progress(ScanProgress::Saving {
            samples_found: scan.samples.len(),
        });
        Ok(FinishedScan {
            root: self.root,
            scan,
        })
    }
}

/// The core command interface.
pub struct Core {
    catalog: Catalog,
    preview: PreviewCache,
    drives: Box<dyn Drives>,
    default_backup_folder: Option<PathBuf>,
}

impl Core {
    /// Open the core, keeping the Catalog and the preview caches in `data_dir`
    /// (created if missing), and looking for the Card among the PC's drives.
    pub fn open(data_dir: &Path) -> Result<Self> {
        Self::open_with_drives(data_dir, Box::new(SystemDrives))
    }

    /// [`Core::open`], looking for the Card among `drives` instead.
    pub fn open_with_drives(data_dir: &Path, drives: Box<dyn Drives>) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        Ok(Core {
            catalog: Catalog::open(&data_dir.join("catalog.sqlite"))?,
            preview: PreviewCache::open(&data_dir.join("preview-cache"))?,
            drives,
            default_backup_folder: None,
        })
    }

    /// Keep Backups in a folder of the user's Documents folder until they
    /// choose another. Without this no Backup is written until they do.
    pub fn with_documents(mut self, documents: &Path) -> Self {
        self.default_backup_folder = Some(documents.join("Sample Library Backups"));
        self
    }

    pub fn get_settings(&self) -> Result<Settings> {
        Ok(Settings {
            library_root: self.catalog.library_root()?,
            preview_volume: self.catalog.preview_volume()?,
            audio_cache_limit: self.catalog.audio_cache_limit()?,
            pack_folders: self.catalog.pack_folders()?,
            skip_list: self.catalog.skip_list()?,
            card: self.catalog.card_choice()?,
            backup_folder: self.backup_folder()?,
            column_widths: self.catalog.column_widths()?,
        })
    }

    /// Replace the skip list; it applies from the next Rescan. Entries are
    /// trimmed, and blank or repeated ones dropped. An empty list skips nothing.
    pub fn set_skip_list(&self, entries: &[String]) -> Result<()> {
        let mut list: Vec<String> = Vec::new();
        for entry in entries.iter().map(|e| e.trim()) {
            if !entry.is_empty() && !list.iter().any(|e| e.eq_ignore_ascii_case(entry)) {
                list.push(entry.to_string());
            }
        }
        self.catalog.set_skip_list(&list)
    }

    /// Mark a folder as a Pack: on the next Rescan every Sample beneath it
    /// belongs to it, unless a deeper marked folder claims it. `folder` is a
    /// full path inside the Library Root or a path relative to it.
    pub fn mark_pack(&self, folder: &Path) -> Result<()> {
        let folder = self.library_folder(folder)?;
        self.catalog.mark_pack(&folder)
    }

    /// Undo [`Core::mark_pack`]; takes effect on the next Rescan.
    pub fn unmark_pack(&self, folder: &Path) -> Result<()> {
        let folder = self.library_folder(folder)?;
        self.catalog.unmark_pack(&folder)
    }

    /// A folder strictly inside the Library Root, as a `/`-separated relative path.
    pub(crate) fn library_folder(&self, folder: &Path) -> Result<String> {
        let root = self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?;
        let outside = || Error::OutsideLibraryRoot(folder.to_path_buf());
        let rel = if folder.is_absolute() {
            folder.strip_prefix(&root).map_err(|_| outside())?
        } else {
            folder
        };
        let parts = rel
            .components()
            .map(|c| match c {
                std::path::Component::Normal(part) => Ok(part.to_string_lossy()),
                _ => Err(outside()),
            })
            .collect::<Result<Vec<_>>>()?;
        if parts.is_empty() {
            return Err(outside());
        }
        Ok(parts.join("/"))
    }

    /// Set the preview loudness; values outside 0.0–1.0 are clamped to it.
    pub fn set_preview_volume(&self, volume: f64) -> Result<()> {
        let volume = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        self.catalog.set_preview_volume(volume)
    }

    /// Set the most bytes of recently played audio to keep locally, evicting the
    /// least recently played copies at once if the cache is now over it.
    pub fn set_audio_cache_limit(&self, bytes: u64) -> Result<()> {
        self.catalog.set_audio_cache_limit(bytes)?;
        self.preview.evict_audio(bytes)
    }

    pub fn set_column_widths(&self, widths: &BTreeMap<String, u32>) -> Result<()> {
        self.catalog.set_column_widths(widths)
    }

    pub fn set_library_root(&self, root: &Path) -> Result<()> {
        self.catalog.set_library_root(root)
    }

    /// Walk the Library Root and replace the Catalog's Samples with what is
    /// found. Samples whose files are gone drop out; what the user chose for a
    /// Sample is kept by its identity, so it comes back with the Sample.
    pub fn rescan(&self) -> Result<ScanSummary> {
        self.rescan_with_progress(|_| {})
    }

    /// [`Core::rescan`], reporting progress as it goes.
    pub fn rescan_with_progress(&self, progress: impl FnMut(ScanProgress)) -> Result<ScanSummary> {
        let scan = self.start_rescan()?.run(progress)?;
        self.finish_rescan(scan)
    }

    /// Everything a Rescan needs from the Catalog, so that the walk itself can
    /// run while other commands use the core.
    pub fn start_rescan(&self) -> Result<RescanJob> {
        Ok(RescanJob {
            root: self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?,
            pack_folders: self.catalog.pack_folders()?,
            skip_list: self.catalog.skip_list()?,
            known_headers: self.catalog.known_headers()?,
        })
    }

    /// Save what a [`RescanJob`] found. Refused if the Library Root changed
    /// meanwhile, since the paths found belong to the old one.
    pub fn finish_rescan(&self, finished: FinishedScan) -> Result<ScanSummary> {
        if self.catalog.library_root()?.as_deref() != Some(finished.root.as_path()) {
            return Err(Error::LibraryRootChanged);
        }
        let samples = &finished.scan.samples;
        self.catalog.replace_samples(samples)?;
        self.catalog.regroup_samples()?;
        self.catalog.replace_auto_tags(samples)?;
        catalog::settle_joined(&self.catalog.conn)?;
        Ok(ScanSummary {
            samples_found: samples.len(),
            headers_read: finished.scan.headers_read,
        })
    }

    /// Every Sample in the Library, ordered by id.
    pub fn list_samples(&self) -> Result<Vec<SampleRow>> {
        self.catalog.samples()
    }

    /// One page of the Library view's rows matching its search and filters,
    /// in the query's order (by default by id, a Multisample by its own), with
    /// their Sound Types and Tags. Each Multisample or Series is one row, listed
    /// if any of its notes or hits matches.
    pub fn query_library(&self, query: &LibraryQuery) -> Result<LibraryPage> {
        self.catalog.query_library(query)
    }

    /// The index in `query`'s rows of the one showing a Sample, itself or as a
    /// note of a Multisample or hit of a Series; `None` if it does not match.
    pub fn library_position(&self, query: &LibraryQuery, id: &str) -> Result<Option<usize>> {
        self.catalog.library_position(query, id)
    }

    /// The notes of a Multisample that match `query`, lowest pitch first, as
    /// ordinary Sample rows: what its row expands to. `offset` and `limit` are
    /// ignored.
    pub fn multisample_notes(
        &self,
        multisample_id: &str,
        query: &LibraryQuery,
    ) -> Result<Vec<LibraryRow>> {
        self.catalog.multisample_notes(multisample_id, query)
    }

    /// The hits of a Series that match `query`, lowest number first, as
    /// [`Core::multisample_notes`] gives a Multisample's notes.
    pub fn series_hits(&self, series_id: &str, query: &LibraryQuery) -> Result<Vec<LibraryRow>> {
        self.catalog.series_hits(series_id, query)
    }

    /// The Samples a Selection reaches, by identity, each once, ordered by id.
    /// Fails if a named Sample is not in the Catalog.
    pub fn selected_samples(&self, selection: &RowSelection) -> Result<Vec<String>> {
        self.known_samples(&selection.samples)?;
        self.catalog.selected_samples(selection)
    }

    /// How many Samples a Selection reaches. Fails if a named Sample is not in
    /// the Catalog.
    pub fn count_selected(&self, selection: &RowSelection) -> Result<usize> {
        self.known_samples(&selection.samples)?;
        self.catalog.count_selected(selection)
    }

    /// How many Samples Checking a Selection or adding it to a Crate takes.
    /// Fails if a named Sample is not in the Catalog.
    pub fn count_taken(&self, selection: &RowSelection) -> Result<usize> {
        self.known_samples(&selection.samples)?;
        self.catalog.count_taken(selection)
    }

    /// Every Pack-group with Samples, alphabetically by name. Samples loose in
    /// the Library Root belong to none.
    pub fn pack_groups(&self) -> Result<Vec<PackGroup>> {
        self.catalog.pack_groups()
    }

    /// The Tags, Packs and Sound Types to offer in the Library view's filters.
    pub fn library_filters(&self) -> Result<LibraryFilters> {
        self.catalog.library_filters()
    }

    /// The facts about one Sample and its Versions, read from their files. `id`
    /// is the Sample's identity as listed by [`Core::list_samples`].
    pub fn get_sample_detail(&self, id: &str) -> Result<SampleDetail> {
        let row = self.known_sample(id)?;
        let original_path = self.original_path(&row.path)?;
        let file_size = std::fs::metadata(&original_path)?.len();
        let versions = self
            .catalog
            .versions(&row.id)?
            .into_iter()
            .map(|v| {
                let file = self.original_path(&v.path)?;
                Ok(VersionDetail {
                    file_size: std::fs::metadata(&file)?.len(),
                    audio: wav::read_facts(&file)?,
                    chosen: v.path == row.path,
                    path: v.path,
                    pack: v.pack,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let (inferred_sound_type, sound_type_override) = self.catalog.sound_type_choice(&row.id)?;
        Ok(SampleDetail {
            sound_type: sound_type_override.unwrap_or(inferred_sound_type),
            inferred_sound_type,
            sound_type_override,
            tags: self.catalog.tags(&row.id)?,
            id: row.id,
            name: row.name,
            pack: row.pack,
            path: row.path,
            audio: wav::read_facts(&original_path)?,
            original_path,
            file_size,
            versions,
        })
    }

    /// The waveform of a Sample's chosen Version. It is cached locally, so
    /// asking again does not re-read the WAV unless the file has changed.
    pub fn get_waveform(&self, id: &str) -> Result<Waveform> {
        let row = self.known_sample(id)?;
        let original_path = self.original_path(&row.path)?;
        self.preview.waveform(&row.path, &original_path)
    }

    /// The file the UI should play to preview a Sample's chosen Version: a copy
    /// in the local audio cache, so replaying it never waits on the network, or
    /// the WAV itself if it is larger than the whole cache. Only Samples in the
    /// Catalog are handed out, so the player can never be pointed elsewhere.
    pub fn preview_file(&self, id: &str) -> Result<PathBuf> {
        let row = self.known_sample(id)?;
        let original_path = self.original_path(&row.path)?;
        let limit = self.catalog.audio_cache_limit()?;
        self.preview.audio_file(&row.path, &original_path, limit)
    }

    /// Choose which Version of a Sample is previewed and Uploaded. `path` is the
    /// Library-relative path of one of its Versions. The choice survives Rescans;
    /// if that file later disappears, the default Version is used again.
    pub fn choose_version(&self, id: &str, path: &str) -> Result<()> {
        let row = self.known_sample(id)?;
        if !self
            .catalog
            .versions(&row.id)?
            .iter()
            .any(|v| v.path == path)
        {
            return Err(Error::UnknownVersion {
                sample: row.id,
                path: path.to_string(),
            });
        }
        self.catalog.choose_version(&row.id, path)
    }

    /// Override the Sound Type of every Sample a Selection reaches, or with
    /// `None` go back to each one's inferred type; returns how many Samples that
    /// covers. A Multisample's notes share one choice, so any note brings in
    /// all of them, even those the Selection's query leaves out. Overrides are
    /// kept by Sample identity, so they survive Rescans. Fails, changing none,
    /// if a named Sample is not in the Catalog.
    pub fn set_sound_type(
        &self,
        selection: &RowSelection,
        sound_type: Option<SoundType>,
    ) -> Result<usize> {
        self.known_samples(&selection.samples)?;
        self.catalog.set_sound_type_override(selection, sound_type)
    }

    /// What the Samples that [`Core::set_sound_type`] would change have in
    /// common. Fails if a named Sample is not in the Catalog.
    pub fn sound_type_summary(&self, selection: &RowSelection) -> Result<SoundTypeSummary> {
        self.known_samples(&selection.samples)?;
        self.catalog.sound_type_summary(selection)
    }

    /// Every Multisample in the Library, ordered by id, each with its notes in
    /// pitch order. Each note is also an ordinary Sample in
    /// [`Core::list_samples`]; the Library view shows a Multisample as one row
    /// in place of its notes.
    pub fn list_multisamples(&self) -> Result<Vec<Multisample>> {
        self.catalog.multisamples()
    }

    fn known_sample(&self, id: &str) -> Result<SampleRow> {
        self.catalog
            .sample(id)?
            .ok_or_else(|| Error::UnknownSample(id.to_string()))
    }

    pub(crate) fn known_samples(&self, ids: &[String]) -> Result<()> {
        for id in ids {
            self.known_sample(id)?;
        }
        Ok(())
    }

    /// The full path on the PC of a Library-relative path.
    fn original_path(&self, path: &str) -> Result<PathBuf> {
        let root = self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?;
        Ok(path.split('/').fold(root, |p, part| p.join(part)))
    }
}
