mod support;

use sample_library_core::{
    Core, Error, ImportSummary, LibraryQuery, LibraryRow, Tag, TagSource, TagTarget, Unmatched,
};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const KICK: &str = "Vendor/Drums/Kicks/Kick 1.wav";
const SNARE: &str = "Vendor/Drums/Snares/Snare 1.wav";
const OTHER_KICK: &str = "Other Vendor/Drums/Kicks/Kick 1.wav";

/// Two vendors with a Pack named "Drums", one with a "- 16bit" sibling.
fn library() -> LibraryFixture {
    LibraryFixture::empty()
        .wav(KICK, WavFormat::STEREO_24)
        .wav("Vendor/Drums - 16bit/Kicks/Kick 1.wav", WavFormat::MONO_16)
        .wav(SNARE, WavFormat::STEREO_24)
        .wav(OTHER_KICK, WavFormat::MONO_16)
}

fn auto_tags(core: &Core, id: &str) -> Vec<String> {
    row(core, id)
        .tags
        .into_iter()
        .filter(|t| t.source == TagSource::Auto)
        .map(|t| t.name)
        .collect()
}

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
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

fn user(name: &str) -> Tag {
    Tag {
        name: name.into(),
        source: TagSource::User,
    }
}

#[test]
fn an_imported_tag_is_a_user_tag_on_the_sample_at_a_library_relative_path() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.import(r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["punchy"]}]}"#)
        .unwrap();

    assert!(row(&core, KICK).tags.contains(&user("punchy")));
}

#[test]
fn imported_tags_are_kept_by_a_rescan() {
    let library = library();
    let (_data, core) = scanned(&library);
    core.import(r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["punchy"]}]}"#)
        .unwrap();

    core.rescan().unwrap();

    assert!(row(&core, KICK).tags.contains(&user("punchy")));
}

#[test]
fn a_removed_imported_tag_stays_gone_after_a_rescan_until_imported_again() {
    let library = library();
    let (_data, core) = scanned(&library);
    let file = r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["chiptune"]}]}"#;
    core.import(file).unwrap();

    let removed = core
        .remove_user_tag(
            "chiptune",
            &TagTarget::Samples {
                ids: vec![KICK.into()],
            },
        )
        .unwrap();
    core.rescan().unwrap();

    assert_eq!(removed, 1);
    assert_eq!(user_tags(&core, KICK), Vec::<String>::new());
    assert_eq!(auto_tags(&core, KICK), ["Drums", "kick"]);

    core.import(file).unwrap();
    assert_eq!(user_tags(&core, KICK), ["chiptune"]);
}

#[test]
fn a_sample_is_named_by_pack_and_path_inside_it_or_by_any_version_path() {
    let library = library();
    let (_data, core) = scanned(&library);

    core.import(
        r#"{"tags": [
            {"pack": "Drums", "path": "Snares/Snare 1.wav", "tags": ["crack"]},
            {"path": "Vendor/Drums - 16bit/Kicks/Kick 1.wav", "tags": ["deep"]}
        ]}"#,
    )
    .unwrap();

    assert!(row(&core, SNARE).tags.contains(&user("crack")));
    assert!(row(&core, KICK).tags.contains(&user("deep")));
}

#[test]
fn entries_that_match_no_one_sample_are_reported_and_the_rest_applied() {
    let library = library();
    let (_data, core) = scanned(&library);

    let summary = core
        .import(
            r#"{"tags": [
                {"path": "Vendor/Drums/Kicks/Kick 99.wav", "tags": ["lost"]},
                {"pack": "Drums", "path": "Kick 1.wav", "tags": ["lost"]},
                {"pack": "Drums", "path": "Kicks/Kick 1.wav", "tags": ["lost"]},
                {"path": "Vendor/Drums/Snares/Snare 1.wav", "tags": ["crack"]}
            ]}"#,
        )
        .unwrap();

    assert_eq!(
        summary,
        ImportSummary {
            tags_added: 1,
            crates_created: vec![],
            crate_samples_added: 0,
            unmatched: vec![
                Unmatched {
                    pack: None,
                    path: "Vendor/Drums/Kicks/Kick 99.wav".into(),
                    crate_name: None,
                    matches: 0,
                },
                Unmatched {
                    pack: Some("Drums".into()),
                    path: "Kick 1.wav".into(),
                    crate_name: None,
                    matches: 0,
                },
                Unmatched {
                    pack: Some("Drums".into()),
                    path: "Kicks/Kick 1.wav".into(),
                    crate_name: None,
                    matches: 2,
                },
            ],
        }
    );
    assert_eq!(user_tags(&core, SNARE), ["crack"]);
    assert_eq!(user_tags(&core, KICK), Vec::<String>::new());
}

fn crate_members(core: &Core, name: &str) -> Vec<String> {
    let id = core
        .list_crates()
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("Crate {name} exists"))
        .id;
    core.crate_samples(id)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect()
}

#[test]
fn an_import_creates_new_crates_and_adds_to_existing_ones_but_makes_no_empty_crate() {
    let library = library();
    let (_data, core) = scanned(&library);
    let kit = core.create_crate("Techno Kit").unwrap();
    core.add_to_crate(kit.id, &[KICK.to_string()]).unwrap();

    let summary = core
        .import(
            r#"{"crates": [
                {"name": "techno kit", "samples": [
                    {"path": "Vendor/Drums/Kicks/Kick 1.wav"},
                    {"pack": "Drums", "path": "Snares/Snare 1.wav"}
                ]},
                {"name": "Other Kicks", "samples": [
                    {"path": "Other Vendor/Drums/Kicks/Kick 1.wav"},
                    {"path": "Nowhere/Kick.wav"}
                ]},
                {"name": "Ghosts", "samples": [{"path": "Nowhere/Ghost.wav"}]}
            ]}"#,
        )
        .unwrap();

    assert_eq!(
        summary,
        ImportSummary {
            tags_added: 0,
            crates_created: vec!["Other Kicks".into()],
            crate_samples_added: 2,
            unmatched: vec![
                Unmatched {
                    pack: None,
                    path: "Nowhere/Kick.wav".into(),
                    crate_name: Some("Other Kicks".into()),
                    matches: 0,
                },
                Unmatched {
                    pack: None,
                    path: "Nowhere/Ghost.wav".into(),
                    crate_name: Some("Ghosts".into()),
                    matches: 0,
                },
            ],
        }
    );
    let names: Vec<String> = core
        .list_crates()
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Other Kicks", "Techno Kit"]);
    assert_eq!(crate_members(&core, "Techno Kit"), [KICK, SNARE]);
    assert_eq!(crate_members(&core, "Other Kicks"), [OTHER_KICK]);
}

fn user_tags(core: &Core, id: &str) -> Vec<String> {
    row(core, id)
        .tags
        .into_iter()
        .filter(|t| t.source == TagSource::User)
        .map(|t| t.name)
        .collect()
}

#[test]
fn importing_a_user_tag_the_sample_already_has_adds_nothing_and_keeps_the_others() {
    let library = library();
    let (_data, core) = scanned(&library);
    for tag in ["techno", "keep"] {
        core.add_user_tag(
            tag,
            &TagTarget::Samples {
                ids: vec![KICK.into()],
            },
        )
        .unwrap();
    }

    let summary = core
        .import(
            r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["Techno", "dark"]}]}"#,
        )
        .unwrap();
    assert_eq!(summary.tags_added, 1);
    assert_eq!(user_tags(&core, KICK), ["dark", "keep", "techno"]);
    assert_eq!(auto_tags(&core, KICK), ["Drums", "kick"]);

    core.rescan().unwrap();
    assert_eq!(user_tags(&core, KICK), ["dark", "keep", "techno"]);
}

#[test]
fn a_file_not_in_the_import_format_changes_nothing() {
    let library = library();
    let (_data, core) = scanned(&library);

    for json in [
        "not json",
        r#"{"tag": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["dark"]}]}"#,
        r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["dark"]},
                     {"path": "Nowhere/Kick.wav", "tags": [" "]}]}"#,
        r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["dark"]}],
            "crates": [{"name": "", "samples": []}]}"#,
    ] {
        assert!(core.import(json).is_err(), "{json} is refused");
    }

    assert!(matches!(core.import("not json"), Err(Error::BadImport(_))));
    assert_eq!(row(&core, KICK).tags.len(), 2);
    assert_eq!(core.list_crates().unwrap(), []);
}

#[test]
fn an_import_file_is_read_from_disk() {
    let library = library();
    let (data, core) = scanned(&library);
    let file = data.path().join("tags.json");
    std::fs::write(
        &file,
        r#"{"tags": [{"path": "Vendor/Drums/Kicks/Kick 1.wav", "tags": ["dark"]}]}"#,
    )
    .unwrap();

    assert_eq!(core.import_file(&file).unwrap().tags_added, 1);
    assert_eq!(user_tags(&core, KICK), ["dark"]);
}

#[test]
fn tags_an_earlier_version_imported_become_removable_user_tags_on_upgrade() {
    let library = library();
    let data_dir = tempfile::tempdir().unwrap();
    {
        let core = Core::open(data_dir.path()).unwrap();
        core.set_library_root(library.root()).unwrap();
        core.rescan().unwrap();
    }
    {
        let conn = rusqlite::Connection::open(data_dir.path().join("catalog.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE imported_tags (
                 sample_id TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY (sample_id, name)
             ) WITHOUT ROWID;
             INSERT INTO imported_tags VALUES
                 ('Vendor/Drums/Kicks/Kick 1.wav', 'chiptune'),
                 ('Vendor/Drums/Kicks/Kick 1.wav', 'kick'),
                 ('Vendor/Drums/Snares/Snare 1.wav', 'chiptune');
             INSERT INTO tags VALUES
                 ('Vendor/Drums/Kicks/Kick 1.wav', 'chiptune', 'auto'),
                 ('Vendor/Drums/Snares/Snare 1.wav', 'chiptune', 'auto');",
        )
        .unwrap();
    }

    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(user_tags(&core, KICK), ["chiptune", "kick"]);
    assert_eq!(auto_tags(&core, KICK), ["Drums", "kick"]);
    assert_eq!(user_tags(&core, SNARE), ["chiptune"]);

    core.remove_user_tag(
        "chiptune",
        &TagTarget::Samples {
            ids: vec![KICK.into()],
        },
    )
    .unwrap();
    assert_eq!(row(&core, KICK).tags.len(), 3);
    core.rescan().unwrap();
    drop(core);
    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(user_tags(&core, KICK), ["kick"]);
    assert_eq!(auto_tags(&core, KICK), ["Drums", "kick"]);
    assert_eq!(user_tags(&core, SNARE), ["chiptune"]);
}
