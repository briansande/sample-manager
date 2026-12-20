mod support;

use sample_library_core::{Core, SampleRow};
use support::{tree_hash, LibraryFixture, WavFormat};
use tempfile::TempDir;

fn core_with_root(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    (data_dir, core)
}

fn paths(rows: &[SampleRow]) -> Vec<&str> {
    rows.iter().map(|r| r.path.as_str()).collect()
}

#[test]
fn rescan_finds_wavs_regardless_of_extension_case() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Pack/WAV/Kick 01.wav", WavFormat::STEREO_24)
        .wav("Vendor/Pack/WAV/Hats/CH 01.WAV", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/Snare 01.Wav", WavFormat::MONO_16);
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();

    assert_eq!(
        core.list_samples().unwrap(),
        vec![
            SampleRow {
                name: "CH 01".into(),
                path: "Vendor/Pack/WAV/Hats/CH 01.WAV".into()
            },
            SampleRow {
                name: "Kick 01".into(),
                path: "Vendor/Pack/WAV/Kick 01.wav".into()
            },
            SampleRow {
                name: "Snare 01".into(),
                path: "Vendor/Pack/WAV/Snare 01.Wav".into()
            },
        ]
    );
}

#[test]
fn rescan_ignores_non_wav_files() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Pack/WAV/Kick 01.wav", WavFormat::MONO_16)
        .file("Vendor/Pack/AIFF/Kick 01.aif", b"FORM")
        .file("Vendor/Pack/AIFF/Kick 02.aiff", b"FORM")
        .file("Vendor/Pack/REX/Loop 01.rx2", b"rex")
        .file("Vendor/Pack/Pack.nki", b"kontakt instrument")
        .file("Vendor/Pack/Project.als", b"ableton project")
        .file("Vendor/Pack/README", b"no extension")
        .file("Vendor/Pack/Kick.wav.asd", b"ableton analysis");
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();

    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec!["Vendor/Pack/WAV/Kick 01.wav"]
    );
}

#[test]
fn rescan_skips_daw_copy_folders_case_insensitively() {
    let mut library =
        LibraryFixture::empty().wav("Vendor/Pack/WAV/Kick 01.wav", WavFormat::MONO_16);
    for folder in [
        "Maschine",
        "MPC",
        "MPC Expansion",
        "mpc1000",
        "Ableton",
        "Ableton Live Pack",
        "KONTAKT",
        "Battery",
        "Logic EXS",
        "Reason",
        "Reason ReFill",
        "FL Studio",
        "SFZ",
    ] {
        library = library.wav(
            &format!("Vendor/Pack/{folder}/Kick 01.wav"),
            WavFormat::MONO_16,
        );
    }
    // Case variants (in another Pack, since Windows paths are case-insensitive).
    library = library
        .wav("Vendor/Other Pack/maschine/Kick 01.wav", WavFormat::MONO_16)
        .wav(
            "Vendor/Other Pack/logic exs/Kick 01.wav",
            WavFormat::MONO_16,
        );
    // A skipped folder name anywhere in the path hides everything beneath it.
    library = library.wav(
        "Vendor/Pack/Maschine/Samples/Deep/Kick 02.wav",
        WavFormat::MONO_16,
    );
    // Names that only resemble skip-list entries are not skipped.
    library = library
        .wav(
            "Vendor/Pack/WAV/Batteryless/Kick 01.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Vendor/Pack/WAV/My Maschine Kit/Kick 01.wav",
            WavFormat::MONO_16,
        );
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();

    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec![
            "Vendor/Pack/WAV/Batteryless/Kick 01.wav",
            "Vendor/Pack/WAV/Kick 01.wav",
            "Vendor/Pack/WAV/My Maschine Kit/Kick 01.wav",
        ]
    );
}

#[test]
fn rescan_leaves_the_library_root_byte_identical() {
    let library = LibraryFixture::typical();
    let before = tree_hash(library.root());
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();
    core.list_samples().unwrap();

    assert_eq!(tree_hash(library.root()), before);
}

#[test]
fn rescan_of_a_typical_library_lists_only_its_samples() {
    let library = LibraryFixture::typical();
    let (_data, core) = core_with_root(&library);

    let summary = core.rescan().unwrap();

    assert_eq!(summary.samples_found, 4);
    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec![
            "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV",
            "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
            "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav",
            "Vendor/SID From Mars/WAV/Leads/Lead 01.wav",
        ]
    );
}

#[test]
fn rescan_without_a_library_root_is_refused() {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();

    assert!(matches!(
        core.rescan(),
        Err(sample_library_core::Error::NoLibraryRoot)
    ));
}

#[test]
fn changing_the_library_root_clears_samples_until_the_next_rescan() {
    let first = LibraryFixture::empty().wav("Vendor/Pack/Kick 01.wav", WavFormat::MONO_16);
    let second = LibraryFixture::empty().wav("Other/Pack/Snare 01.wav", WavFormat::MONO_16);
    let (_data, core) = core_with_root(&first);
    core.rescan().unwrap();

    core.set_library_root(second.root()).unwrap();
    assert_eq!(core.list_samples().unwrap(), vec![]);

    core.rescan().unwrap();
    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec!["Other/Pack/Snare 01.wav"]
    );
}

#[test]
fn setting_the_same_library_root_again_keeps_samples() {
    let library = LibraryFixture::empty().wav("Vendor/Pack/Kick 01.wav", WavFormat::MONO_16);
    let (_data, core) = core_with_root(&library);
    core.rescan().unwrap();

    core.set_library_root(library.root()).unwrap();

    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec!["Vendor/Pack/Kick 01.wav"]
    );
}

#[test]
fn rescan_of_an_unreachable_library_root_fails_and_keeps_existing_samples() {
    let library = LibraryFixture::empty().wav("Vendor/Pack/Kick 01.wav", WavFormat::MONO_16);
    let (_data, core) = core_with_root(&library);
    core.rescan().unwrap();
    let root = library.root().to_path_buf();
    drop(library); // the Library Root disappears, as an offline network share would

    assert!(!root.exists());
    assert!(core.rescan().is_err());
    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec!["Vendor/Pack/Kick 01.wav"]
    );
}

#[test]
fn rescan_never_skips_vendor_or_pack_folders_that_resemble_skip_list_names() {
    let library = LibraryFixture::empty()
        .wav(
            "Samples From Mars/MPC60 From Mars/WAV/Kick 01.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Samples From Mars/MPC60 From Mars/MPC1000 & MPC2500/Kick 01.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Reason Sounds/Battery Pack/WAV/Snare 01.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Reason Sounds/Battery Pack/Kontakt/Snare 01.wav",
            WavFormat::MONO_16,
        );
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();

    assert_eq!(
        paths(&core.list_samples().unwrap()),
        vec![
            "Reason Sounds/Battery Pack/WAV/Snare 01.wav",
            "Samples From Mars/MPC60 From Mars/WAV/Kick 01.wav",
        ]
    );
}

#[test]
fn rescan_finds_a_wav_whose_name_is_only_the_extension() {
    // Seen in a real Pack: a WAV shipped with its name lost, as just ".wav".
    let library = LibraryFixture::empty().wav("Vendor/Pack/WAV/Bass/.wav", WavFormat::MONO_16);
    let (_data, core) = core_with_root(&library);

    core.rescan().unwrap();

    assert_eq!(
        core.list_samples().unwrap(),
        vec![SampleRow {
            name: ".wav".into(),
            path: "Vendor/Pack/WAV/Bass/.wav".into()
        }]
    );
}
