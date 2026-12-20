//! Incremental Rescan: unchanged files are not read again, removed files drop
//! out, progress is reported, and the skip list is editable.
mod support;

use sample_library_core::{Core, SampleRow, ScanProgress};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn ids(rows: &[SampleRow]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

#[test]
fn rescan_after_adding_a_pack_reads_only_the_new_files() {
    let library = LibraryFixture::empty()
        .wav("V/Old/Kick.wav", WavFormat::STEREO_24)
        .wav("V/Old - 16bit/Kick.wav", WavFormat::MONO_16)
        .wav("V/Old/Snare.wav", WavFormat::MONO_16);
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    // The first scan reads the headers of both Versions of the Kick, to rank them.
    assert_eq!(core.rescan().unwrap().headers_read, 2);

    let library = library
        .wav("V/New/Hat.wav", WavFormat::STEREO_24)
        .wav("V/New - 16bit/Hat.wav", WavFormat::MONO_16);
    let summary = core.rescan().unwrap();

    assert_eq!(summary.samples_found, 3);
    assert_eq!(summary.headers_read, 2, "only the new Pack's Versions");
    assert_eq!(
        ids(&core.list_samples().unwrap()),
        vec!["V/New/Hat.wav", "V/Old/Kick.wav", "V/Old/Snare.wav"]
    );
    // Nothing changed, so nothing is read.
    assert_eq!(core.rescan().unwrap().headers_read, 0);
    drop(library);
}

/// The default (best) Version's path of every listed Sample.
fn chosen(rows: &[SampleRow]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|r| (r.id.as_str(), r.path.as_str()))
        .collect()
}

#[test]
fn rescan_does_not_read_again_a_file_whose_size_and_time_are_unchanged() {
    // Two Versions of equal size: the 24-bit one ranks first.
    let library = LibraryFixture::empty()
        .wav_frames("V/P/Kick.wav", WavFormat::STEREO_24, 8)
        .wav_frames("V/P - 16bit/Kick.wav", WavFormat::MONO_16, 24);
    let (_data, core) = scanned(&library);
    let sixteen = library.root().join("V/P - 16bit/Kick.wav");
    // Same size, but now 32-bit: it would rank first if its header were read.
    let thirty_two = support::wav_bytes(
        WavFormat {
            bits: 32,
            channels: 1,
            sample_rate: 44_100,
        },
        12,
    );
    assert_eq!(
        thirty_two.len() as u64,
        std::fs::metadata(&sixteen).unwrap().len()
    );

    support::overwrite_keeping_modified_time(&sixteen, &thirty_two);
    assert_eq!(core.rescan().unwrap().headers_read, 0);
    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![("V/P/Kick.wav", "V/P/Kick.wav")],
        "the header remembered from the first scan is used"
    );

    // Once the file's time changes too, it is read again.
    std::fs::write(&sixteen, &thirty_two).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&sixteen)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert_eq!(core.rescan().unwrap().headers_read, 1);
    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![("V/P/Kick.wav", "V/P - 16bit/Kick.wav")]
    );
}

#[test]
fn rescan_after_deleting_files_removes_their_samples() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    std::fs::remove_dir_all(library.root().join("Vendor/SID From Mars")).unwrap();
    std::fs::remove_file(
        library
            .root()
            .join("Vendor/808 From Mars/WAV/Kicks/Kick 02.wav"),
    )
    .unwrap();
    core.rescan().unwrap();

    assert_eq!(
        ids(&core.list_samples().unwrap()),
        vec![
            "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav",
            "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV",
            "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
        ]
    );
    assert!(matches!(
        core.get_sample_detail("Vendor/SID From Mars/WAV/Leads/Lead 01.wav"),
        Err(sample_library_core::Error::UnknownSample(_))
    ));
}

#[test]
fn removing_the_16bit_version_keeps_the_sample_with_its_remaining_version() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    std::fs::remove_dir_all(library.root().join("Vendor/808 From Mars - 16bit")).unwrap();
    core.rescan().unwrap();

    let rows = core.list_samples().unwrap();
    let kick = rows
        .iter()
        .find(|r| r.id == "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav")
        .expect("the Sample is still listed");
    assert_eq!(kick.version_count, 1);
    assert_eq!(kick.path, "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav");
    let detail = core.get_sample_detail(&kick.id).unwrap();
    assert_eq!(detail.versions.len(), 1);
}

#[test]
fn a_chosen_version_comes_back_when_a_sample_that_disappeared_returns() {
    let library = LibraryFixture::empty()
        .wav("V/P/Kick.wav", WavFormat::STEREO_24)
        .wav("V/P - 16bit/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    core.choose_version("V/P/Kick.wav", "V/P - 16bit/Kick.wav")
        .unwrap();

    // The share is reorganised for a while: both Packs are moved away...
    let away = tempfile::tempdir().unwrap();
    for pack in ["P", "P - 16bit"] {
        std::fs::rename(library.root().join("V").join(pack), away.path().join(pack)).unwrap();
    }
    core.rescan().unwrap();
    assert!(core.list_samples().unwrap().is_empty());

    // ...and put back.
    for pack in ["P", "P - 16bit"] {
        std::fs::rename(away.path().join(pack), library.root().join("V").join(pack)).unwrap();
    }
    core.rescan().unwrap();
    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![("V/P/Kick.wav", "V/P - 16bit/Kick.wav")]
    );
}

#[test]
fn rescan_reports_progress_through_finding_reading_and_saving() {
    let library = LibraryFixture::typical();
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();

    let mut events = Vec::new();
    let summary = core.rescan_with_progress(|p| events.push(p)).unwrap();

    // typical() has 7 WAVs outside skipped folders, 5 Samples, and two
    // Samples with a 16-bit Version whose headers are read to rank them.
    assert!(events.iter().any(|p| matches!(
        p,
        ScanProgress::Finding {
            folders_searched: 1..,
            wavs_found: 7
        }
    )));
    assert!(events.contains(&ScanProgress::Reading {
        headers_read: 4,
        headers_to_read: 4
    }));
    assert_eq!(
        events.last(),
        Some(&ScanProgress::Saving { samples_found: 5 })
    );
    assert_eq!(summary.samples_found, 5);
}

#[test]
fn the_skip_list_defaults_to_daw_copy_folders() {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(
        core.get_settings().unwrap().skip_list,
        vec![
            "Maschine",
            "MPC*",
            "Ableton*",
            "Kontakt",
            "Battery",
            "Logic EXS",
            "Reason*",
            "FL Studio",
            "SFZ"
        ]
    );
}

#[test]
fn an_edited_skip_list_applies_on_the_next_rescan_and_persists() {
    let library = LibraryFixture::empty()
        .wav("V/P/WAV/Kick.wav", WavFormat::MONO_16)
        .wav("V/P/Maschine/Kick.wav", WavFormat::MONO_16)
        .wav("V/P/Stems/Bass.wav", WavFormat::MONO_16)
        .wav("V/P/Stem Bounces/Bass.wav", WavFormat::MONO_16);
    let data_dir = tempfile::tempdir().unwrap();
    {
        let core = Core::open(data_dir.path()).unwrap();
        core.set_library_root(library.root()).unwrap();
        core.rescan().unwrap();
        assert_eq!(
            ids(&core.list_samples().unwrap()),
            vec![
                "V/P/Stem Bounces/Bass.wav",
                "V/P/Stems/Bass.wav",
                "V/P/WAV/Kick.wav"
            ]
        );

        // Blank and repeated entries are dropped; the rest are trimmed.
        core.set_skip_list(&[" stem* ".into(), "".into(), "STEM*".into()])
            .unwrap();
        assert_eq!(core.get_settings().unwrap().skip_list, vec!["stem*"]);
        // Nothing moves until the next Rescan.
        assert_eq!(core.list_samples().unwrap().len(), 3);
    }

    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(core.get_settings().unwrap().skip_list, vec!["stem*"]);
    core.rescan().unwrap();
    assert_eq!(
        ids(&core.list_samples().unwrap()),
        vec!["V/P/Maschine/Kick.wav", "V/P/WAV/Kick.wav"]
    );
}

#[test]
fn an_empty_skip_list_skips_nothing() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    core.set_skip_list(&[]).unwrap();
    assert!(core.get_settings().unwrap().skip_list.is_empty());

    core.rescan().unwrap();

    let ids: Vec<String> = core
        .list_samples()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(ids.contains(&"Vendor/808 From Mars/Maschine/Kick 01.wav".to_string()));
    assert!(ids.contains(&"Vendor/808 From Mars/MPC Expansion/Kick 01.wav".to_string()));
}

#[test]
fn rescanning_leaves_the_library_root_byte_identical() {
    let library = LibraryFixture::typical();
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);
    core.set_skip_list(&["Kontakt".into()]).unwrap();
    core.rescan().unwrap();
    core.rescan().unwrap();
    assert_eq!(support::tree_hash(library.root()), before);
}

#[test]
fn a_rescan_that_finishes_after_the_library_root_changed_saves_nothing() {
    let old = LibraryFixture::empty().wav("V/P/Kick.wav", WavFormat::MONO_16);
    let new = LibraryFixture::empty().wav("V/Q/Snare.wav", WavFormat::MONO_16);
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(old.root()).unwrap();

    // The walk runs while the core stays usable; meanwhile the root changes.
    let job = core.start_rescan().unwrap();
    core.set_library_root(new.root()).unwrap();
    let finished = job.run(|_| {}).unwrap();

    assert!(matches!(
        core.finish_rescan(finished),
        Err(sample_library_core::Error::LibraryRootChanged)
    ));
    assert!(core.list_samples().unwrap().is_empty());
    core.rescan().unwrap();
    assert_eq!(ids(&core.list_samples().unwrap()), vec!["V/Q/Snare.wav"]);
}
