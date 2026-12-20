mod support;

use sample_library_core::{Core, Multisample};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// A Library holding only the given file names, all in one folder of one Pack.
fn folder_of(names: &[&str]) -> LibraryFixture {
    names.iter().fold(LibraryFixture::empty(), |lib, name| {
        lib.wav(
            &format!("Vendor/Synth Pack/WAV/Set/{name}"),
            WavFormat::MONO_16,
        )
    })
}

/// (name, notes in order) of every Multisample.
fn grouped(multisamples: &[Multisample]) -> Vec<(&str, Vec<&str>)> {
    multisamples
        .iter()
        .map(|m| {
            (
                m.name.as_str(),
                m.notes.iter().map(|n| n.note.as_str()).collect(),
            )
        })
        .collect()
}

#[test]
fn a_chromatic_note_set_in_one_folder_is_one_multisample() {
    let library = folder_of(&[
        "Pluck C3.wav",
        "Pluck C#3.wav",
        "Pluck D3.wav",
        "Pluck D#3.wav",
    ]);
    let (_data, core) = scanned(&library);

    let multisamples = core.list_multisamples().unwrap();

    assert_eq!(
        grouped(&multisamples),
        vec![("Pluck", vec!["C3", "C#3", "D3", "D#3"])]
    );
    let m = &multisamples[0];
    assert_eq!(m.id, "Vendor/Synth Pack/WAV/Set/Pluck");
    assert_eq!(m.pack, "Synth Pack");
    assert_eq!(
        m.notes[0].sample_id,
        "Vendor/Synth Pack/WAV/Set/Pluck C3.wav"
    );
}

#[test]
fn notes_with_numeric_prefixes_sharps_and_negative_octaves_are_listed_in_pitch_order() {
    // As real Packs name them: a MIDI-number prefix, so the files sort out of
    // pitch order by name ("10_…" before "1_…").
    let library = folder_of(&[
        "0_3Squares_ARP2600_C-2.wav",
        "1_3Squares_ARP2600_C#-2.wav",
        "10_3Squares_ARP2600_A#-2.wav",
        "12_3Squares_ARP2600_C-1.wav",
        "24_3Squares_ARP2600_C0.wav",
        "102_3Squares_ARP2600_F#6.wav",
        "120_3Squares_ARP2600_C8.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![(
            "3Squares_ARP2600",
            vec!["C-2", "C#-2", "A#-2", "C-1", "C0", "F#6", "C8"]
        )]
    );
}

#[test]
fn a_numeric_prefix_without_a_separator_and_flats_are_understood() {
    let library = folder_of(&[
        "0DeepPlanet_SH5_C-2.wav",
        "1DeepPlanet_SH5_Db-2.wav",
        "11DeepPlanet_SH5_B-2.wav",
        "2DeepPlanet_SH5_D-2.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![("DeepPlanet_SH5", vec!["C-2", "Db-2", "D-2", "B-2"])]
    );
}

#[test]
fn a_different_tag_after_each_note_does_not_split_the_set() {
    let library = folder_of(&[
        "0_Fisherman'sFriend_SH101_C-2-NBQM.wav",
        "1_Fisherman'sFriend_SH101_C#-2-U1UX.wav",
        "24_Fisherman'sFriend_SH101_C0-U005.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![("Fisherman'sFriend_SH101", vec!["C-2", "C#-2", "C0"])]
    );
}

#[test]
fn two_sets_sharing_a_base_name_but_not_a_tail_are_two_multisamples() {
    let library = folder_of(&[
        "0 Bell Air Kawaii C-2.wav",
        "0 Bell Air Kawaii C-2_0001.wav",
        "3 Bell Air Kawaii E-2.wav",
        "3 Bell Air Kawaii E-2_0001.wav",
        "10 Bell Air Kawaii C-1.wav",
        "10 Bell Air Kawaii C-1_0001.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![
            ("Bell Air Kawaii", vec!["C-2", "E-2", "C-1"]),
            ("Bell Air Kawaii 0001", vec!["C-2", "E-2", "C-1"]),
        ]
    );
}

#[test]
fn files_that_merely_share_a_prefix_are_not_grouped() {
    let library = folder_of(&[
        // Numbered, lettered and lower-case look-alikes of a note series.
        "Bass 01.wav",
        "Bass 02.wav",
        "Bass 03.wav",
        "Stab A.wav",
        "Stab B.wav",
        "Stab C.wav",
        "Misc-2.wav",
        "Misc-20.wav",
        "Misc-21.wav",
        "Chord Cmaj.wav",
        "Chord Cmin.wav",
        "Chord C7sus.wav",
        "Hit c1.wav",
        "Hit d1.wav",
        "Hit e1.wav",
        // Too few notes to be a set.
        "Riser A1.wav",
        "Riser B2.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(grouped(&core.list_multisamples().unwrap()), vec![]);
    assert_eq!(core.list_samples().unwrap().len(), 17);
}

#[test]
fn the_same_note_names_in_different_folders_are_different_multisamples() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Pack/WAV/A/Pad C3.wav", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/A/Pad D3.wav", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/A/Pad E3.wav", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/B/Pad C3.wav", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/B/Pad D3.wav", WavFormat::MONO_16)
        .wav("Vendor/Pack/WAV/B/Pad E3.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    let ids: Vec<String> = core
        .list_multisamples()
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, vec!["Vendor/Pack/WAV/A/Pad", "Vendor/Pack/WAV/B/Pad"]);
}

#[test]
fn each_note_stays_a_sample_that_can_be_auditioned() {
    let library = folder_of(&["Pluck C3.wav", "Pluck D3.wav", "Pluck E3.wav"]);
    let (_data, core) = scanned(&library);

    let multisample = &core.list_multisamples().unwrap()[0];
    let ids: Vec<String> = core
        .list_samples()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    for note in &multisample.notes {
        assert!(ids.contains(&note.sample_id));
        let file = core.preview_file(&note.sample_id).unwrap();
        assert!(file.is_file());
        assert_eq!(
            core.get_sample_detail(&note.sample_id).unwrap().id,
            note.sample_id
        );
    }
}

#[test]
fn notes_with_versions_in_a_16bit_sibling_pack_are_grouped_once() {
    let library = ["C3", "D3", "E3"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav(
                &format!("Vendor/Keys/Rhodes {note}.wav"),
                WavFormat::STEREO_24,
            )
            .wav(
                &format!("Vendor/Keys - 16bit/Rhodes {note}.wav"),
                WavFormat::MONO_16,
            )
        });
    let (_data, core) = scanned(&library);

    let multisamples = core.list_multisamples().unwrap();
    assert_eq!(
        grouped(&multisamples),
        vec![("Rhodes", vec!["C3", "D3", "E3"])]
    );
    assert_eq!(multisamples[0].id, "Vendor/Keys/Rhodes");
    assert_eq!(multisamples[0].pack, "Keys");
}

#[test]
fn a_rescan_regroups_the_notes_that_are_left() {
    let library = folder_of(&["Pluck C3.wav", "Pluck D3.wav", "Pluck E3.wav"]);
    let (_data, core) = scanned(&library);
    let note = library
        .root()
        .join("Vendor/Synth Pack/WAV/Set/Pluck E3.wav");
    std::fs::remove_file(note).unwrap();

    core.rescan().unwrap();

    assert_eq!(grouped(&core.list_multisamples().unwrap()), vec![]);
}

#[test]
fn a_new_library_root_drops_the_old_roots_multisamples() {
    let library = folder_of(&["Pluck C3.wav", "Pluck D3.wav", "Pluck E3.wav"]);
    let other = LibraryFixture::empty();
    let (_data, core) = scanned(&library);

    core.set_library_root(other.root()).unwrap();

    assert_eq!(grouped(&core.list_multisamples().unwrap()), vec![]);
}

#[test]
fn the_library_is_unchanged_by_grouping() {
    let library = folder_of(&["Pluck C3.wav", "Pluck D3.wav", "Pluck E3.wav"]);
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);
    core.list_multisamples().unwrap();
    assert_eq!(support::tree_hash(library.root()), before);
}

#[test]
fn the_typical_library_with_a_chromatic_set_lists_one_multisample() {
    let library = LibraryFixture::typical().with_multisample_sets();
    let (_data, core) = scanned(&library);

    let multisamples = core.list_multisamples().unwrap();

    assert_eq!(
        grouped(&multisamples),
        vec![(
            "Square_ARP",
            vec!["C-2", "C#-2", "C-1", "C0", "C3", "F#6", "G8"]
        )]
    );
    assert_eq!(
        multisamples[0].id,
        "Vendor/Synth From Mars/WAV/Instruments/Square/Square_ARP"
    );
    // The near-miss files are ordinary Samples beside it.
    let ids: Vec<String> = core
        .list_samples()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(ids
        .contains(&"Vendor/Synth From Mars/WAV/Instruments/Square/Square Lead A.wav".to_string()));
}

#[test]
fn several_takes_of_each_note_stay_in_one_multisample() {
    let library = folder_of(&[
        "100_HoldAndSampleMe_1_SH101_E6-8WN3.wav",
        "100_HoldAndSampleMe_1_SH101_E6-V3MU.wav",
        "101_HoldAndSampleMe_1_SH101_F6-FVSS.wav",
        "101_HoldAndSampleMe_1_SH101_F6-O4E6.wav",
        "102_HoldAndSampleMe_1_SH101_F#6-1NKO.wav",
        "102_HoldAndSampleMe_1_SH101_F#6-6I4G.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![(
            "HoldAndSampleMe_1_SH101",
            vec!["E6", "E6", "F6", "F6", "F#6", "F#6"]
        )]
    );
}

#[test]
fn a_set_with_a_mislabelled_repeated_note_beside_a_second_set_is_still_grouped() {
    // As in a real Pack: "108_…_C#7" should have been C7, so C#7 appears twice.
    let library = folder_of(&[
        "106_Boogie_ARP2600_A#6.wav",
        "107_Boogie_ARP2600_B6.wav",
        "108_Boogie_ARP2600_C#7.wav",
        "109_Boogie_ARP2600_C#7.wav",
        "106_Boogie_ARP2600_A#6_0001.wav",
        "107_Boogie_ARP2600_B6_0001.wav",
        "108_Boogie_ARP2600_C7_0001.wav",
    ]);
    let (_data, core) = scanned(&library);

    assert_eq!(
        grouped(&core.list_multisamples().unwrap()),
        vec![
            ("Boogie_ARP2600", vec!["A#6", "B6", "C#7", "C#7"]),
            ("Boogie_ARP2600 0001", vec!["A#6", "B6", "C7"]),
        ]
    );
}
