//! The Record file: a JSON file inside the Managed Folder listing every file
//! an Upload put there, with the Sample it holds. It, not the Catalog, is the
//! source of truth for what is on the Card and where (ADR 0001).
//!
//! ```json
//! { "files": [ { "card_path": "/LIB/Techno Kit/KICK/808 Kick 01.wav",
//!                "sample_id": "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
//!                "version_path": "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
//!                "size": 92, "uploaded_at": 1797724800 } ] }
//! ```
//!
//! `card_path` is from the Card root, starting with the folder of the Crate it
//! was Uploaded in; a Sample has one entry for each Crate folder that holds it;
//! `version_path` is the Library-relative path of the Version copied;
//! `uploaded_at` is in seconds since 1970 (UTC).
//!
//! Writing the whole list after each file would make a big Upload slower and
//! slower, so a running Upload ([`RecordWriter`]) appends one line per file to
//! the *additions* beside it, and [`CardRecord::settle`] moves them into the
//! Record file when it ends. An interrupted Upload leaves its additions behind;
//! every reader counts them, and the next change to the Card settles them first.
//!
//! Each file is copied to [`COPYING_FILE`], recorded, and only then renamed
//! into place, so a file in a Crate's folder is always whole and recorded.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The Managed Folder, at the Card root.
pub(crate) const MANAGED_FOLDER: &str = "LIB";

/// The Record file's name inside the Managed Folder.
const RECORD_FILE: &str = "sample-library.json";
/// A Record file being written, renamed to [`RECORD_FILE`] once complete.
const PARTIAL_FILE: &str = "sample-library.json.partial";
/// Files Uploaded since the Record file was last written: a JSON
/// [`RecordedFile`] on each line.
const ADDITIONS_FILE: &str = "sample-library.additions";
/// The file an Upload is copying now.
const COPYING_FILE: &str = "sample-library.copying";

/// Card space to allow for each file's entry in the Record file, and again for
/// its line in the additions.
const ENTRY_BYTES: u64 = 512;

/// The Record file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct CardRecord {
    /// Every file an Upload put on the Card, oldest first.
    pub files: Vec<RecordedFile>,
}

/// One file an Upload put on the Card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RecordedFile {
    /// Where it is, from the Card root, e.g. `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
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
    /// What is recorded on the Card at `card_root`, additions included; empty
    /// if nothing is yet. A Record file that cannot be read is an error, never
    /// treated as empty, so that writing it back cannot lose what it held.
    ///
    /// To compare with the files on the Card while an Upload may be running,
    /// list those first: a file is recorded before it is put in place.
    pub fn read(card_root: &Path) -> Result<Self> {
        // The additions first: settling drops them only once the Record file has them.
        let additions = read_additions(card_root)?;
        let path = in_managed_folder(card_root, RECORD_FILE);
        let mut record = match read_if_there(&path)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| Error::BadCardRecord(path, e.to_string()))?,
            None => Self::default(),
        };
        record.add(additions);
        Ok(record)
    }

    /// Record files, replacing any earlier record at the same Card paths.
    fn add(&mut self, additions: Vec<RecordedFile>) {
        let again: HashSet<String> = additions.iter().map(|f| card_key(&f.card_path)).collect();
        self.files
            .retain(|f| !again.contains(&card_key(&f.card_path)));
        self.files.extend(additions);
    }

    /// [`CardRecord::read`], tidying up after an Upload, finished or
    /// interrupted: its additions go into the Record file. Needed before
    /// changing the record. Stopped at any point, it can simply run again.
    pub fn settle(card_root: &Path) -> Result<Self> {
        let record = Self::read(card_root)?;
        let additions = in_managed_folder(card_root, ADDITIONS_FILE);
        if additions.exists() {
            record.write(card_root)?;
            std::fs::remove_file(additions)?;
        }
        // Last, as it says whether the last addition was put in place.
        match std::fs::remove_file(in_managed_folder(card_root, COPYING_FILE)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(record),
        }
    }

    /// Card space, in whole clusters, to allow for recording `added` more files.
    pub fn space_to_add(card_root: &Path, added: usize, cluster: u64) -> u64 {
        let size =
            |name| std::fs::metadata(in_managed_folder(card_root, name)).map_or(0, |m| m.len());
        let entries = ENTRY_BYTES * added as u64;
        let record = size(RECORD_FILE) + size(ADDITIONS_FILE) + entries;
        (record.div_ceil(cluster) + entries.div_ceil(cluster)) * cluster
    }

    /// Write the Record file, replacing the old one only once the new one is
    /// complete, so an interrupted write leaves the old one intact.
    fn write(&self, card_root: &Path) -> Result<()> {
        let partial = in_managed_folder(card_root, PARTIAL_FILE);
        let text = serde_json::to_string_pretty(self).expect("a record serialises");
        {
            let mut file = File::create(&partial)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&partial, in_managed_folder(card_root, RECORD_FILE))?;
        Ok(())
    }

    /// Forget the files at these Card paths (any case, as the Card's file
    /// system ignores it) and write the Record file. The record must be
    /// [settled](CardRecord::settle), or its additions would come back.
    pub fn forget(mut self, card_paths: &[String], card_root: &Path) -> Result<()> {
        let forgotten: HashSet<String> = card_paths.iter().map(|p| card_key(p)).collect();
        let before = self.files.len();
        self.files
            .retain(|f| !forgotten.contains(&card_key(&f.card_path)));
        if self.files.len() == before {
            return Ok(());
        }
        self.write(card_root)
    }

    /// Each file recorded in a Crate's folder, by the identity of the Sample it holds.
    pub fn in_crate_folder(&self, folder: &str) -> HashMap<&str, &RecordedFile> {
        let inside = card_key(&format!("/{MANAGED_FOLDER}/{folder}/"));
        self.files
            .iter()
            .filter(|f| card_key(&f.card_path).starts_with(&inside))
            .map(|f| (f.sample_id.as_str(), f))
            .collect()
    }
}

/// Puts an Upload's files on the Card, each recorded before it appears in its
/// Crate's folder.
pub(crate) struct RecordWriter {
    card_root: PathBuf,
    additions: File,
    /// Bytes of the additions that stand; anything after them is what a failed
    /// [`RecordWriter::add`] left.
    recorded: u64,
}

impl RecordWriter {
    pub fn start(card_root: &Path) -> Result<Self> {
        CardRecord::settle(card_root)?;
        std::fs::create_dir_all(card_root.join(MANAGED_FOLDER))?;
        Ok(RecordWriter {
            card_root: card_root.to_path_buf(),
            additions: File::create(in_managed_folder(card_root, ADDITIONS_FILE))?,
            recorded: 0,
        })
    }

    /// Copy `source` byte-for-byte to the new file `file.card_path` and record
    /// it. If this fails, or is cut short, neither the file nor its record is there.
    pub fn add(&mut self, source: &Path, mut file: RecordedFile) -> Result<()> {
        self.drop_failed()?;
        let copying = in_managed_folder(&self.card_root, COPYING_FILE);
        {
            let mut from = File::open(source)?;
            let mut to = File::create(&copying)?;
            file.size = std::io::copy(&mut from, &mut to)?;
            to.sync_all()?;
        }
        let target = on_card(&self.card_root, &file.card_path);
        std::fs::create_dir_all(target.parent().expect("a Card path has a folder"))?;
        if target.exists() {
            return Err(std::io::Error::from(ErrorKind::AlreadyExists).into());
        }
        let mut line = serde_json::to_vec(&file).expect("a record serialises");
        line.push(b'\n');
        self.additions.write_all(&line)?;
        self.additions.sync_all()?;
        std::fs::rename(&copying, &target)?;
        self.recorded += line.len() as u64;
        Ok(())
    }

    fn drop_failed(&mut self) -> Result<()> {
        if self.additions.stream_position()? != self.recorded {
            self.additions.set_len(self.recorded)?;
            self.additions.seek(SeekFrom::Start(self.recorded))?;
        }
        Ok(())
    }

    /// Move the additions into the Record file. If that fails, they stay
    /// beside it, where they count just the same.
    pub fn finish(mut self) {
        let _ = self.drop_failed();
        let card_root = self.card_root.clone();
        drop(self);
        let _ = CardRecord::settle(&card_root);
    }
}

/// The files recorded in the additions, oldest first.
fn read_additions(card_root: &Path) -> Result<Vec<RecordedFile>> {
    let path = in_managed_folder(card_root, ADDITIONS_FILE);
    let bytes = read_if_there(&path)?.unwrap_or_default();
    let mut files: Vec<RecordedFile> = Vec::new();
    let mut cut_short: Option<serde_json::Error> = None;
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        match (serde_json::from_slice(line), &cut_short) {
            (Ok(file), None) => files.push(file),
            // Only the last line can be cut short; this is some other damage.
            (Ok(_), Some(e)) => return Err(Error::BadCardRecord(path, e.to_string())),
            (Err(e), _) => cut_short = Some(e),
        }
    }
    if cut_short.is_none() && files.last().is_some_and(|f| !put_in_place(card_root, f)) {
        files.pop();
    }
    Ok(files)
}

/// Whether the last addition got as far as its Crate's folder (it may have
/// gone Missing since), rather than still being the file copied before that.
fn put_in_place(card_root: &Path, last: &RecordedFile) -> bool {
    on_card(card_root, &last.card_path).exists()
        || !std::fs::metadata(in_managed_folder(card_root, COPYING_FILE))
            .is_ok_and(|copying| copying.len() == last.size)
}

fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Whether a Card path is one of the app's own files: the Record file, or what
/// a running or interrupted Upload keeps beside it.
pub(crate) fn is_record_file(card_path: &str) -> bool {
    let path = card_key(card_path);
    [RECORD_FILE, PARTIAL_FILE, ADDITIONS_FILE, COPYING_FILE]
        .iter()
        .any(|name| path == card_key(&format!("/{MANAGED_FOLDER}/{name}")))
}

fn in_managed_folder(card_root: &Path, name: &str) -> PathBuf {
    card_root.join(MANAGED_FOLDER).join(name)
}

/// What two Card paths, or names in one, have in common when the Card's file
/// system, which ignores case, takes them for the same one. That compares one
/// character at a time, so `ß` is not `SS`.
pub(crate) fn card_key(path: &str) -> String {
    path.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// The full path on the PC of a Card path such as `/LIB/Techno Kit/KICK/808 Kick 01.wav`.
pub(crate) fn on_card(card_root: &Path, card_path: &str) -> PathBuf {
    card_path
        .split('/')
        .filter(|p| !p.is_empty())
        .fold(card_root.to_path_buf(), |p, part| p.join(part))
}
