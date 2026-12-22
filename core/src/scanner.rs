//! The Scanner: walks the Library Root, finds WAVs, assigns each to a Pack and
//! groups them into Samples with one or more Versions. It only ever reads.

use crate::{wav, Result, ScanProgress};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::Path;
use walkdir::WalkDir;

/// One Sample found by a scan.
pub struct ScannedSample {
    /// Pack-group path plus the relative path inside the Pack, `/`-separated.
    pub id: String,
    /// File name without extension.
    pub name: String,
    /// Name of the Pack-group: the Pack's folder name without a format suffix.
    pub pack: String,
    /// Library-relative path of the Pack-group, empty for a file loose in the
    /// Library Root.
    pub pack_group: String,
    /// Every Version, best first: the first is the default chosen Version.
    pub versions: Vec<ScannedVersion>,
}

pub struct ScannedVersion {
    /// Path relative to the Library Root, `/`-separated.
    pub path: String,
    /// Folder name of the Pack this file is in (with any format suffix).
    pub pack: String,
    pub file_size: u64,
    /// What is known of the file's header, if it was read now or on an earlier
    /// scan, so the next scan can reuse it while the file is unchanged.
    pub header: Option<KnownHeader>,
}

/// The header facts a scan ranks Versions by, remembered with the size and
/// modification time of the file they were read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownHeader {
    pub file_size: u64,
    /// Nanoseconds since the Unix epoch.
    pub modified: i64,
    /// `None` if the header could not be read as a WAV.
    pub facts: Option<RankFacts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankFacts {
    pub bits_per_sample: u16,
    pub sample_rate: u32,
}

/// What a scan needs besides the Library Root.
pub struct ScanOptions<'a> {
    /// Folders the user marked as Packs, relative to the root, `/`-separated.
    pub pack_folders: &'a [String],
    /// Folder names to skip inside Packs (see [`is_skipped`]).
    pub skip_list: &'a [String],
    /// Headers known from earlier scans, by Library-relative path. A file whose
    /// size and modification time still match is not read again.
    pub known_headers: &'a HashMap<String, KnownHeader>,
}

/// The result of a scan.
pub struct Scan {
    /// Every Sample found, ordered by id.
    pub samples: Vec<ScannedSample>,
    /// How many WAV headers were read from disk (the rest were reused).
    pub headers_read: usize,
}

/// One WAV found under the Library Root.
struct FoundFile {
    path: String,
    name: String,
    /// The Pack folder the file belongs to, relative to the Library Root.
    pack_path: String,
    file_size: u64,
    /// Nanoseconds since the Unix epoch, if the file system reports it.
    modified: Option<i64>,
}

/// Every Sample under `root`, ordered by id, reporting progress as it goes.
pub fn scan(
    root: &Path,
    options: &ScanOptions,
    progress: &mut dyn FnMut(ScanProgress),
) -> Result<Scan> {
    let files = find_files(root, options.pack_folders, options.skip_list, progress)?;
    let mut reader = HeaderReader {
        root,
        known: options.known_headers,
        read: 0,
        to_read: 0,
        progress,
    };
    let samples = group_versions(&mut reader, files);
    let headers_read = reader.read;
    Ok(Scan {
        samples,
        headers_read,
    })
}

/// Reads the headers a scan needs, reusing those known from earlier scans.
struct HeaderReader<'a> {
    root: &'a Path,
    known: &'a HashMap<String, KnownHeader>,
    read: usize,
    to_read: usize,
    progress: &'a mut dyn FnMut(ScanProgress),
}

impl HeaderReader<'_> {
    /// The known header of `file`, if its size and modification time match.
    fn reusable(&self, file: &FoundFile) -> Option<KnownHeader> {
        let known = self.known.get(&file.path)?;
        (Some(known.modified) == file.modified && known.file_size == file.file_size)
            .then_some(*known)
    }

    fn header(&mut self, file: &FoundFile) -> Option<KnownHeader> {
        if let Some(known) = self.reusable(file) {
            return Some(known);
        }
        let full = file
            .path
            .split('/')
            .fold(self.root.to_path_buf(), |p, s| p.join(s));
        let read = wav::read_facts(&full);
        self.read += 1;
        if self.read.is_multiple_of(64) || self.read == self.to_read {
            (self.progress)(ScanProgress::Reading {
                headers_read: self.read,
                headers_to_read: self.to_read,
            });
        }
        // A file that could not be opened (e.g. the share dropped) is not
        // remembered, so the next scan tries it again.
        let facts = read.ok()?.map(|a| RankFacts {
            bits_per_sample: a.bits_per_sample,
            sample_rate: a.sample_rate,
        });
        Some(KnownHeader {
            file_size: file.file_size,
            // A file without a modification time is never recognised as unchanged.
            modified: file.modified.unwrap_or(i64::MIN),
            facts,
        })
    }
}

/// Groups files into Samples: files at the same relative path inside sibling
/// Packs that differ only by a format suffix are Versions of one Sample.
fn group_versions(reader: &mut HeaderReader, files: Vec<FoundFile>) -> Vec<ScannedSample> {
    let mut groups: BTreeMap<String, Vec<FoundFile>> = BTreeMap::new();
    for file in files {
        groups
            .entry(identity_in_pack(&file.path, &file.pack_path))
            .or_default()
            .push(file);
    }
    reader.to_read = groups
        .values()
        .filter(|files| files.len() > 1)
        .flatten()
        .filter(|f| reader.reusable(f).is_none())
        .count();
    groups
        .into_iter()
        .map(|(id, files)| {
            let pack_group = pack_group_path(&files[0].pack_path);
            let name = files[0].name.clone();
            ScannedSample {
                id,
                name,
                pack: last_part(&pack_group).to_string(),
                pack_group,
                versions: rank_versions(reader, files),
            }
        })
        .collect()
}

/// The Sample identity of a file in the Pack at `pack_path`: its Pack-group
/// plus its path inside the Pack.
fn identity_in_pack(path: &str, pack_path: &str) -> String {
    match pack_path {
        "" => path.to_string(),
        pack => format!("{}/{}", pack_group_path(pack), &path[pack.len() + 1..]),
    }
}

/// The identity a scan with these marked Pack folders and skip list would give
/// the Sample holding the file at a Library-relative path, or `None` if the
/// scan would skip the file. Reads nothing from disk.
pub fn sample_identity(
    path: &str,
    pack_folders: &[String],
    skip_list: &[String],
) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    let skipped = (1..parts.len()).any(|depth| {
        is_skipped(OsStr::new(parts[depth - 1]), skip_list)
            && is_inside_a_pack(&parts[..depth].join("/"), pack_folders)
    });
    if skipped {
        return None;
    }
    Some(identity_in_pack(path, &pack_path(path, pack_folders)))
}

/// Orders a Sample's files best first: highest bit depth, then highest sample
/// rate, then largest file; ties go to the Pack without a format suffix, then
/// to path order. Headers are read only when there is a choice to make.
fn rank_versions(reader: &mut HeaderReader, files: Vec<FoundFile>) -> Vec<ScannedVersion> {
    let mut ranked: Vec<(Option<KnownHeader>, FoundFile)> = if files.len() == 1 {
        files
            .into_iter()
            .map(|f| (reader.reusable(&f), f))
            .collect()
    } else {
        files.into_iter().map(|f| (reader.header(&f), f)).collect()
    };
    ranked.sort_by_key(|(header, f)| {
        let audio = header.and_then(|h| h.facts);
        (
            std::cmp::Reverse(audio.map_or(0, |a| a.bits_per_sample)),
            std::cmp::Reverse(audio.map_or(0, |a| a.sample_rate)),
            std::cmp::Reverse(f.file_size),
            format_suffix(last_part(&f.pack_path)).is_some(),
            f.path.clone(),
        )
    });
    ranked
        .into_iter()
        .map(|(header, f)| ScannedVersion {
            pack: last_part(&f.pack_path).to_string(),
            path: f.path,
            file_size: f.file_size,
            header,
        })
        .collect()
}

/// A Pack's path with any format suffix removed from its folder name, so that
/// "Vendor/Pack - 16bit" and "Vendor/Pack" share the Pack-group "Vendor/Pack".
fn pack_group_path(pack_path: &str) -> String {
    match format_suffix(last_part(pack_path)) {
        Some(stripped) => format!(
            "{}{stripped}",
            &pack_path[..pack_path.len() - last_part(pack_path).len()]
        ),
        None => pack_path.to_string(),
    }
}

/// If a Pack folder name ends in a format suffix such as " - 16bit",
/// " - 24-bit" or " - 8 Bit", the name without it. Other suffixes (" - Legacy",
/// " - Samples From Mars") are part of a different Pack's name.
fn format_suffix(pack_name: &str) -> Option<&str> {
    let (stripped, suffix) = pack_name.rsplit_once(" - ")?;
    let compact: String = suffix
        .chars()
        .filter(|c| !matches!(c, ' ' | '-'))
        .collect::<String>()
        .to_lowercase();
    let digits = compact.strip_suffix("bit")?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then_some(stripped)
}

fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Every WAV under `root`, with Library-relative `/`-separated paths.
fn find_files(
    root: &Path,
    pack_folders: &[String],
    skip_list: &[String],
    progress: &mut dyn FnMut(ScanProgress),
) -> Result<Vec<FoundFile>> {
    let mut rows = Vec::new();
    let mut folders_searched: usize = 0;
    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            !(e.file_type().is_dir()
                && is_skipped(e.file_name(), skip_list)
                && is_inside_a_pack(&relative_path(root, e.path()), pack_folders))
        });
    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            // The root itself must be readable; anything below it that isn't
            // (e.g. a permission-denied folder) is skipped, not fatal.
            Err(e) if e.depth() == 0 => return Err(std::io::Error::other(e.to_string()).into()),
            Err(_) => continue,
        };
        if entry.file_type().is_dir() {
            folders_searched += 1;
            if folders_searched.is_multiple_of(64) {
                progress(ScanProgress::Finding {
                    folders_searched,
                    wavs_found: rows.len(),
                });
            }
        }
        if !entry.file_type().is_file() || !is_wav(entry.path()) {
            continue;
        }
        let path = relative_path(root, entry.path());
        let name = entry
            .path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let pack_path = pack_path(&path, pack_folders);
        // On Windows the size and time come with the directory listing, at no
        // extra cost.
        let metadata = entry.metadata().ok();
        let file_size = metadata.as_ref().map_or(0, |m| m.len());
        let modified = metadata
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_nanos()).ok());
        rows.push(FoundFile {
            path,
            name,
            pack_path,
            file_size,
            modified,
        });
    }
    progress(ScanProgress::Finding {
        folders_searched,
        wavs_found: rows.len(),
    });
    Ok(rows)
}

/// Depth of a Pack folder below the Library Root (root / vendor / pack). The
/// skip list applies only inside Packs, so a vendor or Pack whose name looks
/// like a skip-list entry (e.g. "MPC60 From Mars") is never hidden.
const PACK_DEPTH: usize = 2;

/// A walked path relative to the Library Root, `/`-separated.
fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("walked path is under root")
        .iter()
        .map(|c| c.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The Pack folder of a Library-relative file path: the deepest folder above
/// it marked as a Pack, otherwise the default Pack.
fn pack_path(path: &str, pack_folders: &[String]) -> String {
    pack_folders
        .iter()
        .filter(|folder| is_below(path, folder))
        .max_by_key(|folder| folder.len())
        .cloned()
        .unwrap_or_else(|| default_pack_path(path))
}

/// Whether a folder (Library-relative) lies strictly inside a Pack: below the
/// default Pack depth or below a folder marked as a Pack. A marked folder is a
/// Pack itself, never inside one.
fn is_inside_a_pack(folder: &str, pack_folders: &[String]) -> bool {
    if pack_folders.iter().any(|f| f == folder) {
        return false;
    }
    folder.split('/').count() > PACK_DEPTH || pack_folders.iter().any(|f| is_below(folder, f))
}

/// Whether `path` lies strictly below the folder `folder`.
fn is_below(path: &str, folder: &str) -> bool {
    path.len() > folder.len() + 1
        && path.starts_with(folder)
        && path.as_bytes()[folder.len()] == b'/'
}

/// The default Pack of a Library-relative file path: its folder at
/// [`PACK_DEPTH`], or its own folder if it sits higher up.
fn default_pack_path(path: &str) -> String {
    let folders: Vec<&str> = path.split('/').collect();
    let folders = &folders[..folders.len() - 1];
    folders[..folders.len().min(PACK_DEPTH)].join("/")
}

/// Folders that only hold copies of a Pack for other software: the skip list
/// until the user edits it.
pub const DEFAULT_SKIP_LIST: &[&str] = &[
    "Maschine",
    "MPC*",
    "Ableton*",
    "Kontakt",
    "Battery",
    "Logic EXS",
    "Reason*",
    "FL Studio",
    "SFZ",
];

/// Whether a folder name matches the skip list. An entry ending in `*` matches
/// any folder name starting with it; the rest match whole names. Matching
/// ignores case.
fn is_skipped(folder: &OsStr, skip_list: &[String]) -> bool {
    let folder = folder.to_string_lossy().to_lowercase();
    skip_list.iter().any(|entry| match entry.strip_suffix('*') {
        Some(prefix) => folder.starts_with(&prefix.to_lowercase()),
        None => folder == entry.to_lowercase(),
    })
}

/// Whether the file name ends in `.wav`, in any case. Matches on the name rather
/// than `Path::extension`, which reads a bare ".wav" as a dotfile with none.
fn is_wav(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().as_encoded_bytes();
    name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".wav")
}
