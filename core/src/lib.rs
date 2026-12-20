//! The Sample Library core: every piece of domain behaviour sits behind the
//! [`Core`] command interface, which the UI calls over IPC and tests call directly.

mod catalog;
mod preview;
mod scanner;
mod wav;

use catalog::Catalog;
use preview::PreviewCache;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Library Root is set")]
    NoLibraryRoot,
    #[error("catalog error: {0}")]
    Catalog(#[from] rusqlite::Error),
    #[error("no Sample at {0:?} in the Catalog")]
    UnknownSample(String),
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
}

/// One Sample as listed in the Library view. Until Versions are grouped, every
/// WAV found is its own Sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SampleRow {
    /// File name without extension.
    pub name: String,
    /// Path relative to the Library Root, `/`-separated.
    pub path: String,
}

/// The facts about one Sample shown in the detail panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleDetail {
    /// File name without extension.
    pub name: String,
    /// Path relative to the Library Root, `/`-separated.
    pub path: String,
    /// The file's full path on the PC.
    pub original_path: PathBuf,
    /// File size in bytes.
    pub file_size: u64,
    /// What the WAV header says, or `None` if the header can't be read.
    pub audio: Option<AudioFacts>,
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
        })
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
        let rows = scanner::scan(&root)?;
        self.catalog.replace_samples(&rows)?;
        Ok(ScanSummary {
            samples_found: rows.len(),
        })
    }

    /// Every Sample in the Library, ordered by path.
    pub fn list_samples(&self) -> Result<Vec<SampleRow>> {
        self.catalog.samples()
    }

    /// The facts about one Sample, read from its file. `path` is the Sample's
    /// Library-relative path as listed by [`Core::list_samples`].
    pub fn get_sample_detail(&self, path: &str) -> Result<SampleDetail> {
        let row = self.known_sample(path)?;
        let original_path = self.original_path(&row.path)?;
        let file_size = std::fs::metadata(&original_path)?.len();
        Ok(SampleDetail {
            name: row.name,
            path: row.path,
            audio: wav::read_facts(&original_path)?,
            original_path,
            file_size,
        })
    }

    /// The waveform of a Sample. It is cached locally, so asking again does not
    /// re-read the WAV unless the file has changed.
    pub fn get_waveform(&self, path: &str) -> Result<Waveform> {
        let row = self.known_sample(path)?;
        let original_path = self.original_path(&row.path)?;
        self.preview.waveform(&row.path, &original_path)
    }

    /// The file the UI should play to preview a Sample: a copy in the local
    /// audio cache, so replaying it never waits on the network, or the WAV
    /// itself if it is larger than the whole cache. Only Samples in the Catalog
    /// are handed out, so the player can never be pointed elsewhere.
    pub fn preview_file(&self, path: &str) -> Result<PathBuf> {
        let row = self.known_sample(path)?;
        let original_path = self.original_path(&row.path)?;
        let limit = self.catalog.audio_cache_limit()?;
        self.preview.audio_file(&row.path, &original_path, limit)
    }

    fn known_sample(&self, path: &str) -> Result<SampleRow> {
        self.catalog
            .sample(path)?
            .ok_or_else(|| Error::UnknownSample(path.to_string()))
    }

    /// The full path on the PC of a Library-relative path.
    fn original_path(&self, path: &str) -> Result<PathBuf> {
        let root = self.catalog.library_root()?.ok_or(Error::NoLibraryRoot)?;
        Ok(path.split('/').fold(root, |p, part| p.join(part)))
    }
}
