mod support;

use sample_library_core::{Core, SampleRow};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// (id, Pack) of every listed Sample.
fn packs(rows: &[SampleRow]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|r| (r.id.as_str(), r.pack.as_str()))
        .collect()
}

#[test]
fn each_sample_belongs_to_the_folder_two_levels_below_the_library_root() {
    let library = LibraryFixture::empty()
        .wav(
            "Vendor/808 From Mars/WAV/Kicks/Deep/Kick 01.wav",
            WavFormat::MONO_16,
        )
        .wav("Vendor/SID From Mars/Lead 01.wav", WavFormat::MONO_16)
        .wav("Other Vendor/Tape Pack/Hiss.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert_eq!(
        packs(&core.list_samples().unwrap()),
        vec![
            ("Other Vendor/Tape Pack/Hiss.wav", "Tape Pack"),
            (
                "Vendor/808 From Mars/WAV/Kicks/Deep/Kick 01.wav",
                "808 From Mars"
            ),
            ("Vendor/SID From Mars/Lead 01.wav", "SID From Mars"),
        ]
    );
}

/// (id, Version count) of every listed Sample.
fn version_counts(rows: &[SampleRow]) -> Vec<(&str, usize)> {
    rows.iter()
        .map(|r| (r.id.as_str(), r.version_count))
        .collect()
}

#[test]
fn files_at_the_same_relative_path_in_a_16bit_sibling_pack_are_versions_of_one_sample() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Essential/Drums/BD 01.wav", WavFormat::STEREO_24)
        .wav(
            "Vendor/Essential - 16bit/Drums/BD 01.wav",
            WavFormat::MONO_16,
        )
        .wav("Vendor/Essential/Drums/SD 01.wav", WavFormat::STEREO_24)
        .wav(
            "Vendor/Essential - 16bit/Drums/Only In 16bit.wav",
            WavFormat::MONO_16,
        );
    let (_data, core) = scanned(&library);

    let rows = core.list_samples().unwrap();

    assert_eq!(
        version_counts(&rows),
        vec![
            ("Vendor/Essential/Drums/BD 01.wav", 2),
            ("Vendor/Essential/Drums/Only In 16bit.wav", 1),
            ("Vendor/Essential/Drums/SD 01.wav", 1),
        ]
    );
    assert!(rows.iter().all(|r| r.pack == "Essential"));
    assert_eq!(
        core.get_sample_detail("Vendor/Essential/Drums/BD 01.wav")
            .unwrap()
            .versions
            .iter()
            .map(|v| v.path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Vendor/Essential/Drums/BD 01.wav",
            "Vendor/Essential - 16bit/Drums/BD 01.wav",
        ]
    );
}

#[test]
fn a_legacy_pack_is_a_separate_pack_whose_samples_are_not_merged() {
    let library = LibraryFixture::empty()
        .wav("Vendor/808/WAV/Kick 01.wav", WavFormat::STEREO_24)
        .wav("Vendor/808 - Legacy/WAV/Kick 01.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    let rows = core.list_samples().unwrap();

    assert_eq!(
        packs(&rows),
        vec![
            ("Vendor/808 - Legacy/WAV/Kick 01.wav", "808 - Legacy"),
            ("Vendor/808/WAV/Kick 01.wav", "808"),
        ]
    );
    assert!(rows.iter().all(|r| r.version_count == 1));
}

#[test]
fn only_bit_depth_suffixes_make_a_sibling_pack_hold_versions() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Toolkit/Kick.wav", WavFormat::STEREO_24)
        .wav(
            "Vendor/Toolkit - Samples From Mars/Kick.wav",
            WavFormat::MONO_16,
        )
        .wav("Vendor/Toolkit - 24-bit/Kick.wav", WavFormat::STEREO_24)
        .wav("Vendor/Toolkit - 8 Bit/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert_eq!(
        version_counts(&core.list_samples().unwrap()),
        vec![
            ("Vendor/Toolkit - Samples From Mars/Kick.wav", 1),
            ("Vendor/Toolkit/Kick.wav", 3),
        ]
    );
}

const MONO_16_48K: WavFormat = WavFormat {
    bits: 16,
    channels: 1,
    sample_rate: 48_000,
};
const MONO_24_44K: WavFormat = WavFormat {
    bits: 24,
    channels: 1,
    sample_rate: 44_100,
};

/// (id, chosen Version's path) of every listed Sample.
fn chosen(rows: &[SampleRow]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|r| (r.id.as_str(), r.path.as_str()))
        .collect()
}

#[test]
fn the_default_version_has_the_highest_bit_depth_then_sample_rate_then_file_size() {
    let library = LibraryFixture::empty()
        // Bit depth beats sample rate.
        .wav("V/P/Bits.wav", MONO_16_48K)
        .wav("V/P - 24bit/Bits.wav", MONO_24_44K)
        // Same bit depth: sample rate decides.
        .wav("V/P/Rate.wav", WavFormat::MONO_16)
        .wav("V/P - 16bit/Rate.wav", MONO_16_48K)
        // Same format: the larger file wins.
        .wav_frames("V/P/Size.wav", WavFormat::MONO_16, 10)
        .wav_frames("V/P - 16bit/Size.wav", WavFormat::MONO_16, 20);
    let (_data, core) = scanned(&library);

    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![
            ("V/P/Bits.wav", "V/P - 24bit/Bits.wav"),
            ("V/P/Rate.wav", "V/P - 16bit/Rate.wav"),
            ("V/P/Size.wav", "V/P - 16bit/Size.wav"),
        ]
    );
    let detail = core.get_sample_detail("V/P/Bits.wav").unwrap();
    assert_eq!(detail.path, "V/P - 24bit/Bits.wav");
    assert_eq!(detail.audio.unwrap().bits_per_sample, 24);
    assert_eq!(
        detail
            .versions
            .iter()
            .map(|v| (v.path.as_str(), v.chosen))
            .collect::<Vec<_>>(),
        vec![("V/P - 24bit/Bits.wav", true), ("V/P/Bits.wav", false)]
    );
}

#[test]
fn previewing_a_sample_plays_its_chosen_version() {
    let library = LibraryFixture::empty()
        .wav("V/P/Kick.wav", WavFormat::MONO_16)
        .wav("V/P - 24bit/Kick.wav", MONO_24_44K);
    let (_data, core) = scanned(&library);

    // The preview is a cached copy, so compare contents, not paths.
    assert_eq!(
        std::fs::read(core.preview_file("V/P/Kick.wav").unwrap()).unwrap(),
        std::fs::read(library.root().join("V/P - 24bit").join("Kick.wav")).unwrap()
    );
}

#[test]
fn a_chosen_version_persists_across_rescans_and_restarts() {
    let library = LibraryFixture::empty()
        .wav("V/P/Kick.wav", WavFormat::STEREO_24)
        .wav("V/P - 16bit/Kick.wav", WavFormat::MONO_16)
        .wav("V/P/Snare.wav", WavFormat::STEREO_24)
        .wav("V/P - 16bit/Snare.wav", WavFormat::MONO_16);
    let data_dir = tempfile::tempdir().unwrap();
    {
        let core = Core::open(data_dir.path()).unwrap();
        core.set_library_root(library.root()).unwrap();
        core.rescan().unwrap();

        core.choose_version("V/P/Kick.wav", "V/P - 16bit/Kick.wav")
            .unwrap();
        core.rescan().unwrap();
    }

    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![
            ("V/P/Kick.wav", "V/P - 16bit/Kick.wav"),
            ("V/P/Snare.wav", "V/P/Snare.wav"),
        ]
    );
    // The preview is a cached copy, so compare contents, not paths.
    assert_eq!(
        std::fs::read(core.preview_file("V/P/Kick.wav").unwrap()).unwrap(),
        std::fs::read(library.root().join("V/P - 16bit").join("Kick.wav")).unwrap()
    );
    assert!(
        core.get_sample_detail("V/P/Kick.wav").unwrap().versions[1].chosen,
        "the 16-bit Version is marked chosen in the picker"
    );
}

#[test]
fn choosing_a_file_that_is_not_a_version_of_the_sample_is_refused() {
    let library = LibraryFixture::empty()
        .wav("V/P/Kick.wav", WavFormat::STEREO_24)
        .wav("V/P - 16bit/Kick.wav", WavFormat::MONO_16)
        .wav("V/P/Snare.wav", WavFormat::STEREO_24);
    let (_data, core) = scanned(&library);

    assert!(matches!(
        core.choose_version("V/P/Kick.wav", "V/P/Snare.wav"),
        Err(sample_library_core::Error::UnknownVersion { .. })
    ));
    assert!(matches!(
        core.choose_version("V/P/Hat.wav", "V/P/Hat.wav"),
        Err(sample_library_core::Error::UnknownSample(_))
    ));
    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![
            ("V/P/Kick.wav", "V/P/Kick.wav"),
            ("V/P/Snare.wav", "V/P/Snare.wav")
        ]
    );
}

#[test]
fn when_the_chosen_version_disappears_the_default_is_used_again() {
    let library = LibraryFixture::empty()
        .wav("V/P/Kick.wav", WavFormat::STEREO_24)
        .wav("V/P - 16bit/Kick.wav", WavFormat::MONO_16)
        .wav("V/P - 16bit/Other.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    core.choose_version("V/P/Kick.wav", "V/P - 16bit/Kick.wav")
        .unwrap();

    std::fs::remove_file(library.root().join("V/P - 16bit/Kick.wav")).unwrap();
    core.rescan().unwrap();

    assert_eq!(
        chosen(&core.list_samples().unwrap()),
        vec![
            ("V/P/Kick.wav", "V/P/Kick.wav"),
            ("V/P/Other.wav", "V/P - 16bit/Other.wav")
        ]
    );
}

#[test]
fn a_folder_marked_as_a_pack_takes_its_samples_on_the_next_rescan() {
    let library = LibraryFixture::empty()
        // A Pack placed directly in the Library Root.
        .wav("Loose Pack/WAV/Kick.wav", WavFormat::MONO_16)
        // A Pack one level deeper than usual, inside a bundle folder.
        .wav("Vendor/Bundle/Pack A/Hats/CH.wav", WavFormat::MONO_16)
        .wav("Vendor/Bundle/Pack B/Snare.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    core.mark_pack(&library.root().join("Loose Pack")).unwrap();
    core.mark_pack(std::path::Path::new("Vendor/Bundle/Pack A"))
        .unwrap();

    // Nothing moves until the next Rescan.
    assert_eq!(
        packs(&core.list_samples().unwrap()),
        vec![
            ("Loose Pack/WAV/Kick.wav", "WAV"),
            ("Vendor/Bundle/Pack A/Hats/CH.wav", "Bundle"),
            ("Vendor/Bundle/Pack B/Snare.wav", "Bundle"),
        ]
    );
    assert_eq!(
        core.get_settings().unwrap().pack_folders,
        vec!["Loose Pack", "Vendor/Bundle/Pack A"]
    );

    core.rescan().unwrap();

    assert_eq!(
        packs(&core.list_samples().unwrap()),
        vec![
            ("Loose Pack/WAV/Kick.wav", "Loose Pack"),
            ("Vendor/Bundle/Pack A/Hats/CH.wav", "Pack A"),
            ("Vendor/Bundle/Pack B/Snare.wav", "Bundle"),
        ]
    );
}

#[test]
fn unmarking_a_pack_folder_restores_the_default_pack_on_the_next_rescan() {
    let library = LibraryFixture::empty().wav("Loose Pack/WAV/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    core.mark_pack(std::path::Path::new("Loose Pack")).unwrap();
    core.rescan().unwrap();

    core.unmark_pack(std::path::Path::new("Loose Pack"))
        .unwrap();
    core.rescan().unwrap();

    assert_eq!(
        core.get_settings().unwrap().pack_folders,
        Vec::<String>::new()
    );
    assert_eq!(
        packs(&core.list_samples().unwrap()),
        vec![("Loose Pack/WAV/Kick.wav", "WAV")]
    );
}

#[test]
fn marked_sibling_packs_with_a_format_suffix_hold_versions() {
    let library = LibraryFixture::empty()
        .wav("Bundle/Pack/Kick.wav", WavFormat::STEREO_24)
        .wav("Bundle/Pack - 16bit/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    core.mark_pack(std::path::Path::new("Bundle/Pack")).unwrap();
    core.mark_pack(std::path::Path::new("Bundle/Pack - 16bit"))
        .unwrap();
    core.rescan().unwrap();

    let rows = core.list_samples().unwrap();
    assert_eq!(packs(&rows), vec![("Bundle/Pack/Kick.wav", "Pack")]);
    assert_eq!(rows[0].version_count, 2);
}

#[test]
fn daw_copy_folders_inside_a_marked_pack_are_skipped() {
    let library = LibraryFixture::empty()
        .wav("Loose Pack/Kick.wav", WavFormat::MONO_16)
        .wav("Loose Pack/Maschine/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    core.mark_pack(std::path::Path::new("Loose Pack")).unwrap();
    core.rescan().unwrap();

    assert_eq!(
        packs(&core.list_samples().unwrap()),
        vec![("Loose Pack/Kick.wav", "Loose Pack")]
    );
}

#[test]
fn marking_a_folder_outside_the_library_root_is_refused() {
    let library = LibraryFixture::empty().wav("V/P/Kick.wav", WavFormat::MONO_16);
    let elsewhere = tempfile::tempdir().unwrap();
    let (_data, core) = scanned(&library);

    assert!(matches!(
        core.mark_pack(elsewhere.path()),
        Err(sample_library_core::Error::OutsideLibraryRoot(_))
    ));
    assert!(matches!(
        core.mark_pack(std::path::Path::new("../V")),
        Err(sample_library_core::Error::OutsideLibraryRoot(_))
    ));
    assert!(matches!(
        core.mark_pack(library.root()),
        Err(sample_library_core::Error::OutsideLibraryRoot(_))
    ));
    assert_eq!(
        core.get_settings().unwrap().pack_folders,
        Vec::<String>::new()
    );
}

#[test]
fn the_typical_library_lists_each_sound_once_with_its_pack_and_versions() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    let rows = core.list_samples().unwrap();

    assert_eq!(
        rows.iter()
            .map(|r| (
                r.id.as_str(),
                r.pack.as_str(),
                r.version_count,
                r.path.as_str()
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav",
                "808 From Mars - Legacy",
                1,
                "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav"
            ),
            (
                "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV",
                "808 From Mars",
                2,
                // Both Versions are 16-bit 44.1 kHz and the same size: the
                // Pack without a format suffix wins the tie.
                "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV"
            ),
            (
                "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
                "808 From Mars",
                2,
                "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav"
            ),
            (
                "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav",
                "808 From Mars",
                1,
                "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav"
            ),
            (
                "Vendor/SID From Mars/WAV/Leads/Lead 01.wav",
                "SID From Mars",
                1,
                "Vendor/SID From Mars/WAV/Leads/Lead 01.wav"
            ),
        ]
    );
}

fn ids(core: &Core) -> Vec<String> {
    core.list_samples()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect()
}

#[test]
fn sample_identity_is_stable_across_rescans() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let before = ids(&core);

    core.rescan().unwrap();
    assert_eq!(ids(&core), before, "an unchanged Library keeps every id");

    // A Version arriving or leaving doesn't change which Sample it belongs to:
    // a Sample known only from the "- 16bit" Pack keeps its id when the full-
    // quality file appears, and the other way round.
    let library = library
        .wav(
            "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 02.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Vendor/808 From Mars - 16bit/WAV/Toms/Tom 01.wav",
            WavFormat::MONO_16,
        )
        .wav("Vendor/New Pack/WAV/Clap.wav", WavFormat::MONO_16);
    core.rescan().unwrap();
    let with_tom = ids(&core);
    assert!(before.iter().all(|id| with_tom.contains(id)));
    assert!(with_tom.contains(&"Vendor/808 From Mars/WAV/Toms/Tom 01.wav".to_string()));

    let _library = library.wav(
        "Vendor/808 From Mars/WAV/Toms/Tom 01.wav",
        WavFormat::STEREO_24,
    );
    core.rescan().unwrap();
    assert_eq!(ids(&core), with_tom);
}

#[test]
fn marking_packs_and_choosing_versions_leave_the_library_root_byte_identical() {
    let library = LibraryFixture::typical();
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);

    core.mark_pack(std::path::Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();
    core.choose_version(
        "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav",
        "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav",
    )
    .unwrap();
    core.rescan().unwrap();
    for row in core.list_samples().unwrap() {
        core.get_sample_detail(&row.id).unwrap();
    }

    assert_eq!(support::tree_hash(library.root()), before);
}
