//! Preview support: local caches that make auditioning a Library on a network
//! share feel instant. Waveform peaks are kept per Sample; recently played audio
//! is copied into a size-capped folder, evicting the least recently used copy.
//!
//! Everything lives in its own folder under the app's data directory, apart from
//! the Catalog, so deleting that folder only costs re-reading. Nothing is ever
//! written under the Library Root. A cached entry is trusted while its WAV's
//! size and modification time are unchanged, or while the WAV can't be reached.

use crate::{wav, Peak, Result, Waveform, WAVEFORM_POINTS};
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub struct PreviewCache {
    conn: Connection,
    audio_dir: PathBuf,
}

/// What a WAV looked like when it was cached: enough to notice it has changed
/// without reading it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified_ns: i64,
}

impl Stamp {
    /// The stamp of the file at `path`, or the error if it can't be reached.
    fn of(path: &Path) -> std::io::Result<Stamp> {
        let meta = fs::metadata(path)?;
        let modified_ns = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        Ok(Stamp {
            size: meta.len(),
            modified_ns,
        })
    }
}

impl PreviewCache {
    /// Open the caches kept in `dir` (created if missing).
    pub fn open(dir: &Path) -> Result<Self> {
        let audio_dir = dir.join("audio");
        fs::create_dir_all(&audio_dir)?;
        let conn = Connection::open(dir.join("preview-cache.sqlite"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS waveforms (
                path     TEXT PRIMARY KEY,
                size     INTEGER NOT NULL,
                modified INTEGER NOT NULL,
                peaks    BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS audio (
                path      TEXT PRIMARY KEY,
                size      INTEGER NOT NULL,
                modified  INTEGER NOT NULL,
                file      TEXT NOT NULL,
                last_used INTEGER NOT NULL
            );",
        )?;
        let cache = PreviewCache { conn, audio_dir };
        cache.remove_unlisted_audio()?;
        Ok(cache)
    }

    /// The waveform of the Sample at Library-relative `path`, whose WAV is at
    /// `source`: from the cache when it is still good, otherwise read and cached.
    pub fn waveform(&self, path: &str, source: &Path) -> Result<Waveform> {
        let stamp = Stamp::of(source);
        let cached = self
            .conn
            .query_row(
                "SELECT size, modified, peaks FROM waveforms WHERE path = ?1",
                [path],
                |r| {
                    Ok((
                        Stamp {
                            size: r.get(0)?,
                            modified_ns: r.get(1)?,
                        },
                        r.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()?;
        if let Some((cached_stamp, blob)) = cached {
            if stamp.as_ref().map_or(true, |s| *s == cached_stamp) {
                return Ok(Waveform {
                    peaks: decode_peaks(&blob),
                });
            }
        }
        let stamp = stamp?;
        let peaks = wav::read_peaks(source, WAVEFORM_POINTS)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO waveforms (path, size, modified, peaks)
             VALUES (?1, ?2, ?3, ?4)",
            params![path, stamp.size, stamp.modified_ns, encode_peaks(&peaks)],
        )?;
        Ok(Waveform { peaks })
    }

    /// The file to play for the Sample at Library-relative `path`, whose WAV is
    /// at `source`: a local copy, made now if there is no good one, after which
    /// the least recently played copies are evicted to keep the cache within
    /// `limit` bytes. A WAV larger than the whole limit is played from `source`.
    pub fn audio_file(&self, path: &str, source: &Path, limit: u64) -> Result<PathBuf> {
        let stamp = Stamp::of(source);
        if let Some((cached_stamp, file)) = self.cached_audio(path)? {
            let file = self.audio_dir.join(file);
            if stamp.as_ref().map_or(true, |s| *s == cached_stamp) && file.is_file() {
                self.conn.execute(
                    "UPDATE audio SET last_used = (SELECT MAX(last_used) + 1 FROM audio)
                     WHERE path = ?1",
                    [path],
                )?;
                return Ok(file);
            }
            self.forget_audio(path, &file)?;
        }
        let stamp = stamp?;
        if stamp.size > limit {
            return Ok(source.to_path_buf());
        }
        // The name changes whenever the WAV does, so a copy the player still
        // holds open is never written over.
        let name = format!(
            "{:016x}-{}-{}.wav",
            fnv1a(path.as_bytes()),
            stamp.size,
            stamp.modified_ns
        );
        let file = self.audio_dir.join(&name);
        let already_there = fs::metadata(&file).is_ok_and(|m| m.len() == stamp.size);
        if !already_there {
            let part = self.audio_dir.join(format!("{name}.part"));
            fs::copy(source, &part)?;
            fs::rename(&part, &file)?;
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO audio (path, size, modified, file, last_used)
             VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(last_used), 0) + 1 FROM audio))",
            params![path, stamp.size, stamp.modified_ns, name],
        )?;
        self.evict_audio(limit)?;
        Ok(file)
    }

    /// Evict the least recently played copies until the cache fits in `limit`.
    pub fn evict_audio(&self, limit: u64) -> Result<()> {
        let mut total: u64 =
            self.conn
                .query_row("SELECT COALESCE(SUM(size), 0) FROM audio", [], |r| r.get(0))?;
        while total > limit {
            let (path, size, file): (String, u64, String) = self.conn.query_row(
                "SELECT path, size, file FROM audio ORDER BY last_used LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            self.forget_audio(&path, &self.audio_dir.join(file))?;
            total -= size;
        }
        Ok(())
    }

    fn cached_audio(&self, path: &str) -> Result<Option<(Stamp, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT size, modified, file FROM audio WHERE path = ?1",
                [path],
                |r| {
                    Ok((
                        Stamp {
                            size: r.get(0)?,
                            modified_ns: r.get(1)?,
                        },
                        r.get(2)?,
                    ))
                },
            )
            .optional()?)
    }

    /// Drop a cached copy. If the file can't be deleted yet (the player may
    /// still hold it open), it is swept up the next time the cache is opened.
    fn forget_audio(&self, path: &str, file: &Path) -> Result<()> {
        self.conn
            .execute("DELETE FROM audio WHERE path = ?1", [path])?;
        let _ = fs::remove_file(file);
        Ok(())
    }

    /// Delete files in the audio folder the cache does not list: copies whose
    /// deletion failed earlier, and copies cut short by a crash.
    fn remove_unlisted_audio(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("SELECT 1 FROM audio WHERE file = ?1")?;
        for entry in fs::read_dir(&self.audio_dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !stmt.exists([&name])? {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

/// FNV-1a: a small hash that, unlike std's, is fixed across Rust versions, so
/// cache file names stay stable.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

fn encode_peaks(peaks: &[Peak]) -> Vec<u8> {
    peaks
        .iter()
        .flat_map(|p| [p.min.to_le_bytes(), p.max.to_le_bytes()])
        .flatten()
        .collect()
}

fn decode_peaks(blob: &[u8]) -> Vec<Peak> {
    let (pairs, _) = blob.as_chunks::<8>();
    pairs
        .iter()
        .map(|b| {
            let (min, max) = b.split_at(4);
            Peak {
                min: f32::from_le_bytes(min.try_into().unwrap()),
                max: f32::from_le_bytes(max.try_into().unwrap()),
            }
        })
        .collect()
}
