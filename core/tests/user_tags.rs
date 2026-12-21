mod support;

use sample_library_core::{Core, Error, LibraryQuery, LibraryRow, Tag, TagSource, TagTarget};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const KICK_A1: &str = "V/Drums A/Kicks/Kick 1.wav";
const KICK_A2: &str = "V/Drums A/Kicks/Kick 2.wav";
const SNARE_A: &str = "V/Drums A/Snares/Snare 1.wav";
const KICK_B: &str = "V/Drums B/Kicks/Kick 1.wav";
const HAT_B: &str = "V/Drums B/Hats/HH 1.wav";

fn library() -> LibraryFixture {
    LibraryFixture::empty()
        .wav(KICK_A1, WavFormat::MONO_16)
        .wav(KICK_A2, WavFormat::MONO_16)
        .wav(SNARE_A, WavFormat::MONO_16)
        .wav(KICK_B, WavFormat::MONO_16)
        .wav(HAT_B, WavFormat::MONO_16)
}

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn samples(ids: &[&str]) -> TagTarget {
    TagTarget::Samples {
        ids: ids.iter().map(|s| s.to_string()).collect(),
    }
}

fn row(core: &Core, id: &str) -> LibraryRow {
    core.query_library(&LibraryQuery {
        limit: 1000,
        ..LibraryQuery::default()
    })
    .unwrap()
    .rows
    .into_iter()
    .find(|r| r.id == id)
    .unwrap_or_else(|| panic!("{id} is listed"))
}

/// User Tag names of a Sample, as the Library lists them.
fn user_tags(core: &Core, id: &str) -> Vec<String> {
    row(core, id)
        .tags
        .into_iter()
        .filter(|t| t.source == TagSource::User)
        .map(|t| t.name)
        .collect()
}

fn user(name: &str) -> Tag {
    Tag {
        name: name.into(),
        source: TagSource::User,
    }
}

fn auto(name: &str) -> Tag {
    Tag {
        name: name.into(),
        source: TagSource::Auto,
    }
}

#[test]
fn a_user_tag_is_added_to_and_removed_from_one_sample() {
    let library = library();
    let (_data, core) = scanned(&library);

    assert_eq!(
        core.add_user_tag("techno", &samples(&[KICK_A1])).unwrap(),
        1
    );
    assert_eq!(
        row(&core, KICK_A1).tags,
        vec![auto("Drums A"), auto("kick"), user("techno")]
    );
    assert!(user_tags(&core, KICK_A2).is_empty());

    assert_eq!(
        core.remove_user_tag("techno", &samples(&[KICK_A1]))
            .unwrap(),
        1
    );
    assert_eq!(
        row(&core, KICK_A1).tags,
        vec![auto("Drums A"), auto("kick")]
    );
}

#[test]
fn removing_a_user_tag_never_removes_an_auto_tag_of_the_same_name() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.add_user_tag("kick", &samples(&[KICK_A1])).unwrap();
    assert_eq!(
        row(&core, KICK_A1).tags,
        vec![auto("Drums A"), auto("kick"), user("kick")]
    );
    core.remove_user_tag("kick", &samples(&[KICK_A1, KICK_A2]))
        .unwrap();
    assert_eq!(
        row(&core, KICK_A1).tags,
        vec![auto("Drums A"), auto("kick")]
    );
    assert_eq!(
        row(&core, KICK_A2).tags,
        vec![auto("Drums A"), auto("kick")]
    );
}

#[test]
fn a_user_tag_name_is_trimmed_and_takes_the_spelling_of_an_existing_tag() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.add_user_tag("  Techno ", &samples(&[KICK_A1]))
        .unwrap();
    core.add_user_tag("TECHNO", &samples(&[KICK_A2])).unwrap();
    core.add_user_tag("drums b", &samples(&[KICK_A1])).unwrap();
    assert_eq!(user_tags(&core, KICK_A1), vec!["Drums B", "Techno"]);
    assert_eq!(user_tags(&core, KICK_A2), vec!["Techno"]);

    // Removing matches the name ignoring case and surrounding spaces too.
    assert_eq!(
        core.remove_user_tag(" techno", &samples(&[KICK_A1, KICK_A2]))
            .unwrap(),
        2
    );
    assert_eq!(user_tags(&core, KICK_A1), vec!["Drums B"]);
}

#[test]
fn a_blank_user_tag_or_an_unknown_sample_is_refused_and_tags_nothing() {
    let library = library();
    let (_data, core) = scanned(&library);

    assert!(matches!(
        core.add_user_tag("  ", &samples(&[KICK_A1])),
        Err(Error::BlankTagName)
    ));
    assert!(matches!(
        core.add_user_tag("techno", &samples(&[KICK_A1, "V/Nope.wav"])),
        Err(Error::UnknownSample(id)) if id == "V/Nope.wav"
    ));
    assert!(user_tags(&core, KICK_A1).is_empty());
}

#[test]
fn a_user_tag_is_added_to_and_removed_from_the_checked_samples() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.check_samples(&[KICK_A1.into(), HAT_B.into()]).unwrap();

    assert_eq!(core.add_user_tag("techno", &TagTarget::Checked).unwrap(), 2);
    for id in [KICK_A1, HAT_B] {
        assert_eq!(user_tags(&core, id), vec!["techno"], "{id}");
    }
    assert!(user_tags(&core, KICK_A2).is_empty());

    assert_eq!(
        core.remove_user_tag("techno", &TagTarget::Checked).unwrap(),
        2
    );
    assert!(user_tags(&core, KICK_A1).is_empty());
}

#[test]
fn a_user_tag_is_added_to_and_removed_from_every_sample_in_a_pack() {
    let library = library();
    let (_data, core) = scanned(&library);
    let pack = TagTarget::Pack {
        name: "Drums A".into(),
    };

    assert_eq!(core.add_user_tag("techno", &pack).unwrap(), 3);
    for id in [KICK_A1, KICK_A2, SNARE_A] {
        assert_eq!(user_tags(&core, id), vec!["techno"], "{id}");
    }
    assert!(user_tags(&core, KICK_B).is_empty());

    // Samples that already have it are not counted again.
    core.add_user_tag("techno", &samples(&[KICK_B])).unwrap();
    assert_eq!(core.add_user_tag("techno", &pack).unwrap(), 0);
    assert_eq!(core.remove_user_tag("techno", &pack).unwrap(), 3);
    assert_eq!(user_tags(&core, KICK_B), vec!["techno"]);
}

#[test]
fn a_user_tag_is_added_to_every_sample_with_a_version_in_a_folder() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    const KICK_01: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
    const KICK_02: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";
    const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";

    // A relative folder: both Kicks.
    let kicks = TagTarget::Folder {
        path: "Vendor/808 From Mars/WAV/Kicks".into(),
    };
    assert_eq!(core.add_user_tag("boom", &kicks).unwrap(), 2);
    assert_eq!(user_tags(&core, KICK_01), vec!["boom"]);
    assert_eq!(user_tags(&core, KICK_02), vec!["boom"]);
    assert!(user_tags(&core, HAT).is_empty());

    // A full path into the "- 16bit" sibling: the Samples with a Version there.
    let sixteen_bit = TagTarget::Folder {
        path: library.root().join("Vendor/808 From Mars - 16bit"),
    };
    assert_eq!(core.add_user_tag("lofi", &sixteen_bit).unwrap(), 2);
    assert_eq!(user_tags(&core, KICK_01), vec!["boom", "lofi"]);
    assert_eq!(user_tags(&core, HAT), vec!["lofi"]);
    assert!(user_tags(&core, KICK_02).iter().all(|t| t != "lofi"));

    assert_eq!(core.remove_user_tag("boom", &kicks).unwrap(), 2);
    assert!(user_tags(&core, KICK_02).is_empty());

    // A folder that only shares a name prefix is not inside it.
    let prefix = TagTarget::Folder {
        path: "Vendor/808 From Mars/WAV/Kick".into(),
    };
    assert_eq!(core.add_user_tag("x", &prefix).unwrap(), 0);
    assert!(matches!(
        core.add_user_tag(
            "x",
            &TagTarget::Folder {
                path: std::env::temp_dir()
            }
        ),
        Err(Error::OutsideLibraryRoot(_))
    ));
}

#[test]
fn user_tags_are_offered_and_used_by_the_tag_filters() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.add_user_tag("techno", &samples(&[KICK_A1, HAT_B]))
        .unwrap();

    assert_eq!(
        core.library_filters().unwrap().tags,
        vec!["Drums A", "Drums B", "hat", "kick", "snare", "techno"]
    );
    let matching = |tags: &[&str]| -> Vec<String> {
        core.query_library(&LibraryQuery {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            limit: 1000,
            ..LibraryQuery::default()
        })
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.id)
        .collect()
    };
    assert_eq!(matching(&["techno"]), vec![KICK_A1, HAT_B]);
    assert_eq!(matching(&["techno", "kick"]), vec![KICK_A1]);

    core.remove_user_tag("techno", &samples(&[KICK_A1, HAT_B]))
        .unwrap();
    assert!(!core
        .library_filters()
        .unwrap()
        .tags
        .contains(&"techno".to_string()));
}

#[test]
fn a_rescan_never_changes_or_removes_user_tags() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.add_user_tag("techno", &samples(&[KICK_A1, KICK_B]))
        .unwrap();
    // A User Tag named like an Auto Tag stays when the Auto Tag is regenerated.
    core.add_user_tag("kick", &samples(&[KICK_A1])).unwrap();

    core.rescan().unwrap();
    assert_eq!(
        row(&core, KICK_A1).tags,
        vec![auto("Drums A"), auto("kick"), user("kick"), user("techno")]
    );

    // A Sample a Rescan no longer finds gets its User Tags back when it returns.
    let kick_b = library.root().join(KICK_B);
    let bytes = std::fs::read(&kick_b).unwrap();
    std::fs::remove_file(&kick_b).unwrap();
    core.rescan().unwrap();
    assert_eq!(user_tags(&core, KICK_A1), vec!["kick", "techno"]);
    std::fs::write(&kick_b, bytes).unwrap();
    core.rescan().unwrap();
    assert_eq!(user_tags(&core, KICK_B), vec!["techno"]);
}

#[test]
fn the_user_tags_on_the_checked_samples_or_one_sample_are_listed_without_auto_tags() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.add_user_tag("dark", &samples(&[KICK_A1])).unwrap();
    core.add_user_tag("Boomy", &samples(&[KICK_A1, KICK_B]))
        .unwrap();
    core.add_user_tag("crack", &samples(&[SNARE_A])).unwrap();
    core.check_samples(&[KICK_A1.to_string(), KICK_B.to_string()])
        .unwrap();

    let on = |target: &TagTarget| -> Vec<(String, usize)> {
        core.user_tags_on(target)
            .unwrap()
            .into_iter()
            .map(|t| (t.name, t.samples))
            .collect()
    };

    assert_eq!(
        on(&TagTarget::Checked),
        [("Boomy".to_string(), 2), ("dark".to_string(), 1)]
    );
    assert_eq!(on(&samples(&[SNARE_A])), [("crack".to_string(), 1)]);
    assert_eq!(on(&samples(&[HAT_B])), []);
}

#[test]
fn the_user_tags_offered_as_suggestions_are_every_user_tag_a_sample_has() {
    let library = library();
    let (_data, core) = scanned(&library);
    assert_eq!(core.user_tag_names().unwrap(), Vec::<String>::new());

    core.add_user_tag("techno", &samples(&[KICK_A1, KICK_B]))
        .unwrap();
    core.add_user_tag("Boomy", &samples(&[KICK_A1])).unwrap();
    core.add_user_tag("kick", &samples(&[KICK_A1])).unwrap();
    core.add_user_tag("gone", &samples(&[HAT_B])).unwrap();
    std::fs::remove_file(library.root().join(HAT_B)).unwrap();
    core.rescan().unwrap();

    // Auto Tags are not offered, and neither is a User Tag only a Sample the
    // Rescan no longer finds has.
    assert_eq!(
        core.user_tag_names().unwrap(),
        vec!["Boomy", "kick", "techno"]
    );
}
