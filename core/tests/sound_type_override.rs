mod support;

use sample_library_core::{Core, Error, LibraryQuery, SoundType, TagSource, TagTarget};
use support::{LibraryFixture, WavFormat};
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

    core.set_sound_type(THING, Some(SoundType::Perc)).unwrap();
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
    core.set_sound_type(THING, None).unwrap();
    assert_eq!(of_type(&core, SoundType::Other), vec![THING]);
    let detail = core.get_sample_detail(THING).unwrap();
    assert_eq!(detail.sound_type, SoundType::Other);
    assert_eq!(detail.sound_type_override, None);
}

#[test]
fn an_override_may_name_the_inferred_sound_type_and_still_holds() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.set_sound_type(KICK, Some(SoundType::Kick)).unwrap();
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
    core.set_sound_type(note, Some(SoundType::Bass)).unwrap();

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
        core.set_sound_type("V/Nope.wav", Some(SoundType::Kick)),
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
