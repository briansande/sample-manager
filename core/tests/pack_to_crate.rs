//! Adding a whole Pack-group to a new or existing Crate.
mod support;

use sample_library_core::{
    Core, CrateAddition, Error, LibraryQuery, PackSoundType, RowSelection, SoundType,
};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const DRUMS: &str = "Vendor/Drums";
const KICK: &str = "Vendor/Drums/WAV/Kicks/Kick 01.wav";
const SNARE: &str = "Vendor/Drums/WAV/Snares/Snare 01.wav";
const HAT: &str = "Vendor/Drums/WAV/Hats/Hat 01.wav";

/// A Pack of three hits and a Multisample, its "- 16bit" sibling with a second
/// Version of the Kick, and another Pack.
fn library() -> LibraryFixture {
    ["C0", "C1", "D2", "C3", "C5", "C6"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav(&pluck(note), WavFormat::MONO_16)
        })
        .wav(KICK, WavFormat::STEREO_24)
        .wav(
            "Vendor/Drums - 16bit/WAV/Kicks/Kick 01.wav",
            WavFormat::MONO_16,
        )
        .wav(SNARE, WavFormat::MONO_16)
        .wav(HAT, WavFormat::MONO_16)
        .wav(
            "Vendor/Other Pack/WAV/Kicks/Kick 01.wav",
            WavFormat::MONO_16,
        )
}

fn pluck(note: &str) -> String {
    format!("Vendor/Drums/WAV/Synths/Pluck {note}.wav")
}

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn members(core: &Core, crate_id: i64) -> Vec<String> {
    core.crate_samples(crate_id)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect()
}

#[test]
fn a_new_crate_holds_each_sample_of_the_pack_group_once_and_only_the_cs_of_a_multisample() {
    let (_data, core) = scanned(&library());

    let created = core.create_crate_from_pack(" Drums ", DRUMS, &[]).unwrap();

    assert_eq!((created.name.as_str(), created.sample_count), ("Drums", 6));
    assert_eq!(
        members(&core, created.id),
        [HAT, KICK, SNARE, &pluck("C1"), &pluck("C3"), &pluck("C5")]
    );
    assert_eq!(core.list_crates().unwrap(), [created]);
}

fn counts(core: &Core, into: Option<i64>) -> Vec<(SoundType, usize, usize)> {
    core.pack_sound_types(DRUMS, into)
        .unwrap()
        .into_iter()
        .map(
            |PackSoundType {
                 sound_type,
                 samples,
                 already_in,
             }| (sound_type, samples, already_in),
        )
        .collect()
}

#[test]
fn the_pack_s_sound_types_are_counted_as_they_would_be_added() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &[KICK.into(), pluck("C3"), pluck("D2")])
        .unwrap();

    assert_eq!(
        counts(&core, None),
        [
            (SoundType::Kick, 1, 0),
            (SoundType::Snare, 1, 0),
            (SoundType::Hat, 1, 0),
            (SoundType::Synth, 3, 0),
        ]
    );
    assert_eq!(
        counts(&core, Some(kit)),
        [
            (SoundType::Kick, 1, 1),
            (SoundType::Snare, 1, 0),
            (SoundType::Hat, 1, 0),
            (SoundType::Synth, 3, 1),
        ]
    );
}

#[test]
fn sound_types_left_out_are_not_added_and_the_user_s_own_choice_of_one_counts() {
    let (_data, core) = scanned(&library());
    core.set_sound_type(&support::only(HAT), Some(SoundType::Snare))
        .unwrap();

    let created = core
        .create_crate_from_pack("Drums", DRUMS, &[SoundType::Snare, SoundType::Synth])
        .unwrap();

    assert_eq!(members(&core, created.id), [KICK]);
    assert_eq!(created.sample_count, 1);
}

#[test]
fn an_existing_crate_keeps_what_it_holds_and_gets_the_rest() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap().id;
    let other = "Vendor/Other Pack/WAV/Kicks/Kick 01.wav";
    core.add_to_crate(kit, &[KICK.into(), pluck("D2"), other.into()])
        .unwrap();

    let addition = core
        .add_pack_to_crate(kit, DRUMS, &[SoundType::Hat])
        .unwrap();

    assert_eq!(
        addition,
        CrateAddition {
            added: 4,
            already_in: 1
        }
    );
    assert_eq!(
        members(&core, kit),
        [
            KICK,
            SNARE,
            &pluck("C1"),
            &pluck("C3"),
            &pluck("C5"),
            &pluck("D2"),
            other
        ]
    );
}

#[test]
fn a_refused_name_creates_no_crate() {
    let (_data, core) = scanned(&library());
    core.create_crate("Kit").unwrap();

    let blank = core.create_crate_from_pack("  ", DRUMS, &[]);
    let used = core.create_crate_from_pack("kit", DRUMS, &[]);

    assert!(matches!(blank, Err(Error::BlankCrateName)));
    assert!(matches!(used, Err(Error::CrateNameTaken(name)) if name == "kit"));
    let crates = core.list_crates().unwrap();
    assert_eq!(crates.len(), 1);
    assert_eq!(crates[0].sample_count, 0);
}

#[test]
fn a_pack_no_longer_in_the_library_is_refused_and_creates_no_crate() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap().id;
    let gone = "Vendor/Gone";

    for result in [
        core.pack_sound_types(gone, None).map(drop),
        core.create_crate_from_pack("Gone", gone, &[]).map(drop),
        core.add_pack_to_crate(kit, gone, &[]).map(drop),
    ] {
        assert!(matches!(result, Err(Error::UnknownPack(path)) if path == gone));
    }
    assert_eq!(core.list_crates().unwrap().len(), 1);
}

#[test]
fn checks_are_neither_used_nor_changed() {
    let (_data, core) = scanned(&library());
    let checked = vec!["Vendor/Other Pack/WAV/Kicks/Kick 01.wav".to_string()];
    core.check_samples(&checked).unwrap();

    let created = core.create_crate_from_pack("Drums", DRUMS, &[]).unwrap();
    core.add_pack_to_crate(created.id, DRUMS, &[]).unwrap();

    assert!(!members(&core, created.id).contains(&checked[0]));
    assert_eq!(core.checked_samples().unwrap(), checked);
}

/// A note that a Rescan finds later has the Sound Type inferred for it, not the
/// one the user chose for the notes there were.
#[test]
fn a_note_of_a_left_out_sound_type_is_not_replaced_by_another_note() {
    let library = LibraryFixture::empty()
        .wav(&pluck("D2"), WavFormat::MONO_16)
        .wav(&pluck("E2"), WavFormat::MONO_16)
        .wav(KICK, WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    let row = RowSelection {
        query: LibraryQuery {
            search: "Pluck".into(),
            ..LibraryQuery::default()
        },
        rows: std::iter::once(0..1).collect(),
        ..RowSelection::default()
    };
    core.set_sound_type(&row, Some(SoundType::Perc)).unwrap();
    let library = library.wav(&pluck("C3"), WavFormat::MONO_16);
    core.rescan().unwrap();

    assert_eq!(
        counts(&core, None),
        [(SoundType::Kick, 1, 0), (SoundType::Synth, 1, 0)]
    );
    let created = core
        .create_crate_from_pack("Drums", DRUMS, &[SoundType::Synth])
        .unwrap();
    assert_eq!(members(&core, created.id), [KICK]);
    drop(library);
}
