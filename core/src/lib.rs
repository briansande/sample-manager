//! The Sample Library core: every piece of domain behaviour sits behind the
//! [`Core`] command interface, which the UI calls over IPC and tests call directly.

mod catalog;
mod scanner;

use catalog::Catalog;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Library Root is set")]
    NoLibraryRoot,
    #[error("catalog error: {0}")]
    Catalog(#[from] rusqlite::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub library_root: Option<PathBuf>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanSummary {
    pub samples_found: usize,
}

/// The core command interface.
pub struct Core {
    catalog: Catalog,
}

impl Core {
    /// Open the core, keeping the Catalog in `data_dir` (created if missing).
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        Ok(Core {
            catalog: Catalog::open(&data_dir.join("catalog.sqlite"))?,
        })
    }

    pub fn get_settings(&self) -> Result<Settings> {
        Ok(Settings {
            library_root: self.catalog.library_root()?,
        })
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
}
