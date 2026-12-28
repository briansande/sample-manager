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
//! `uploaded_at` is in seconds since 1970 (UTC). The file of a joined
//! Multisample has `"joined": true` and names its stand-in note.
//!
//! Writing the whole list after each file would make a big Upload slower and
//! slower, so a running Upload ([`RecordWriter`]) appends one line per file to
//! the *additions* beside it, and [`CardRecord::settle`] moves them into the
//! Record file when it ends. An interrupted Upload leaves its additions behind;
//! every reader counts them, and the next change to the Card settles them first.
//!
//! Files are copied beside the Record file, recorded, and only then renamed into
//! place, so a file in a Crate's folder is always whole and recorded. This is
//! done a batch at a time, as waiting for a Card to save the additions can take
//! half a second. A file being copied is numbered as its line in the additions
//! will be, which tells a reader which of them never got into place.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Seek, SeekFrom, Write};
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
/// How the names of the files an Upload is copying now start; `-` and the
/// number of their line in the additions follow.
const COPYING_FILE: &str = "sample-library.copying";

/// How much of a file to copy at once: small writes are slow on a Card.
const COPY_BYTES: usize = 1 << 20;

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
    /// Whether it holds the whole Multisample `sample_id` is the stand-in note
    /// of, not that note alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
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
        // Last, as they say which additions were not put in place.
        for copying in copying_files(card_root)? {
            std::fs::remove_file(in_managed_folder(card_root, &copying))?;
        }
        Ok(record)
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

    /// Each file recorded in a Crate's folder, by the identity of the Sample it
    /// holds and whether it is a joined Multisample's.
    pub fn in_crate_folder(&self, folder: &str) -> HashMap<(&str, bool), &RecordedFile> {
        let inside = card_key(&format!("/{MANAGED_FOLDER}/{folder}/"));
        self.files
            .iter()
            .filter(|f| card_key(&f.card_path).starts_with(&inside))
            .map(|f| ((f.sample_id.as_str(), f.joined), f))
            .collect()
    }
}

/// Puts an Upload's files on the Card, each recorded before it appears in its
/// Crate's folder: [`RecordWriter::write`] some, then [`RecordWriter::put_in_place`].
pub(crate) struct RecordWriter {
    card_root: PathBuf,
    additions: File,
    /// Bytes and lines of the additions that stand; anything after them is what
    /// a failed [`RecordWriter::put_in_place`] left.
    recorded: u64,
    lines: usize,
    /// The files copied but not recorded yet.
    copied: Vec<RecordedFile>,
}

impl RecordWriter {
    pub fn start(card_root: &Path) -> Result<Self> {
        CardRecord::settle(card_root)?;
        std::fs::create_dir_all(card_root.join(MANAGED_FOLDER))?;
        Ok(RecordWriter {
            card_root: card_root.to_path_buf(),
            additions: File::create(in_managed_folder(card_root, ADDITIONS_FILE))?,
            recorded: 0,
            lines: 0,
            copied: Vec::new(),
        })
    }

    /// Write onto the Card, with `fill`, what becomes the new file
    /// `file.card_path` once [put in place](RecordWriter::put_in_place).
    pub fn write(
        &mut self,
        mut file: RecordedFile,
        fill: impl FnOnce(&mut BufWriter<&File>) -> std::io::Result<()>,
    ) -> Result<()> {
        if on_card(&self.card_root, &file.card_path).exists() {
            return Err(std::io::Error::from(ErrorKind::AlreadyExists).into());
        }
        let to = File::create(self.copying(self.copied.len()))?;
        let mut writer = BufWriter::with_capacity(COPY_BYTES, &to);
        fill(&mut writer)?;
        writer.flush()?;
        file.size = to.metadata()?.len();
        to.sync_all()?;
        self.copied.push(file);
        Ok(())
    }

    /// How many files wait to be put in place.
    pub fn waiting(&self) -> usize {
        self.copied.len()
    }

    /// Record the files copied since the last time and move them into their
    /// Crates' folders, giving what became of each, in order. One that fails,
    /// or is cut short, is neither there nor counted as recorded.
    pub fn put_in_place(&mut self) -> Vec<Result<()>> {
        if self.copied.is_empty() {
            return Vec::new();
        }
        let recorded = self.record_copied();
        let copied = std::mem::take(&mut self.copied);
        if let Err(e) = recorded {
            let reason = e.to_string();
            let failed = |_| Err(std::io::Error::other(reason.clone()).into());
            return copied.iter().map(failed).collect();
        }
        // A file that fails here stays where it was copied to, so that its line
        // does not count.
        let results = copied
            .iter()
            .enumerate()
            .map(|(n, file)| self.move_into_place(n, file))
            .collect();
        self.lines += copied.len();
        results
    }

    fn record_copied(&mut self) -> std::io::Result<()> {
        self.drop_failed()?;
        let mut lines = Vec::new();
        for file in &self.copied {
            serde_json::to_writer(&mut lines, file).expect("a record serialises");
            lines.push(b'\n');
        }
        self.additions.write_all(&lines)?;
        self.additions.sync_all()?;
        self.recorded += lines.len() as u64;
        Ok(())
    }

    fn move_into_place(&self, n: usize, file: &RecordedFile) -> Result<()> {
        let target = on_card(&self.card_root, &file.card_path);
        std::fs::create_dir_all(target.parent().expect("a Card path has a folder"))?;
        if target.exists() {
            return Err(std::io::Error::from(ErrorKind::AlreadyExists).into());
        }
        Ok(std::fs::rename(self.copying(n), target)?)
    }

    /// Where the `n`th file since the last ones put in place is copied to.
    fn copying(&self, n: usize) -> PathBuf {
        let name = format!("{COPYING_FILE}-{}", self.lines + n);
        in_managed_folder(&self.card_root, &name)
    }

    fn drop_failed(&mut self) -> std::io::Result<()> {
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

/// The files recorded in the additions and put in place, oldest first. One put
/// in place may have gone Missing since.
fn read_additions(card_root: &Path) -> Result<Vec<RecordedFile>> {
    let path = in_managed_folder(card_root, ADDITIONS_FILE);
    let Some(bytes) = read_if_there(&path)? else {
        return Ok(Vec::new());
    };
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
    let copying: HashSet<String> = copying_files(card_root)?.into_iter().collect();
    Ok(files
        .into_iter()
        .enumerate()
        .filter(|(line, _)| !copying.contains(&format!("{COPYING_FILE}-{line}")))
        .map(|(_, file)| file)
        .collect())
}

/// The names of the files a running or interrupted Upload was copying.
fn copying_files(card_root: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(card_root.join(MANAGED_FOLDER)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if is_copying_file(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// Whether a name in the Managed Folder is one an Upload copies to. Earlier
/// versions of the app used it without a number.
fn is_copying_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.strip_prefix(COPYING_FILE).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('-')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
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
    let Some(name) = path.strip_prefix(&card_key(&format!("/{MANAGED_FOLDER}/"))) else {
        return false;
    };
    is_copying_file(name)
        || [RECORD_FILE, PARTIAL_FILE, ADDITIONS_FILE]
            .iter()
            .any(|own| name == card_key(own))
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
