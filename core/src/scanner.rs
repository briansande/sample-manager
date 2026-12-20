//! The Scanner: walks the Library Root and finds Samples. It only ever reads.

use crate::{Result, SampleRow};
use std::ffi::OsStr;
use std::path::Path;
use walkdir::WalkDir;

/// Every WAV under `root`, as rows with Library-relative `/`-separated paths.
pub fn scan(root: &Path) -> Result<Vec<SampleRow>> {
    let mut rows = Vec::new();
    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            !(e.depth() > PACK_DEPTH && e.file_type().is_dir() && is_skipped(e.file_name()))
        });
    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            // The root itself must be readable; anything below it that isn't
            // (e.g. a permission-denied folder) is skipped, not fatal.
            Err(e) if e.depth() == 0 => return Err(std::io::Error::other(e.to_string()).into()),
            Err(_) => continue,
        };
        if !entry.file_type().is_file() || !is_wav(entry.path()) {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .expect("walked path is under root");
        let path = rel
            .iter()
            .map(|c| c.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let name = rel
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        rows.push(SampleRow { name, path });
    }
    Ok(rows)
}

/// Depth of a Pack folder below the Library Root (root / vendor / pack). The
/// skip list applies only inside Packs, so a vendor or Pack whose name looks
/// like a skip-list entry (e.g. "MPC60 From Mars") is never hidden.
const PACK_DEPTH: usize = 2;

/// Folders that only hold copies of a Pack for other software. An entry ending
/// in `*` matches any folder name starting with it; the rest match whole names.
/// Matching ignores case.
const DEFAULT_SKIP_LIST: &[&str] = &[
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

fn is_skipped(folder: &OsStr) -> bool {
    let folder = folder.to_string_lossy().to_lowercase();
    DEFAULT_SKIP_LIST
        .iter()
        .any(|entry| match entry.strip_suffix('*') {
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
