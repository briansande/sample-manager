//! Test harness shared by every core test: a fake Library Root builder and a
//! directory-tree hash for asserting that the Library is never modified.
#![allow(dead_code)]

use sample_library_core::{Core, Drive, Drives, RowSelection};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// Format of a generated WAV file.
#[derive(Clone, Copy, Debug)]
pub struct WavFormat {
    pub bits: u16,
    pub channels: u16,
    pub sample_rate: u32,
}

impl WavFormat {
    pub const MONO_16: WavFormat = WavFormat {
        bits: 16,
        channels: 1,
        sample_rate: 44_100,
    };
    pub const STEREO_24: WavFormat = WavFormat {
        bits: 24,
        channels: 2,
        sample_rate: 48_000,
    };
}

/// Bytes of a tiny valid PCM WAV file, a few frames long.
pub fn wav_bytes(format: WavFormat, frames: u32) -> Vec<u8> {
    wav_bytes_with_chunks(format, frames, &[])
}

/// Bytes of a PCM WAV file with extra chunks between `fmt ` and `data`, as real
/// Packs ship (e.g. `smpl` and an odd-sized `inst`, padded to an even length).
pub fn wav_bytes_with_chunks(
    format: WavFormat,
    frames: u32,
    extra: &[(&[u8; 4], &[u8])],
) -> Vec<u8> {
    let block_align = format.channels * format.bits / 8;
    let data_len = frames * block_align as u32;
    let mut body = Vec::new();
    body.extend_from_slice(b"WAVE");
    body.extend_from_slice(b"fmt ");
    body.extend_from_slice(&16u32.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes()); // PCM
    body.extend_from_slice(&format.channels.to_le_bytes());
    body.extend_from_slice(&format.sample_rate.to_le_bytes());
    body.extend_from_slice(&(format.sample_rate * block_align as u32).to_le_bytes());
    body.extend_from_slice(&block_align.to_le_bytes());
    body.extend_from_slice(&format.bits.to_le_bytes());
    for (id, bytes) in extra {
        body.extend_from_slice(*id);
        body.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        body.extend_from_slice(bytes);
        if bytes.len() % 2 == 1 {
            body.push(0);
        }
    }
    body.extend_from_slice(b"data");
    body.extend_from_slice(&data_len.to_le_bytes());
    body.extend((0..data_len).map(|i| (i * 37 % 251) as u8));
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Bytes of a PCM WAV holding the given samples, interleaved by channel, each
/// from -1.0 to 1.0 (1.0 is clipped to the largest positive value).
pub fn wav_from_samples(format: WavFormat, samples: &[f64]) -> Vec<u8> {
    wav_from_samples_with_chunks(format, samples, &[])
}

/// [`wav_from_samples`] with extra chunks before the audio, as in
/// [`wav_bytes_with_chunks`].
pub fn wav_from_samples_with_chunks(
    format: WavFormat,
    samples: &[f64],
    extra: &[(&[u8; 4], &[u8])],
) -> Vec<u8> {
    let frames = (samples.len() / format.channels as usize) as u32;
    let mut bytes = wav_bytes_with_chunks(format, frames, extra);
    let data_start = bytes.len() - samples.len() * (format.bits / 8) as usize;
    let mut data = Vec::new();
    for &s in samples {
        match format.bits {
            8 => data.push(((s * 128.0).clamp(-128.0, 127.0) + 128.0) as u8),
            16 => data
                .extend_from_slice(&((s * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()),
            24 => data.extend_from_slice(
                &((s * 8_388_608.0).clamp(-8_388_608.0, 8_388_607.0) as i32).to_le_bytes()[..3],
            ),
            bits => panic!("no fixture encoder for {bits}-bit samples"),
        }
    }
    bytes[data_start..].copy_from_slice(&data);
    bytes
}

/// A fake Library Root in a temp dir. Paths are relative to the root and use `/`.
pub struct LibraryFixture {
    dir: TempDir,
}

impl LibraryFixture {
    pub fn empty() -> Self {
        LibraryFixture {
            dir: tempfile::tempdir().expect("create temp Library Root"),
        }
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn wav(self, rel: &str, format: WavFormat) -> Self {
        self.wav_frames(rel, format, 8)
    }

    /// A WAV of a known length, for tests that read its header facts back.
    pub fn wav_frames(self, rel: &str, format: WavFormat, frames: u32) -> Self {
        self.file(rel, &wav_bytes(format, frames))
    }

    /// Writes a file. Panics if any part of `rel` differs only by case from an
    /// existing entry: Windows would silently merge the two, so the fixture
    /// would not hold what the test describes.
    pub fn file(self, rel: &str, bytes: &[u8]) -> Self {
        self.assert_no_case_clash(rel);
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        self
    }

    fn assert_no_case_clash(&self, rel: &str) {
        let mut dir = self.root().to_path_buf();
        for part in rel.split('/') {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries {
                    let existing = entry.unwrap().file_name().to_string_lossy().into_owned();
                    assert!(
                        existing == part || !existing.eq_ignore_ascii_case(part),
                        "fixture path {rel:?}: {part:?} differs only by case from existing {existing:?}"
                    );
                }
            }
            dir.push(part);
        }
    }

    /// A Library laid out like real Packs: vendor / pack / WAV / nested hit
    /// folders, DAW-copy folders that must be skipped, upper-case `.WAV`,
    /// non-WAV files that must be ignored, a "- 16bit" sibling Pack holding
    /// 16-bit Versions at identical relative paths, and a "- Legacy" Pack whose
    /// different recordings must not be merged.
    pub fn typical() -> Self {
        Self::empty()
            .wav(
                "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
                WavFormat::STEREO_24,
            )
            .wav(
                "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav",
                WavFormat::STEREO_24,
            )
            .wav(
                "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV",
                WavFormat::MONO_16,
            )
            .wav(
                "Vendor/808 From Mars/Maschine/Kick 01.wav",
                WavFormat::STEREO_24,
            )
            .wav(
                "Vendor/808 From Mars/MPC Expansion/Kick 01.wav",
                WavFormat::STEREO_24,
            )
            .file("Vendor/808 From Mars/AIFF/Kick 01.aif", b"FORM....AIFF")
            .file("Vendor/808 From Mars/REX/Loop 01.rx2", b"rex")
            .file(
                "Vendor/808 From Mars/808 From Mars.nki",
                b"kontakt instrument",
            )
            .file("Vendor/808 From Mars/Project.als", b"ableton project")
            .wav(
                "Vendor/SID From Mars/WAV/Leads/Lead 01.wav",
                WavFormat::MONO_16,
            )
            .wav(
                "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav",
                WavFormat::MONO_16,
            )
            .wav(
                "Vendor/808 From Mars - 16bit/WAV/Hats/Closed/CH 01.WAV",
                WavFormat::MONO_16,
            )
            .wav(
                "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav",
                WavFormat::MONO_16,
            )
    }
}

impl LibraryFixture {
    /// Adds a Multisample laid out like real ones: one folder of note files
    /// with MIDI-number prefixes, sharps and negative octaves, here in a Pack with a "- 16bit" sibling; next to it a near-miss of files that
    /// share a prefix but are no note series. Opt-in, so tests that list every
    /// Sample of [`LibraryFixture::typical`] keep their listings.
    pub fn with_multisample_sets(self) -> Self {
        const NOTES: &[&str] = &[
            "0_Square_ARP_C-2",
            "1_Square_ARP_C#-2",
            "12_Square_ARP_C-1",
            "24_Square_ARP_C0",
            "60_Square_ARP_C3",
            "102_Square_ARP_F#6",
            "127_Square_ARP_G8",
        ];
        let lib = NOTES.iter().fold(self, |lib, note| {
            lib.wav(
                &format!("Vendor/Synth From Mars/WAV/Instruments/Square/{note}.wav"),
                WavFormat::STEREO_24,
            )
            .wav(
                &format!("Vendor/Synth From Mars - 16bit/WAV/Instruments/Square/{note}.wav"),
                WavFormat::MONO_16,
            )
        });
        [
            "Square Lead 01",
            "Square Lead 02",
            "Square Lead A",
            "Square Lead B",
        ]
        .iter()
        .fold(lib, |lib, name| {
            lib.wav(
                &format!("Vendor/Synth From Mars/WAV/Instruments/Square/{name}.wav"),
                WavFormat::MONO_16,
            )
        })
    }

    /// Adds a set named by MIDI note number, as Micro From Mars names them:
    /// 24 to 84 in a folder of its own.
    pub fn with_midi_numbered_set(self) -> Self {
        (24..=84).fold(self, |lib, n| {
            lib.wav(
                &format!("Vendor/Micro From Mars/WAV/MicroMoog 1/SFM-MicroMoog1-{n}.wav"),
                WavFormat::STEREO_24,
            )
        })
    }

    /// Adds numbered drum hits as 808 From Mars has them: six of each decay of
    /// one kick, in one folder.
    pub fn with_numbered_hits(self) -> Self {
        ["A", "B"].iter().fold(self, |lib, decay| {
            (1..=6).fold(lib, |lib, n| {
                lib.wav(
                    &format!("Vendor/808 From Mars/WAV/Kicks/BD A 808 Decay {decay} {n:02}.wav"),
                    WavFormat::STEREO_24,
                )
            })
        })
    }
}

/// A new Catalog, in the returned folder, that has scanned `library`.
pub fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// Replace a file's bytes but put its modification time back, so its size and
/// time look unchanged: a cache that answers from the old bytes afterwards
/// cannot have read the file again.
pub fn overwrite_keeping_modified_time(path: &Path, bytes: &[u8]) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    fs::write(path, bytes).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

/// A hash of a directory tree: every relative path (files and folders) and the
/// bytes of every file. Two equal hashes mean the trees are byte-identical.
pub fn tree_hash(root: &Path) -> String {
    let mut entries: Vec<PathBuf> = Vec::new();
    collect(root, root, &mut entries);
    hash_entries(root, entries)
}

fn hash_entries(root: &Path, mut entries: Vec<PathBuf>) -> String {
    entries.sort();
    let mut hasher = Sha256::new();
    for rel in entries {
        let full = root.join(&rel);
        hasher.update(rel.to_string_lossy().as_bytes());
        if full.is_file() {
            hasher.update(b"\0file\0");
            hasher.update(fs::read(&full).unwrap());
        } else {
            hasher.update(b"\0dir\0");
        }
    }
    format!("{:x}", hasher.finalize())
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.strip_prefix(root).unwrap().to_path_buf());
        if path.is_dir() {
            collect(root, &path, out);
        }
    }
}

/// Drives the tests mount and unmount at will, standing in for the PC's real
/// drives: each is a volume identity mounted at some folder (its "drive letter").
#[derive(Clone, Default)]
pub struct FakeDrives(Arc<Mutex<Vec<Drive>>>);

impl FakeDrives {
    /// Mount a volume at `root`, replacing any earlier mount of the same volume.
    pub fn mount(&self, volume_id: &str, label: &str, root: &Path, free_bytes: u64) {
        let mut drives = self.0.lock().unwrap();
        drives.retain(|d| d.volume_id != volume_id);
        drives.push(Drive {
            root: root.to_path_buf(),
            volume_id: volume_id.to_string(),
            label: label.to_string(),
            removable: true,
            free_bytes,
            total_bytes: 32 * GB,
            cluster_size: CLUSTER,
        });
    }

    /// Unplug a volume.
    pub fn unmount(&self, volume_id: &str) {
        self.0.lock().unwrap().retain(|d| d.volume_id != volume_id);
    }
}

impl Drives for FakeDrives {
    fn list(&self) -> std::io::Result<Vec<Drive>> {
        Ok(self.0.lock().unwrap().clone())
    }
}

pub const GB: u64 = 1024 * 1024 * 1024;
/// Allocation unit of every fake drive, as on a FAT32 SD card.
pub const CLUSTER: u64 = 4096;

/// A fake M8 Card in a temp dir, holding what a used Card holds outside the
/// Managed Folder: songs, instruments and hand-placed samples. Those must be
/// byte-identical after anything the app does.
pub struct CardFixture {
    dir: TempDir,
}

impl CardFixture {
    /// A Card that has been used on the M8, with no Managed Folder yet.
    pub fn used() -> Self {
        let card = CardFixture {
            dir: tempfile::tempdir().expect("create temp Card"),
        };
        for (rel, bytes) in [
            ("Songs/Techno Jam.m8s", b"M8VERSION song".as_slice()),
            ("Songs/Old/Sketch 1.m8s", b"M8VERSION song 2"),
            ("Instruments/Acid Bass.m8i", b"M8VERSION instrument"),
            ("Samples/Mine/kick.wav", &wav_bytes(WavFormat::MONO_16, 4)),
            (
                "Samples/Mine/Kick 01.wav",
                &wav_bytes(WavFormat::MONO_16, 2),
            ),
            ("Themes/Dark.m8t", b"theme"),
        ] {
            let path = card.root().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        card
    }

    /// The folder the Card is mounted at.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// A hash of everything on the Card outside the Managed Folder `/LIB`.
    pub fn outside_lib_hash(&self) -> String {
        tree_hash_except(self.root(), "LIB")
    }
}

/// [`tree_hash`] leaving out one top-level entry and everything under it.
pub fn tree_hash_except(root: &Path, skip: &str) -> String {
    let mut entries: Vec<PathBuf> = Vec::new();
    collect(root, root, &mut entries);
    entries.retain(|rel| rel.components().next().map(|c| c.as_os_str()) != Some(skip.as_ref()));
    hash_entries(root, entries)
}

/// A Selection of just this Sample.
pub fn only(id: &str) -> RowSelection {
    RowSelection {
        samples: vec![id.into()],
        ..RowSelection::default()
    }
}
