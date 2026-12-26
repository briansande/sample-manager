// `rows` is a list of row ranges, so a one-range list is meant.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{
    Core, Error, LibraryQuery, RowSelection, SoundType, SoundTypeSummary, TagSource, TagTarget,
};
use support::{only, LibraryFixture, WavFormat};
use tempfile::TempDir;

const KICK: &str = "V/Drums/Kicks/Kick 1.wav";
const THING: &str = "V/Drums/Misc/Thing.wav";

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn library() -> LibraryFixture {
    LibraryFixture::empty()
        .wav(KICK, WavFormat::MONO_16)
        .wav(THING, WavFormat::MONO_16)
}

/// Ids the Library lists with the Sound Type filter set to `sound_type`.
fn of_type(core: &Core, sound_type: SoundType) -> Vec<String> {
    core.query_library(&LibraryQuery {
        sound_type: Some(sound_type),
        limit: 1000,
        ..LibraryQuery::default()
    })
    .unwrap()
    .rows
    .into_iter()
    .map(|r| r.id)
    .collect()
}

#[test]
fn the_user_overrides_a_sound_type_and_the_override_survives_rescans() {
    let library = library();
    let (_data, core) = scanned(&library);
    assert_eq!(of_type(&core, SoundType::Other), vec![THING]);

    core.set_sound_type(&only(THING), Some(SoundType::Perc))
        .unwrap();
    assert_eq!(of_type(&core, SoundType::Perc), vec![THING]);
    assert!(of_type(&core, SoundType::Other).is_empty());
    assert_eq!(
        core.library_filters().unwrap().sound_types,
        vec![SoundType::Kick, SoundType::Perc]
    );

    core.rescan().unwrap();
    assert_eq!(of_type(&core, SoundType::Perc), vec![THING]);
    let detail = core.get_sample_detail(THING).unwrap();
    assert_eq!(detail.sound_type, SoundType::Perc);
    assert_eq!(detail.inferred_sound_type, SoundType::Other);
    assert_eq!(detail.sound_type_override, Some(SoundType::Perc));

    // Clearing the override goes back to the inferred Sound Type.
    core.set_sound_type(&only(THING), None).unwrap();
    assert_eq!(of_type(&core, SoundType::Other), vec![THING]);
    let detail = core.get_sample_detail(THING).unwrap();
    assert_eq!(detail.sound_type, SoundType::Other);
    assert_eq!(detail.sound_type_override, None);
}

#[test]
fn an_override_may_name_the_inferred_sound_type_and_still_holds() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.set_sound_type(&only(KICK), Some(SoundType::Kick))
        .unwrap();
    let detail = core.get_sample_detail(KICK).unwrap();
    assert_eq!(detail.sound_type_override, Some(SoundType::Kick));
    assert_eq!(of_type(&core, SoundType::Kick), vec![KICK]);
}

#[test]
fn an_override_beats_the_synth_fallback_of_a_multisample_note() {
    let library = ["C3", "D3", "E3"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav(
                &format!("V/Voyetra/WAV/Square/Square_{note}.wav"),
                WavFormat::MONO_16,
            )
        });
    let note = "V/Voyetra/WAV/Square/Square_D3.wav";
    let (_data, core) = scanned(&library);
    core.set_sound_type(&only(note), Some(SoundType::Bass))
        .unwrap();

    core.rescan().unwrap();

    let detail = core.get_sample_detail(note).unwrap();
    assert_eq!(detail.sound_type, SoundType::Bass);
    assert_eq!(detail.inferred_sound_type, SoundType::Synth);
}

#[test]
fn overriding_an_unknown_sample_is_refused() {
    let library = library();
    let (_data, core) = scanned(&library);
    assert!(matches!(
        core.set_sound_type(&only("V/Nope.wav"), Some(SoundType::Kick)),
        Err(Error::UnknownSample(_))
    ));
}

#[test]
fn the_detail_lists_the_samples_tags_auto_first() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.add_user_tag(
        "techno",
        &TagTarget::Samples {
            ids: vec![KICK.into()],
        },
    )
    .unwrap();

    let tags: Vec<(String, TagSource)> = core
        .get_sample_detail(KICK)
        .unwrap()
        .tags
        .into_iter()
        .map(|t| (t.name, t.source))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("Drums".into(), TagSource::Auto),
            ("kick".into(), TagSource::Auto),
            ("techno".into(), TagSource::User)
        ]
    );
}

#[test]
fn the_override_and_tag_targets_deserialize_from_the_ui() {
    let target: TagTarget =
        serde_json::from_value(serde_json::json!({"kind": "pack", "name": "Drums"})).unwrap();
    assert_eq!(
        target,
        TagTarget::Pack {
            name: "Drums".into()
        }
    );
    let target: TagTarget = serde_json::from_value(serde_json::json!({"kind": "checked"})).unwrap();
    assert_eq!(target, TagTarget::Checked);
    let library = library();
    let (_data, core) = scanned(&library);
    let json = serde_json::to_value(core.get_sample_detail(THING).unwrap()).unwrap();
    assert_eq!(json["sound_type"], "OTHER");
    assert_eq!(json["sound_type_override"], serde_json::Value::Null);
}

const C2: &str = "V/Synth/WAV/Set/Pluck C2.wav";
const D3: &str = "V/Synth/WAV/Set/Pluck D3.wav";
const G3: &str = "V/Synth/WAV/Set/Pluck G3.wav";

fn library_with_multisample() -> LibraryFixture {
    [C2, D3, G3]
        .iter()
        .fold(library(), |lib, note| lib.wav(note, WavFormat::MONO_16))
}

#[test]
fn a_selection_changes_every_sample_it_reaches_and_auto_undoes_each() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);
    // Rows: Kick 1, Thing, the Pluck Multisample.
    let first_two = RowSelection {
        rows: vec![0..1, 1..2],
        ..RowSelection::default()
    };

    let changed = core
        .set_sound_type(&first_two, Some(SoundType::Vox))
        .unwrap();
    assert_eq!(changed, 2);
    assert_eq!(of_type(&core, SoundType::Vox), vec![KICK, THING]);
    core.rescan().unwrap();
    assert_eq!(of_type(&core, SoundType::Vox), vec![KICK, THING]);

    let changed = core.set_sound_type(&first_two, None).unwrap();
    assert_eq!(changed, 2);
    assert_eq!(of_type(&core, SoundType::Kick), vec![KICK]);
    assert_eq!(of_type(&core, SoundType::Other), vec![THING]);
}

#[test]
fn one_note_brings_in_its_whole_multisample() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);

    let changed = core
        .set_sound_type(&only(D3), Some(SoundType::Bass))
        .unwrap();

    assert_eq!(changed, 3);
    for note in [C2, D3, G3] {
        let detail = core.get_sample_detail(note).unwrap();
        assert_eq!(detail.sound_type, SoundType::Bass, "{note}");
    }
    assert_eq!(core.set_sound_type(&only(C2), None).unwrap(), 3);
    assert!(of_type(&core, SoundType::Bass).is_empty());
}

#[test]
fn a_multisample_row_reaches_the_notes_a_filter_hides() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);
    let searched = RowSelection {
        query: LibraryQuery {
            search: "pluck g3".into(),
            ..LibraryQuery::default()
        },
        rows: vec![0..1],
        ..RowSelection::default()
    };

    assert_eq!(
        core.set_sound_type(&searched, Some(SoundType::Bass))
            .unwrap(),
        3
    );
    assert_eq!(
        core.get_sample_detail(C2).unwrap().sound_type,
        SoundType::Bass
    );
}

#[test]
fn rows_picked_under_a_sound_type_filter_all_change() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);
    let both = RowSelection {
        samples: vec![KICK.into(), THING.into()],
        ..RowSelection::default()
    };
    core.set_sound_type(&both, Some(SoundType::Perc)).unwrap();
    let shown = RowSelection {
        query: LibraryQuery {
            sound_type: Some(SoundType::Perc),
            ..LibraryQuery::default()
        },
        rows: vec![0..2],
        ..RowSelection::default()
    };

    assert_eq!(
        core.set_sound_type(&shown, Some(SoundType::Vox)).unwrap(),
        2
    );
    assert_eq!(of_type(&core, SoundType::Vox), vec![KICK, THING]);
}

#[test]
fn a_crate_view_s_rows_change() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &[THING.into(), G3.into()])
        .unwrap();
    let rows = RowSelection {
        query: LibraryQuery {
            crate_id: Some(kit.id),
            ..LibraryQuery::default()
        },
        rows: vec![0..2],
        ..RowSelection::default()
    };

    // Thing, and all three notes of the Multisample the Crate has one note of.
    assert_eq!(
        core.set_sound_type(&rows, Some(SoundType::Perc)).unwrap(),
        4
    );
    assert_eq!(
        core.get_sample_detail(C2).unwrap().sound_type,
        SoundType::Perc
    );
    assert_eq!(of_type(&core, SoundType::Kick), vec![KICK]);
}

#[test]
fn an_unknown_sample_in_a_selection_changes_nothing() {
    let library = library();
    let (_data, core) = scanned(&library);
    let selection = RowSelection {
        samples: vec![KICK.into(), "V/Nope.wav".into()],
        ..RowSelection::default()
    };

    assert!(matches!(
        core.set_sound_type(&selection, Some(SoundType::Vox)),
        Err(Error::UnknownSample(_))
    ));
    assert!(of_type(&core, SoundType::Vox).is_empty());
}

#[test]
fn the_picker_shows_the_sound_type_its_samples_share() {
    let library = library_with_multisample();
    let (_data, core) = scanned(&library);
    let everything = RowSelection {
        rows: vec![0..3],
        ..RowSelection::default()
    };

    // A note answers for its Multisample.
    assert_eq!(
        core.sound_type_summary(&only(D3)).unwrap(),
        SoundTypeSummary {
            samples: 3,
            sound_type: Some(SoundType::Synth),
            inferred_sound_type: Some(SoundType::Synth),
            is_auto: true,
            may_rename: false,
        }
    );
    assert_eq!(
        core.sound_type_summary(&everything).unwrap(),
        SoundTypeSummary {
            samples: 5,
            sound_type: None,
            inferred_sound_type: None,
            is_auto: true,
            may_rename: false,
        }
    );

    core.set_sound_type(&everything, Some(SoundType::Perc))
        .unwrap();
    assert_eq!(
        core.sound_type_summary(&everything).unwrap(),
        SoundTypeSummary {
            samples: 5,
            sound_type: Some(SoundType::Perc),
            inferred_sound_type: None,
            is_auto: false,
            may_rename: false,
        }
    );

    // Kick 1 is a KICK by itself and Thing by choice: shared, but not Auto.
    core.set_sound_type(&only(KICK), None).unwrap();
    core.set_sound_type(&only(THING), Some(SoundType::Kick))
        .unwrap();
    let both = RowSelection {
        rows: vec![0..2],
        ..RowSelection::default()
    };
    let choice = core.sound_type_summary(&both).unwrap();
    assert_eq!(choice.sound_type, Some(SoundType::Kick));
    assert!(!choice.is_auto);
}
