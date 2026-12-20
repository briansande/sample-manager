//! The Sample Library core: every piece of domain behaviour sits behind the
//! [`Core`] command interface, which the UI calls over IPC and tests call directly.

mod auto_tagger;
mod catalog;
mod preview;
mod scanner;
mod wav;

pub use auto_tagger::SoundType;
use catalog::Catalog;
use preview::PreviewCache;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
}

/// One Sample as listed in the Library view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SampleRow {
    /// The Sample's identity, stable across Rescans: its Pack-group plus its
    /// relative path inside the Pack, `/`-separated. Commands address a Sample by it.
    pub id: String,
    /// File name without extension.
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
    /// File name without extension.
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

/// What the Library view asks for: one page of the Samples that match every
/// given filter. Empty filters match everything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LibraryQuery {
    /// Words that must each appear in the Sample's name or path (any case).
    pub search: String,
    /// Tag names the Sample must all have (Auto or User).
    pub tags: Vec<String>,
    /// Only Samples of this Pack.
    pub pack: Option<String>,
    /// Only Samples of this Sound Type.
    pub sound_type: Option<SoundType>,
    /// How many matching Samples to skip, in id order.
    pub offset: usize,
    /// The most rows to return.
    pub limit: usize,
}

/// One page of the Library query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryPage {
    pub rows: Vec<LibraryRow>,
    /// How many Samples match the query, over every page.
    pub total: usize,
}

/// One Sample as listed in the Library view, with its Sound Type and Tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryRow {
    /// The Sample's identity, as in [`SampleRow::id`].
    pub id: String,
    /// File name without extension.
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub name: String,
    pub source: TagSource,
}

/// Who applied a Tag: the app (an Auto Tag, regenerated on every Rescan) or
/// the user (a User Tag, which nothing automatic changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TagSource {
    Auto,
    User,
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
}

/// The core command interface.
pub struct Core {
    catalog: Catalog,
    preview: PreviewCache,
}

impl Core {
    /// Open the core, keeping the Catalog and the preview caches in `data_dir`
    /// (created if missing).
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        Ok(Core {
            catalog: Catalog::open(&data_dir.join("catalog.sqlite"))?,
            preview: PreviewCache::open(&data_dir.join("preview-cache"))?,
        })
    }

    pub fn get_settings(&self) -> Result<Settings> {
        Ok(Settings {
            library_root: self.catalog.library_root()?,
            preview_volume: self.catalog.preview_volume()?,
            audio_cache_limit: self.catalog.audio_cache_limit()?,
            pack_folders: self.catalog.pack_folders()?,
        })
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
    fn library_folder(&self, folder: &Path) -> Result<String> {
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

    pub fn set_library_root(&self, root: &Path) -> Result<()> {
        self.catalog.set_library_root(root)
    }

    /// Walk the Library Root and replace the Catalog's Samples with what is found.
    pub fn rescan(&self) -> Result<ScanSummary> {
        let root = self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?;
        let samples = scanner::scan(&root, &self.catalog.pack_folders()?)?;
        self.catalog.replace_samples(&samples)?;
        self.catalog.replace_auto_tags(&samples)?;
        Ok(ScanSummary {
            samples_found: samples.len(),
        })
    }

    /// Every Sample in the Library, ordered by id.
    pub fn list_samples(&self) -> Result<Vec<SampleRow>> {
        self.catalog.samples()
    }

    /// One page of the Samples matching the Library view's search and filters,
    /// ordered by id, with their Sound Types and Tags.
    pub fn query_library(&self, query: &LibraryQuery) -> Result<LibraryPage> {
        self.catalog.query_library(query)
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
        Ok(SampleDetail {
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

    fn known_sample(&self, id: &str) -> Result<SampleRow> {
        self.catalog
            .sample(id)?
            .ok_or_else(|| Error::UnknownSample(id.to_string()))
    }

    /// The full path on the PC of a Library-relative path.
    fn original_path(&self, path: &str) -> Result<PathBuf> {
        let root = self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?;
        Ok(path.split('/').fold(root, |p, part| p.join(part)))
    }
}
