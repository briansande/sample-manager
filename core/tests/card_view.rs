mod support;

use sample_library_core::{
    CardFile, CardFileState, CardFolder, Core, Error, OutsideFile, SoundType,
};
use support::{only, tree_hash, CardFixture, FakeDrives, LibraryFixture, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";

/// A scanned typical Library and a used Card, chosen and plugged in.
struct Setup {
    card: CardFixture,
    drives: FakeDrives,
    core: Core,
    kit: i64,
    library: LibraryFixture,
    _data: TempDir,
}

fn setup() -> Setup {
    let library = LibraryFixture::typical();
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives.clone())).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    Setup {
        card,
        drives,
        core,
        kit,
        library,
        _data: data,
    }
}

impl Setup {
    /// Add these Samples to the Crate and Upload it.
    fn upload(&self, sample_ids: &[&str]) {
        let ids: Vec<String> = sample_ids.iter().map(|s| s.to_string()).collect();
        self.core.add_to_crate(self.kit, &ids).unwrap();
        let summary = self.core.upload(self.kit).unwrap();
        assert!(summary.failed.is_empty(), "{:?}", summary.failed);
    }
}

fn recorded(card_path: &str, sample_id: &str, size: u64) -> CardFile {
    CardFile {
        card_path: card_path.to_string(),
        name: card_path.rsplit('/').next().unwrap().to_string(),
        size,
        state: CardFileState::Present,
        sample_id: Some(sample_id.to_string()),
        origin: Some(sample_id.to_string()),
    }
}

#[test]
fn the_card_view_lists_the_managed_folder_by_sound_type_with_library_origins() {
    let s = setup();
    s.upload(&[KICK, HAT, KICK_2]);

    let contents = s.core.card_contents().unwrap();

    assert_eq!(
        contents.managed,
        vec![
            CardFolder {
                name: "Kit/KICK".to_string(),
                files: vec![
                    recorded("/LIB/Kit/KICK/808 Kick 01.wav", KICK, 92),
                    recorded("/LIB/Kit/KICK/808 Kick 02.wav", KICK_2, 92),
                ],
            },
            CardFolder {
                name: "Kit/HAT".to_string(),
                files: vec![recorded("/LIB/Kit/HAT/808 CH 01.wav", HAT, 60)],
            },
        ]
    );
}

#[test]
fn a_recorded_file_gone_from_the_card_is_flagged_missing() {
    let s = setup();
    s.upload(&[KICK, KICK_2]);
    std::fs::remove_file(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav")).unwrap();

    let contents = s.core.card_contents().unwrap();

    let mut missing = recorded("/LIB/Kit/KICK/808 Kick 01.wav", KICK, 92);
    missing.state = CardFileState::Missing;
    assert_eq!(
        contents.managed[0].files,
        vec![
            missing,
            recorded("/LIB/Kit/KICK/808 Kick 02.wav", KICK_2, 92)
        ]
    );
}

#[test]
fn a_file_in_the_managed_folder_that_is_not_recorded_is_flagged_unrecognised() {
    let s = setup();
    s.upload(&[KICK]);
    let lib = s.card.root().join("LIB");
    std::fs::write(lib.join("Kit/KICK/my kick.wav"), b"put here on the M8").unwrap();
    std::fs::create_dir_all(lib.join("Odd/Deeper")).unwrap();
    std::fs::write(lib.join("Odd/Deeper/notes.txt"), b"hello").unwrap();

    let contents = s.core.card_contents().unwrap();

    let unrecognised = |card_path: &str, size| CardFile {
        card_path: card_path.to_string(),
        name: card_path.rsplit('/').next().unwrap().to_string(),
        size,
        state: CardFileState::Unrecognised,
        sample_id: None,
        origin: None,
    };
    assert_eq!(
        contents.managed,
        vec![
            CardFolder {
                name: "Kit/KICK".to_string(),
                files: vec![
                    recorded("/LIB/Kit/KICK/808 Kick 01.wav", KICK, 92),
                    unrecognised("/LIB/Kit/KICK/my kick.wav", 18),
                ],
            },
            CardFolder {
                name: "Odd/Deeper".to_string(),
                files: vec![unrecognised("/LIB/Odd/Deeper/notes.txt", 5)],
            },
        ]
    );
}

#[test]
fn everything_outside_the_managed_folder_is_listed_with_sizes_and_the_space_shown() {
    let s = setup();
    s.upload(&[KICK]);
    s.drives.mount(M8, "M8", s.card.root(), 3 * GB);

    let contents = s.core.card_contents().unwrap();

    let outside = |path: &str, size| OutsideFile {
        path: path.to_string(),
        size,
    };
    assert_eq!(
        contents.outside,
        vec![
            outside("/Instruments/Acid Bass.m8i", 20),
            outside("/Samples/Mine/Kick 01.wav", 48),
            outside("/Samples/Mine/kick.wav", 52),
            outside("/Songs/Old/Sketch 1.m8s", 16),
            outside("/Songs/Techno Jam.m8s", 14),
            outside("/Themes/Dark.m8t", 5),
        ]
    );
    assert_eq!(contents.free_bytes, 3 * GB);
    assert_eq!(contents.total_bytes, 32 * GB);
    assert_eq!(contents.used_bytes, 29 * GB);
}

/// ADR 0001: a Sample's Card path is fixed at Upload.
#[test]
fn a_sample_stays_where_it_was_uploaded_after_its_sound_type_is_overridden() {
    let s = setup();
    s.upload(&[KICK]);
    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();
    s.upload(&[KICK, HAT]);

    let contents = s.core.card_contents().unwrap();

    let folders: Vec<(&str, Vec<&str>)> = contents
        .managed
        .iter()
        .map(|f| {
            (
                f.name.as_str(),
                f.files.iter().map(|f| f.card_path.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        folders,
        vec![
            ("Kit/KICK", vec!["/LIB/Kit/KICK/808 Kick 01.wav"]),
            ("Kit/HAT", vec!["/LIB/Kit/HAT/808 CH 01.wav"]),
        ]
    );
    assert!(contents.managed[0].files[0].state == CardFileState::Present);
}

fn paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|s| s.to_string()).collect()
}

fn recorded_ids(s: &Setup) -> Vec<String> {
    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(s.card.root().join("LIB/sample-library.json")).unwrap(),
    )
    .unwrap();
    record["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["sample_id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn removing_samples_erases_only_their_files_and_their_records() {
    let s = setup();
    s.upload(&[KICK, KICK_2, HAT]);
    let outside_before = s.card.outside_lib_hash();
    let library_before = tree_hash(s.library.root());
    let kick_2_before = std::fs::read(s.card.root().join("LIB/Kit/KICK/808 Kick 02.wav")).unwrap();

    s.core
        .remove_from_card(&paths(&[
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/HAT/808 CH 01.wav",
        ]))
        .unwrap();

    assert!(!s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav").exists());
    assert!(!s.card.root().join("LIB/Kit/HAT/808 CH 01.wav").exists());
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/Kit/KICK/808 Kick 02.wav")).unwrap(),
        kick_2_before
    );
    assert_eq!(recorded_ids(&s), vec![KICK_2.to_string()]);
    assert_eq!(s.card.outside_lib_hash(), outside_before);
    assert_eq!(tree_hash(s.library.root()), library_before);
    let contents = s.core.card_contents().unwrap();
    assert_eq!(
        contents.managed,
        vec![CardFolder {
            name: "Kit/KICK".to_string(),
            files: vec![recorded("/LIB/Kit/KICK/808 Kick 02.wav", KICK_2, 92)],
        }]
    );
}

#[test]
fn remove_refuses_anything_outside_the_managed_folder_and_changes_nothing() {
    let s = setup();
    s.upload(&[KICK]);
    let card_before = tree_hash(s.card.root());

    for stranger in [
        "/Songs/Techno Jam.m8s",
        "/LIB/../Songs/Techno Jam.m8s",
        "/LIB/sample-library.json",
        "/LIB/Kit/KICK/no such file.wav",
    ] {
        let result = s
            .core
            .remove_from_card(&paths(&["/LIB/Kit/KICK/808 Kick 01.wav", stranger]));

        assert!(
            matches!(&result, Err(Error::NotInManagedFolder(p)) if p == stranger),
            "{stranger}: {result:?}"
        );
        assert_eq!(tree_hash(s.card.root()), card_before, "{stranger}");
    }
}

#[test]
fn removing_a_missing_file_forgets_it_and_an_unrecognised_one_erases_it() {
    let s = setup();
    s.upload(&[KICK, HAT]);
    std::fs::remove_file(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav")).unwrap();
    std::fs::write(s.card.root().join("LIB/Kit/HAT/mine.wav"), b"hand placed").unwrap();
    let outside_before = s.card.outside_lib_hash();

    s.core
        .remove_from_card(&paths(&[
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/HAT/mine.wav",
        ]))
        .unwrap();

    assert_eq!(recorded_ids(&s), vec![HAT.to_string()]);
    assert!(!s.card.root().join("LIB/Kit/HAT/mine.wav").exists());
    assert_eq!(s.card.outside_lib_hash(), outside_before);
    assert_eq!(
        s.core.card_contents().unwrap().managed,
        vec![CardFolder {
            name: "Kit/HAT".to_string(),
            files: vec![recorded("/LIB/Kit/HAT/808 CH 01.wav", HAT, 60)],
        }]
    );
}

#[test]
fn the_library_marks_the_samples_on_the_card() {
    let s = setup();
    assert_eq!(s.core.samples_on_card().unwrap(), Vec::<String>::new());
    s.upload(&[KICK_2, HAT, KICK]);
    std::fs::remove_file(s.card.root().join("LIB/Kit/HAT/808 CH 01.wav")).unwrap();

    assert_eq!(
        s.core.samples_on_card().unwrap(),
        vec![KICK.to_string(), KICK_2.to_string()]
    );

    s.drives.unmount(M8);
    assert_eq!(s.core.samples_on_card().unwrap(), Vec::<String>::new());
}

#[test]
fn a_file_in_the_managed_folder_can_be_auditioned_and_nothing_else() {
    let s = setup();
    s.upload(&[KICK]);

    let file = s
        .core
        .card_preview_file("/LIB/Kit/KICK/808 Kick 01.wav")
        .unwrap();

    assert_eq!(
        std::fs::read(file).unwrap(),
        std::fs::read(s.library.root().join(KICK)).unwrap()
    );
    for stranger in ["/Samples/Mine/kick.wav", "/LIB/../Samples/Mine/kick.wav"] {
        let result = s.core.card_preview_file(stranger);
        assert!(
            matches!(&result, Err(Error::NotInManagedFolder(p)) if p == stranger),
            "{stranger}: {result:?}"
        );
    }
}
