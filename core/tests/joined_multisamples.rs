//! A Multisample that is not of drums, percussion or loops is one thing in the
//! Checks and in a Crate, and one file on the Card, which the M8 slices.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{
    CardFile, CardFileState, Core, LibraryQuery, LocalTime, RowSelection, SoundType, TagTarget,
};
use std::fs;
use support::{wav_from_samples, CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};
use tempfile::TempDir;

const SET: &str = "Vendor/Synth Pack/WAV/Set";
const M8: &str = "1A2B-3C4D";
const JOINED: &str = "/LIB/Kit/SYNTH/SynthP Pluck C0-C5.wav";

const MONO_24: WavFormat = WavFormat {
    bits: 24,
    channels: 1,
    sample_rate: 44_100,
};

fn pluck(note: &str) -> String {
    format!("{SET}/Pluck {note}.wav")
}

struct Setup {
    library: LibraryFixture,
    card: CardFixture,
    data: TempDir,
    core: Core,
}

fn open(card: &CardFixture, data: &TempDir) -> Core {
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    Core::open_with_drives(data.path(), Box::new(drives)).unwrap()
}

fn setup(library: LibraryFixture) -> Setup {
    let card = CardFixture::used();
    let data = tempfile::tempdir().unwrap();
    let core = open(&card, &data).with_documents(data.path());
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    Setup {
        library,
        card,
        data,
        core,
    }
}

/// The Multisample "Pluck" with these notes.
fn plucks(notes: &[&str]) -> Setup {
    setup(notes.iter().fold(LibraryFixture::empty(), |lib, note| {
        lib.wav(&pluck(note), WavFormat::MONO_16)
    }))
}

impl Setup {
    fn kit(&self, ids: &[String]) -> i64 {
        let kit = self.core.create_crate("Kit").unwrap().id;
        self.core.add_to_crate(kit, ids).unwrap();
        kit
    }

    fn members(&self, crate_id: i64) -> Vec<String> {
        let members = self.core.crate_samples(crate_id).unwrap();
        members.into_iter().map(|s| s.id).collect()
    }

    fn uploaded(&self, crate_id: i64) -> Vec<(String, bool)> {
        let summary = self.core.upload(crate_id).unwrap();
        assert_eq!(summary.failed, []);
        let added = summary.added.into_iter();
        added.map(|f| (f.card_path, f.joined)).collect()
    }

    fn joined_wav(&self) -> Wav {
        Wav::parse(&fs::read(self.card.root().join(&JOINED[1..])).unwrap())
    }

    fn card_files(&self) -> Vec<CardFile> {
        let folders = self.core.card_contents().unwrap().managed.into_iter();
        folders
            .flat_map(|c| c.folders)
            .flat_map(|f| f.files)
            .collect()
    }
}

/// A WAV as the M8 reads it.
struct Wav {
    channels: u16,
    rate: u32,
    bits: u16,
    /// Interleaved.
    samples: Vec<f64>,
    /// In frames.
    cues: Vec<usize>,
}

impl Wav {
    fn parse(bytes: &[u8]) -> Wav {
        let u16_at = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
        assert_eq!(u32_at(4) as usize + 8, bytes.len());
        let mut wav = Wav {
            channels: 0,
            rate: 0,
            bits: 0,
            samples: Vec::new(),
            cues: Vec::new(),
        };
        let mut at = 12;
        while at < bytes.len() {
            let len = u32_at(at + 4) as usize;
            let body = at + 8;
            match &bytes[at..at + 4] {
                b"fmt " => {
                    assert_eq!(u16_at(body), 1);
                    wav.channels = u16_at(body + 2);
                    wav.rate = u32_at(body + 4);
                    wav.bits = u16_at(body + 14);
                }
                b"data" => {
                    let size = wav.bits as usize / 8;
                    let samples = bytes[body..body + len].chunks_exact(size);
                    let value = |b: &[u8]| {
                        let mut wide = [0u8; 4];
                        wide[4 - size..].copy_from_slice(b);
                        f64::from(i32::from_le_bytes(wide)) / 2_147_483_648.0
                    };
                    wav.samples = samples.map(value).collect();
                }
                b"cue " => {
                    let point = |i| {
                        let point = body + 4 + 24 * i;
                        assert_eq!(&bytes[point + 8..point + 12], b"data");
                        assert_eq!(u32_at(point + 4), u32_at(point + 20));
                        u32_at(point + 20) as usize
                    };
                    wav.cues = (0..u32_at(body) as usize).map(point).collect();
                }
                other => panic!("unexpected chunk {other:?}"),
            }
            at = body + len + len % 2;
        }
        wav
    }

    /// The samples of the slice `semitones` above C0.
    fn slice(&self, semitones: usize) -> &[f64] {
        let channels = self.channels as usize;
        let frames = self.samples.len() / channels;
        let end = self.cues.get(semitones + 1).copied().unwrap_or(frames);
        &self.samples[self.cues[semitones] * channels..end * channels]
    }
}

fn sine(hz: f64, rate: u32, frames: usize) -> Vec<f64> {
    (0..frames)
        .map(|i| 0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin())
        .collect()
}

/// The pitch of a sine, from its rising zero crossings.
fn pitch_of(samples: &[f64], rate: u32) -> f64 {
    let crossings: Vec<f64> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + w[0] / (w[0] - w[1]))
        .collect();
    let periods = (crossings.len() - 1) as f64;
    periods * f64::from(rate) / (crossings.last().unwrap() - crossings[0])
}

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[test]
fn every_note_from_c0_to_c5_is_a_slice_holding_its_own_recording() {
    // C-1 to C6, each a few frames longer than the last and of its own level.
    let level = |midi: usize| midi as f64 / 256.0;
    let library = (12..=96).fold(LibraryFixture::empty(), |lib, midi: usize| {
        let note = format!("{}{}", NAMES[midi % 12], midi as i32 / 12 - 2);
        let audio = vec![level(midi); 10 + midi];
        lib.file(&pluck(&note), &wav_from_samples(MONO_24, &audio))
    });
    let s = setup(library);
    let kit = s.kit(&[pluck("F2")]);

    assert_eq!(s.uploaded(kit), [(JOINED.to_string(), true)]);

    let wav = s.joined_wav();
    assert_eq!((wav.channels, wav.rate, wav.bits), (1, 44_100, 24));
    assert_eq!(wav.cues.len(), 61);
    for semitones in 0..61 {
        let midi = 24 + semitones;
        assert_eq!(wav.slice(semitones), vec![level(midi); 10 + midi]);
    }
}

#[test]
fn a_missing_note_is_repitched_from_the_nearest_one() {
    // C2 and C4 only, plus a C-2 too far down to be the nearest to any slice.
    let hz = |semitones_above_c0: f64| 32.7032 * 2f64.powf(semitones_above_c0 / 12.0);
    let note = |semitones: f64| wav_from_samples(MONO_24, &sine(hz(semitones), 44_100, 22_050));
    let library = LibraryFixture::empty()
        .file(&pluck("C-2"), &note(-24.0))
        .file(&pluck("C2"), &note(24.0))
        .file(&pluck("C4"), &note(48.0));
    let s = setup(library);

    s.uploaded(s.kit(&[pluck("C2")]));

    let wav = s.joined_wav();
    for semitones in [1, 12, 19, 23, 24, 25, 31, 36, 37, 48, 55, 60] {
        let slice = wav.slice(semitones);
        let expected = hz(semitones as f64);
        let cents = 1200.0 * (pitch_of(slice, wav.rate) / expected).log2();
        assert!(
            cents.abs() < 1.0,
            "slice {semitones} is {cents:.2} cents off"
        );
        let middle = &slice[slice.len() / 4..slice.len() / 2];
        let peak = middle.iter().fold(0f64, |max, v| max.max(v.abs()));
        assert!(
            (peak - 0.5).abs() < 0.01,
            "slice {semitones} peaks at {peak}"
        );
    }
    // Halfway between, the lower note is used: 12 semitones up, half as long.
    assert_eq!(wav.slice(36).len(), 11_025);
}

#[test]
fn notes_of_different_formats_become_the_best_of_them() {
    let library = LibraryFixture::empty()
        .wav_frames(&pluck("C1"), WavFormat::MONO_16, 441)
        .wav_frames(&pluck("C2"), WavFormat::STEREO_24, 480)
        .wav_frames(&pluck("C3"), WavFormat::MONO_16, 441);
    let s = setup(library);

    s.uploaded(s.kit(&[pluck("C3")]));

    let wav = s.joined_wav();
    assert_eq!((wav.channels, wav.rate, wav.bits), (2, 48_000, 24));
    let (mono, stereo) = (wav.slice(12), wav.slice(24));
    assert_eq!((mono.len(), stereo.len()), (960, 960));
    assert!(mono.as_chunks::<2>().0.iter().all(|[l, r]| l == r));
}

#[test]
fn a_chosen_version_is_the_one_joined() {
    let sixteen = pluck("C3").replace("Synth Pack", "Synth Pack - 16bit");
    let library = ["C2", "C3", "C4"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav_frames(&pluck(note), MONO_24, 100)
        })
        .wav_frames(&sixteen, WavFormat::MONO_16, 70);
    let s = setup(library);
    s.core.choose_version(&pluck("C3"), &sixteen).unwrap();

    s.uploaded(s.kit(&[pluck("C3")]));

    let wav = s.joined_wav();
    assert_eq!(wav.slice(24).len(), 100);
    assert_eq!(wav.slice(36).len(), 70);
}

#[test]
fn checking_or_adding_any_note_takes_the_multisample_whole() {
    let s = plucks(&["C1", "C2", "C3", "C4", "F#6"]);
    let kit = s.kit(&[pluck("F#6"), pluck("C1")]);
    let by_search = LibraryQuery {
        search: "f#6".into(),
        ..LibraryQuery::default()
    };

    assert_eq!(s.members(kit), [pluck("C3")]);
    assert_eq!(s.core.list_crates().unwrap()[0].sample_count, 1);
    s.core.check_samples(&[pluck("C1")]).unwrap();
    assert_eq!(s.core.checked_samples().unwrap(), [pluck("C3")]);
    assert_eq!(s.core.uncheck_matching(&by_search).unwrap(), 1);
    assert_eq!(s.core.check_matching(&by_search).unwrap(), 1);
    assert_eq!(s.core.checked_samples().unwrap(), [pluck("C3")]);
    s.core.uncheck_samples(&[pluck("C4")]).unwrap();
    assert_eq!(s.core.check_summary().unwrap().count, 0);
    s.core.remove_from_crate(kit, &[pluck("C2")]).unwrap();
    assert_eq!(s.members(kit), [""; 0]);
}

#[test]
fn tagging_the_checked_samples_tags_every_note() {
    let s = plucks(&["C1", "C2", "C3"]);
    s.core.check_samples(&[pluck("C1")]).unwrap();

    assert_eq!(s.core.add_user_tag("dark", &TagTarget::Checked).unwrap(), 3);
}

#[test]
fn an_imported_note_brings_the_multisample_whole() {
    let s = plucks(&["C1", "C2", "C3"]);
    let import = format!(
        r#"{{"crates": [{{"name": "Kit", "samples": [{{"path": "{}"}}, {{"path": "{}"}}]}}]}}"#,
        pluck("C1"),
        pluck("C2")
    );

    assert_eq!(s.core.import(&import).unwrap().crate_samples_added, 1);

    let kit = s.core.list_crates().unwrap()[0].id;
    assert_eq!(s.members(kit), [pluck("C3")]);
}

#[test]
fn a_second_upload_skips_it_and_a_missing_file_is_built_again_at_its_path() {
    let s = plucks(&["C1", "C2", "C3"]);
    let kit = s.kit(&[pluck("C3")]);
    s.uploaded(kit);
    let file = s.card.root().join(&JOINED[1..]);
    let first = fs::read(&file).unwrap();

    let again = s.core.upload(kit).unwrap();
    assert_eq!((again.added.len(), again.skipped), (0, vec![pluck("C3")]));
    assert_eq!(s.core.samples_on_card().unwrap(), [pluck("C3")]);

    fs::remove_file(&file).unwrap();
    assert_eq!(s.uploaded(kit), [(JOINED.to_string(), true)]);
    assert_eq!(fs::read(&file).unwrap(), first);
}

#[test]
fn an_unreadable_note_fails_that_multisample_alone() {
    let library = ["C1", "C2", "C3"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav(&pluck(note), WavFormat::MONO_16)
        })
        .wav(&format!("{SET}/Zap.wav"), WavFormat::MONO_16);
    let s = setup(library);
    let kit = s.kit(&[pluck("C3"), format!("{SET}/Zap.wav")]);
    fs::write(s.library.root().join(pluck("C2")), b"damaged").unwrap();

    let summary = s.core.upload(kit).unwrap();

    assert_eq!(summary.added.len(), 1);
    assert_eq!(summary.failed.len(), 1);
    assert!(summary.failed[0].reason.contains("Pluck C2.wav"));
    assert_eq!(s.card_files().len(), 1);
}

fn only(id: &str) -> RowSelection {
    support::only(id)
}

#[test]
fn a_sound_type_that_is_not_joined_splits_it_into_its_cs_and_back() {
    let s = plucks(&["C1", "C2", "D3", "C4"]);
    let kit = s.kit(&[pluck("C1")]);
    s.core.check_samples(&[pluck("C1")]).unwrap();
    assert_eq!(s.members(kit), [pluck("D3")]);

    s.core
        .set_sound_type(&only(&pluck("C1")), Some(SoundType::Tom))
        .unwrap();
    let cs = [pluck("C1"), pluck("C2"), pluck("C4")];
    assert_eq!(s.members(kit), cs);
    assert_eq!(s.core.checked_samples().unwrap(), cs);

    s.core
        .set_sound_type(&only(&pluck("C1")), Some(SoundType::Keys))
        .unwrap();
    assert_eq!(s.members(kit), [pluck("D3")]);
    assert_eq!(s.core.checked_samples().unwrap(), [pluck("D3")]);
}

#[test]
fn a_single_note_on_the_card_does_not_count_as_the_multisample() {
    let s = plucks(&["C1", "C2", "C3"]);
    let set_type = |t| s.core.set_sound_type(&only(&pluck("C1")), Some(t)).unwrap();
    set_type(SoundType::Tom);
    let kit = s.kit(&[pluck("C3")]);
    let single = "/LIB/Kit/TOM/SynthP Pluck C3.wav";
    assert_eq!(s.uploaded(kit), [(single.to_string(), false)]);

    set_type(SoundType::Synth);

    assert_eq!(s.core.samples_on_card().unwrap(), [""; 0]);
    assert_eq!(s.core.crate_samples_on_card(kit).unwrap(), [""; 0]);
    assert_eq!(s.uploaded(kit), [(JOINED.to_string(), true)]);
    let left: Vec<_> = s
        .card_files()
        .into_iter()
        .map(|f| (f.card_path, f.state, f.left_crate))
        .collect();
    let present = CardFileState::Present;
    assert_eq!(
        left,
        [
            (single.to_string(), present, true),
            (JOINED.to_string(), present, false)
        ]
    );
}

#[test]
fn a_joined_file_whose_notes_left_the_library_is_still_in_its_crate() {
    let s = plucks(&["C1", "C2", "C3"]);
    let kit = s.kit(&[pluck("C3")]);
    s.uploaded(kit);
    fs::remove_dir_all(s.library.root().join(SET)).unwrap();

    s.core.rescan().unwrap();

    assert!(!s.card_files()[0].left_crate);
}

#[test]
fn a_backup_and_a_catalog_from_before_joining_get_whole_multisamples() {
    let s = plucks(&["C1", "C2", "C3"]);
    s.kit(&[pluck("C3")]);
    let now = LocalTime::parse("2026-12-28 12:00:00").unwrap();
    let backup = s.core.back_up_now(&now).unwrap();
    let cs = [pluck("C1"), pluck("C2"), pluck("C3")];
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&backup).unwrap()).unwrap();
    old["choices"]["crates"][0]["samples"] = serde_json::json!(cs);
    old["choices"]["checks"] = serde_json::json!(cs);
    fs::write(&backup, old.to_string()).unwrap();

    s.core.restore(&backup, &now).unwrap();
    assert_eq!(s.core.checked_samples().unwrap(), [pluck("C3")]);
    let restored = s.core.list_crates().unwrap()[0].id;
    assert_eq!(s.members(restored), [pluck("C3")]);

    let Setup {
        library: _library,
        card,
        data,
        core,
    } = s;
    drop(core);
    let db = rusqlite::Connection::open(data.path().join("catalog.sqlite")).unwrap();
    db.execute_batch(
        "DROP INDEX multisample_notes_by_stand_in;
         ALTER TABLE multisample_notes DROP COLUMN stand_in_id;",
    )
    .unwrap();
    for id in &cs {
        db.execute("INSERT OR IGNORE INTO checks (sample_id) VALUES (?1)", [id])
            .unwrap();
    }
    drop(db);
    let core = open(&card, &data);
    assert_eq!(core.checked_samples().unwrap(), [pluck("C3")]);
}
