//! A LOOP whose BPM only a folder says is shown and Uploaded with it at the end
//! of its name.

mod support;

use sample_library_core::{
    CardFileState, Core, LibraryQuery, LibraryRow, LibrarySort, SortColumn, SoundType, Tag,
    TagSource, TagTarget,
};
use std::collections::HashMap;
use support::{only, scanned, tree_hash, CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};

const MARS: &str = "Samples From Mars";
const CR78: &str = "CR78 From Mars/WAV/Drum Loops 120 BPM/Clean/B/Enka_B_CR78.wav";
const SK1: &str = "SK1 From Mars/WAV/Drum Loops 120 BPM/4Beat SK1.wav";
const SYS100M: &str = "SYS100M From Mars/Loops (120BPM)/WAV/Bass - SYS100M/Bass_01_SYS100M_C.wav";
const MODULAR: &str =
    "Modular Creations From Mars/1. Modular Loops (120 BPM)/WAV/STO/STO_Loops_A_07_G#.wav";
const LIN: &str =
    "Lin Loops From Mars/WAV/01. Full Beats/100 BPM/Balloon Full Lin Loops Clean 100.wav";
const NO_BPM: &str = "909 From Mars/WAV/Loops/Basic A 909Loops.wav";

fn id(path: &str) -> String {
    format!("{MARS}/{path}")
}

fn library(paths: &[&str]) -> LibraryFixture {
    paths.iter().fold(LibraryFixture::empty(), |lib, path| {
        lib.wav(&id(path), WavFormat::MONO_16)
    })
}

fn searching(search: &str) -> LibraryQuery {
    LibraryQuery {
        search: search.into(),
        limit: 1000,
        ..LibraryQuery::default()
    }
}

fn names(rows: &[LibraryRow]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}

/// The name the list and the detail panel both show for a Sample.
fn shown_name(core: &Core, path: &str) -> String {
    let query = searching(path);
    let rows = core.query_library(&query).unwrap().rows;
    assert_eq!(rows.len(), 1, "{path}");
    let detail = core.get_sample_detail(&id(path)).unwrap();
    assert_eq!(detail.name, rows[0].name);
    detail.name
}

#[test]
fn a_loop_with_no_bpm_in_its_name_is_shown_with_the_one_in_its_folder() {
    for (path, expected) in [
        (CR78, "Enka_B_CR78 120"),
        (SK1, "4Beat SK1 120"),
        (SYS100M, "Bass_01_SYS100M_C 120"),
        (MODULAR, "STO_Loops_A_07_G# 120"),
        (LIN, "Balloon Full Lin Loops Clean 100"),
        (NO_BPM, "Basic A 909Loops"),
        ("Mine/120 BPM Loops/Slow 90 BPM/WAV/Beat.wav", "Beat 90"),
        ("Mine/90 BPM/WAV/Loops 120/Beat 1.wav", "Beat 1 90"),
        ("Mine/WAV/Loops 120/Beat 2.wav", "Beat 2"),
        ("Beats 120 BPM/WAV/Loops/Beat 3.wav", "Beat 3"),
    ] {
        let library = library(&[path]);
        let (_data, core) = scanned(&library);
        assert_eq!(shown_name(&core, path), expected);
    }
}

#[test]
fn sorting_by_name_goes_by_the_shown_name() {
    let library = library(&[
        "Mine/WAV/Loops/Beat 100.wav",
        "Mine/WAV/Loops 90 BPM/Beat.wav",
        "Mine/WAV/Loops/Beat 80.wav",
    ]);
    let (_data, core) = scanned(&library);
    let by_name = LibraryQuery {
        sort: Some(LibrarySort {
            column: SortColumn::Name,
            descending: false,
        }),
        ..searching("")
    };

    let rows = core.query_library(&by_name).unwrap().rows;

    assert_eq!(names(&rows), ["Beat 100", "Beat 80", "Beat 90"]);
}

#[test]
fn searching_finds_a_loop_by_its_original_name_and_by_its_shown_one() {
    let library = library(&[CR78, SK1]);
    let (_data, core) = scanned(&library);
    for search in ["Enka_B_CR78", "Enka_B_CR78 120", "Enka_B_CR78.wav"] {
        let rows = core.query_library(&searching(search)).unwrap().rows;
        assert_eq!(names(&rows), ["Enka_B_CR78 120"], "{search}");
    }
}

#[test]
fn the_folders_bpm_comes_and_goes_with_the_sound_type_loop() {
    const KICK: &str = "CR78 From Mars/WAV/Drum Loops 120 BPM/Parts/Hit.wav";
    let library = library(&[KICK, LIN]);
    let (_data, core) = scanned(&library);
    let shown = || shown_name(&core, KICK);
    let summary = |path: &str| core.sound_type_summary(&only(&id(path))).unwrap();
    assert!(summary(KICK).may_rename);
    assert!(!summary(LIN).may_rename);
    assert_eq!(shown(), "Hit 120");

    core.set_sound_type(&only(&id(KICK)), Some(SoundType::Kick))
        .unwrap();
    assert_eq!(shown(), "Hit");
    core.rescan().unwrap();
    assert_eq!(shown(), "Hit");

    core.set_sound_type(&only(&id(KICK)), Some(SoundType::Loop))
        .unwrap();
    assert_eq!(shown(), "Hit 120");
    core.set_sound_type(&only(&id(KICK)), None).unwrap();
    assert_eq!(shown(), "Hit 120");
}

#[test]
fn a_series_is_grouped_by_the_original_names_and_expands_to_the_shown_ones() {
    let library = (1..=3).fold(LibraryFixture::empty(), |lib, n| {
        lib.wav(
            &id(&format!(
                "SYS100M From Mars/Loops (120BPM)/WAV/Riffs/Riff {n}.wav"
            )),
            WavFormat::MONO_16,
        )
    });
    let (_data, core) = scanned(&library);
    let query = searching("");

    let rows = core.query_library(&query).unwrap().rows;

    assert_eq!(rows.len(), 1);
    let series = rows[0].series.as_ref().unwrap();
    assert_eq!((series.name.as_str(), series.hit_count), ("Riff", 3));
    let hits = core.series_hits(&series.id, &query).unwrap();
    assert_eq!(names(&hits), ["Riff 1 120", "Riff 2 120", "Riff 3 120"]);
}

#[test]
fn a_multisamples_notes_keep_their_names_as_loops() {
    let library = ["C2", "C3", "C4"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, note| {
            lib.wav(
                &id(&format!("Mine/WAV/Loops 120 BPM/Set/Riff {note}.wav")),
                WavFormat::MONO_16,
            )
        });
    let (_data, core) = scanned(&library);
    let c3 = id("Mine/WAV/Loops 120 BPM/Set/Riff C3.wav");
    core.set_sound_type(&only(&c3), Some(SoundType::Loop))
        .unwrap();
    let query = searching("");

    let rows = core.query_library(&query).unwrap().rows;
    let set = rows[0].multisample.as_ref().unwrap();
    let notes = core.multisample_notes(&set.id, &query).unwrap();

    assert_eq!(names(&notes), ["Riff C2", "Riff C3", "Riff C4"]);
    assert_eq!(core.get_sample_detail(&c3).unwrap().name, "Riff C3");
}

fn card_plugged_in() -> (CardFixture, FakeDrives) {
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount("M8", "M8", card.root(), GB);
    (card, drives)
}

/// The Card name each Sample gets when they are Uploaded together, by identity.
fn uploaded_card_names(library: &LibraryFixture, paths: &[&str]) -> HashMap<String, String> {
    let (_card, drives) = card_plugged_in();
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card("M8").unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    let ids: Vec<String> = paths.iter().map(|path| id(path)).collect();
    core.add_to_crate(kit, &ids).unwrap();
    let added = core.upload(kit).unwrap().added;
    added
        .into_iter()
        .map(|f| {
            let name = f.card_path.rsplit('/').next().unwrap().to_string();
            (f.sample_id, name)
        })
        .collect()
}

#[test]
fn a_folders_bpm_that_a_bare_number_would_not_be_taken_for_still_ends_the_card_name() {
    for (path, expected) in [
        ("Mine/WAV/Loops 48 BPM/Beat.wav", "Mine Beat 48.wav"),
        ("Mine/WAV/Loops 48.5 BPM/Beat.wav", "Mine Beat 48.5.wav"),
        ("Unit 48/WAV/Loops 48 BPM/Beat.wav", "Unit48 Beat 48.wav"),
        (
            "Mine/WAV/Loops 48.5 BPM/A Very Long Name For Beat 03.wav",
            "Mine A Very Lon 48.5.wav",
        ),
    ] {
        let card_names = uploaded_card_names(&library(&[path]), &[path]);
        assert_eq!(card_names[&id(path)], expected, "{path}");
    }
}

#[test]
fn an_uploaded_loops_card_name_ends_in_its_folders_bpm() {
    const SAME_CUT: &str = "CR78 From Mars/WAV/Drum Loops 120 BPM/Dirty/B/Enka_B_CR78.wav";
    let all = [CR78, SAME_CUT, SK1, SYS100M, MODULAR, LIN, NO_BPM];
    let library = library(&all);
    let library_before = tree_hash(library.root());

    let card_names = uploaded_card_names(&library, &all);

    let card_name = |path: &str| card_names[&id(path)].as_str();
    assert_eq!(card_name(CR78), "CR78 Enka B 120.wav");
    assert_eq!(card_name(SAME_CUT), "CR78 Enka B 120-2.wav");
    assert_eq!(card_name(SK1), "SK1 4Beat 120.wav");
    assert_eq!(card_name(SYS100M), "SYS100M Bass 01 120.wav");
    assert_eq!(card_name(MODULAR), "ModularC STO Loo 120.wav");
    assert_eq!(card_name(LIN), "LinL Balloon Ful 100.wav");
    assert_eq!(card_name(NO_BPM), "909 Basic A 909Loops.wav");
    assert_eq!(tree_hash(library.root()), library_before);
}

#[test]
fn a_catalog_from_before_shows_the_folders_bpm_without_a_rescan_and_keeps_every_choice() {
    const OLD_PATH: &str = "/LIB/Kit/LOOP/CR78 Enka B CR78.wav";
    let library = library(&[CR78, SK1]);
    let (data, core) = scanned(&library);
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &[id(CR78)]).unwrap();
    core.check_samples(&[id(CR78)]).unwrap();
    let tagged = TagTarget::Samples {
        ids: vec![id(CR78)],
    };
    core.add_user_tag("techno", &tagged).unwrap();
    core.set_sound_type(&only(&id(SK1)), Some(SoundType::Kick))
        .unwrap();
    drop(core);
    let (card, drives) = card_plugged_in();
    std::fs::create_dir_all(card.root().join("LIB/Kit/LOOP")).unwrap();
    std::fs::write(card.root().join(&OLD_PATH[1..]), b"old upload").unwrap();
    let record = serde_json::json!({
        "files": [{
            "card_path": OLD_PATH,
            "sample_id": id(CR78),
            "version_path": id(CR78),
            "size": 10,
            "uploaded_at": 0,
        }],
    });
    std::fs::write(
        card.root().join("LIB/sample-library.json"),
        record.to_string(),
    )
    .unwrap();
    rusqlite::Connection::open(data.path().join("catalog.sqlite"))
        .unwrap()
        .execute_batch("ALTER TABLE samples DROP COLUMN folder_bpm;")
        .unwrap();

    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();

    assert_eq!(shown_name(&core, CR78), "Enka_B_CR78 120");
    core.rescan().unwrap();
    assert_eq!(shown_name(&core, CR78), "Enka_B_CR78 120");
    assert_eq!(core.checked_samples().unwrap(), [id(CR78)]);
    let in_crate = LibraryQuery {
        crate_id: Some(kit),
        ..searching("")
    };
    let rows = core.query_library(&in_crate).unwrap().rows;
    assert_eq!(names(&rows), ["Enka_B_CR78 120"]);
    let user_tag = Tag {
        name: "techno".into(),
        source: TagSource::User,
    };
    assert!(rows[0].tags.contains(&user_tag));
    let kick = core.get_sample_detail(&id(SK1)).unwrap();
    assert_eq!(kick.sound_type_override, Some(SoundType::Kick));
    assert_eq!(kick.name, "4Beat SK1");
    core.choose_card("M8").unwrap();
    assert_eq!(core.upload(kit).unwrap().skipped, [id(CR78)]);
    let on_card = core.card_contents().unwrap().managed;
    let file = &on_card[0].folders[0].files[0];
    assert_eq!(file.card_path, OLD_PATH);
    assert_eq!(file.sample_id, Some(id(CR78)));
    assert_eq!(file.state, CardFileState::Present);
}
