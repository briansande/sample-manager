//! The record file: a JSON file inside the Managed Folder listing every file
//! an Upload put there, with the Sample it holds. It, not the Catalog, is the
//! source of truth for what is on the Card and where (ADR 0001).
//!
//! ```json
//! { "files": [ { "card_path": "/LIB/KICK/808 Kick 01.wav",
//!                "sample_id": "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
//!                "version_path": "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
//!                "size": 92, "uploaded_at": 1797724800 } ] }
//! ```
//!
//! `card_path` is from the Card root; `version_path` is the Library-relative
//! path of the Version copied; `uploaded_at` is in seconds since 1970 (UTC).

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The Managed Folder, at the Card root.
pub(crate) const MANAGED_FOLDER: &str = "LIB";

/// The record file's name inside the Managed Folder.
const RECORD_FILE: &str = "sample-library.json";

/// The record file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct CardRecord {
    /// Every file an Upload put on the Card, oldest first.
    pub files: Vec<RecordedFile>,
}

/// One file an Upload put on the Card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RecordedFile {
    /// Where it is, from the Card root, e.g. `/LIB/KICK/808 Kick 01.wav`.
    pub card_path: String,
    /// The identity of the Sample it holds.
    pub sample_id: String,
    /// Library-relative path of the Version that was copied.
    pub version_path: String,
    /// File size in bytes.
    pub size: u64,
    /// When it was Uploaded, in seconds since 1970 (UTC).
    pub uploaded_at: u64,
}

impl CardRecord {
    /// The record file on the Card at `card_root`; empty if there is none yet.
    /// A record file that cannot be read is an error, never treated as empty,
    /// so that writing it back cannot lose what it held.
    pub fn read(card_root: &Path) -> Result<Self> {
        let path = record_path(card_root);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        serde_json::from_str(&text).map_err(|e| Error::BadCardRecord(path, e.to_string()))
    }

    /// Bytes the record file takes on the Card now (0 if there is none).
    pub fn size_on_card(card_root: &Path) -> u64 {
        std::fs::metadata(record_path(card_root)).map_or(0, |m| m.len())
    }

    /// Write the record file, replacing the old one only once the new one is
    /// complete, so an interrupted write leaves the old one intact.
    fn write(&self, card_root: &Path) -> Result<()> {
        let path = record_path(card_root);
        let partial = path.with_extension("json.partial");
        let text = serde_json::to_string_pretty(self).expect("a record serialises");
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&partial)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&partial, &path)?;
        Ok(())
    }

    /// Record a file, replacing any earlier record of the same Sample, and
    /// write the record file. If it cannot be written, the record is left as
    /// it was.
    pub fn add(&mut self, file: RecordedFile, card_root: &Path) -> Result<()> {
        let previous = self.files.clone();
        self.files.retain(|f| f.sample_id != file.sample_id);
        self.files.push(file);
        let written = self.write(card_root);
        if written.is_err() {
            self.files = previous;
        }
        written
    }

    /// Forget the files at these Card paths (any case, as the Card's file
    /// system ignores it) and write the record file. If it cannot be written,
    /// the record is left as it was.
    pub fn forget(&mut self, card_paths: &[String], card_root: &Path) -> Result<()> {
        let forgotten: HashSet<String> = card_paths.iter().map(|p| p.to_lowercase()).collect();
        let previous = self.files.clone();
        self.files
            .retain(|f| !forgotten.contains(&f.card_path.to_lowercase()));
        if self.files.len() == previous.len() {
            return Ok(());
        }
        let written = self.write(card_root);
        if written.is_err() {
            self.files = previous;
        }
        written
    }

    /// The record of the file holding a Sample, if one was Uploaded.
    pub fn file_of(&self, sample_id: &str) -> Option<&RecordedFile> {
        self.files.iter().find(|f| f.sample_id == sample_id)
    }
}

/// Whether a Card path is the record file, or a partly written one left by an
/// interrupted write.
pub(crate) fn is_record_file(card_path: &str) -> bool {
    let record = format!("/{MANAGED_FOLDER}/{RECORD_FILE}").to_lowercase();
    let path = card_path.to_lowercase();
    path == record || path == format!("{record}.partial")
}

fn record_path(card_root: &Path) -> PathBuf {
    card_root.join(MANAGED_FOLDER).join(RECORD_FILE)
}

/// The full path on the PC of a Card path such as `/LIB/KICK/808 Kick 01.wav`.
pub(crate) fn on_card(card_root: &Path, card_path: &str) -> PathBuf {
    card_path
        .split('/')
        .filter(|p| !p.is_empty())
        .fold(card_root.to_path_buf(), |p, part| p.join(part))
}
