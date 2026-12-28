mod support;

use sample_library_core::{
    CardContents, CardFile, CardFileState, CardFolder, Core, CrateFolder, Error, FolderTotals,
    OutsideFile, SoundType,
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

    /// Upload a new Crate of these Samples.
    fn upload_crate(&self, name: &str, sample_ids: &[&str]) -> i64 {
        let id = self.core.create_crate(name).unwrap().id;
        self.core.add_to_crate(id, &paths(sample_ids)).unwrap();
        let summary = self.core.upload(id).unwrap();
        assert!(summary.failed.is_empty(), "{:?}", summary.failed);
        id
    }
}

/// The Crate "Kit"'s folder, holding these Sound Type folders.
fn kit_folder(totals: FolderTotals, folders: Vec<CardFolder>) -> CrateFolder {
    CrateFolder {
        name: "Kit".to_string(),
        crate_name: Some("Kit".to_string()),
        totals,
        folders,
    }
}

/// The totals of a folder where nothing needs attention.
fn in_order(files: usize, size: u64) -> FolderTotals {
    FolderTotals {
        files,
        size,
        ..FolderTotals::default()
    }
}

/// Crate folder, Sound Type folder and file name of everything listed, in order.
fn listed(contents: &CardContents) -> Vec<(&str, &str, &str)> {
    let mut all = Vec::new();
    for crate_folder in &contents.managed {
        for folder in &crate_folder.folders {
            for file in &folder.files {
                all.push((
                    crate_folder.name.as_str(),
                    folder.name.as_str(),
                    file.name.as_str(),
                ));
            }
        }
    }
    all
}

fn recorded(card_path: &str, sample_id: &str, size: u64) -> CardFile {
    CardFile {
        card_path: card_path.to_string(),
        name: card_path.rsplit('/').next().unwrap().to_string(),
        size,
        state: CardFileState::Present,
        sample_id: Some(sample_id.to_string()),
        origin: Some(sample_id.to_string()),
        joined: false,
        left_crate: false,
    }
}

#[test]
fn the_card_view_lists_a_crates_folder_by_sound_type_with_library_origins() {
    let s = setup();
    s.upload(&[KICK, HAT, KICK_2]);

    let contents = s.core.card_contents().unwrap();

    assert_eq!(
        contents.managed,
        vec![kit_folder(
            in_order(3, 244),
            vec![
                CardFolder {
                    name: "KICK".to_string(),
                    files: vec![
                        recorded("/LIB/Kit/KICK/808 Kick 01.wav", KICK, 92),
                        recorded("/LIB/Kit/KICK/808 Kick 02.wav", KICK_2, 92),
                    ],
                },
                CardFolder {
                    name: "HAT".to_string(),
                    files: vec![recorded("/LIB/Kit/HAT/808 CH 01.wav", HAT, 60)],
                },
            ]
        )]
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
        contents.managed[0].folders[0].files,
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
    std::fs::write(lib.join("loose.wav"), b"loose").unwrap();

    let contents = s.core.card_contents().unwrap();

    let unrecognised = |card_path: &str, size| CardFile {
        card_path: card_path.to_string(),
        name: card_path.rsplit('/').next().unwrap().to_string(),
        size,
        state: CardFileState::Unrecognised,
        sample_id: None,
        origin: None,
        joined: false,
        left_crate: false,
    };
    assert_eq!(
        contents.managed,
        vec![
            CrateFolder {
                name: String::new(),
                crate_name: None,
                totals: FolderTotals {
                    files: 1,
                    size: 5,
                    unrecognised: 1,
                    ..FolderTotals::default()
                },
                folders: vec![CardFolder {
                    name: String::new(),
                    files: vec![unrecognised("/LIB/loose.wav", 5)],
                }],
            },
            kit_folder(
                FolderTotals {
                    files: 2,
                    size: 110,
                    unrecognised: 1,
                    ..FolderTotals::default()
                },
                vec![CardFolder {
                    name: "KICK".to_string(),
                    files: vec![
                        recorded("/LIB/Kit/KICK/808 Kick 01.wav", KICK, 92),
                        unrecognised("/LIB/Kit/KICK/my kick.wav", 18),
                    ],
                }]
            ),
            CrateFolder {
                name: "Odd".to_string(),
                crate_name: None,
                totals: FolderTotals {
                    files: 1,
                    size: 5,
                    unrecognised: 1,
                    ..FolderTotals::default()
                },
                folders: vec![CardFolder {
                    name: "Deeper".to_string(),
                    files: vec![unrecognised("/LIB/Odd/Deeper/notes.txt", 5)],
                }],
            },
        ]
    );
}

/// Upper-cased as text, the two names would be the same.
#[test]
fn files_the_card_keeps_apart_are_listed_and_removed_apart() {
    let s = setup();
    let folder = s.card.root().join("LIB/Mine");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["Straße.wav", "STRASSE.wav"] {
        std::fs::write(folder.join(name), b"mine").unwrap();
    }
    assert_eq!(listed(&s.core.card_contents().unwrap()).len(), 2);

    s.core
        .remove_from_card(&paths(&["/LIB/Mine/strasse.wav"]))
        .unwrap();

    assert_eq!(
        listed(&s.core.card_contents().unwrap()),
        [("Mine", "", "Straße.wav")]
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

    assert_eq!(
        listed(&contents),
        [
            ("Kit", "KICK", "808 Kick 01.wav"),
            ("Kit", "HAT", "808 CH 01.wav")
        ]
    );
    assert!(contents.managed[0].folders[0].files[0].state == CardFileState::Present);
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
        vec![kit_folder(
            in_order(1, 92),
            vec![CardFolder {
                name: "KICK".to_string(),
                files: vec![recorded("/LIB/Kit/KICK/808 Kick 02.wav", KICK_2, 92)],
            }]
        )]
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
        vec![kit_folder(
            in_order(1, 60),
            vec![CardFolder {
                name: "HAT".to_string(),
                files: vec![recorded("/LIB/Kit/HAT/808 CH 01.wav", HAT, 60)],
            }]
        )]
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

#[test]
fn a_sample_in_two_crates_is_listed_auditioned_and_removed_in_each_folder_by_itself() {
    let s = setup();
    s.upload(&[KICK, HAT]);
    s.upload_crate("Acid", &[KICK]);
    assert_eq!(
        listed(&s.core.card_contents().unwrap()),
        [
            ("Acid", "KICK", "808 Kick 01.wav"),
            ("Kit", "KICK", "808 Kick 01.wav"),
            ("Kit", "HAT", "808 CH 01.wav"),
        ]
    );
    let in_acid = "/LIB/Acid/KICK/808 Kick 01.wav";
    let in_kit = "/LIB/Kit/KICK/808 Kick 01.wav";
    let auditioned = |path| s.core.card_preview_file(path).unwrap();
    assert!(auditioned(in_acid).ends_with("Acid/KICK/808 Kick 01.wav"));
    assert!(auditioned(in_kit).ends_with("Kit/KICK/808 Kick 01.wav"));

    s.core.remove_from_card(&paths(&[in_kit])).unwrap();

    assert_eq!(
        listed(&s.core.card_contents().unwrap()),
        [
            ("Acid", "KICK", "808 Kick 01.wav"),
            ("Kit", "HAT", "808 CH 01.wav"),
        ]
    );
    assert!(s
        .card
        .root()
        .join("LIB/Acid/KICK/808 Kick 01.wav")
        .is_file());
    assert_eq!(recorded_ids(&s), [HAT, KICK]);
}

/// Each folder directly in `/LIB`, and the Crate it belongs to.
fn owners(contents: &CardContents) -> Vec<(&str, Option<&str>)> {
    contents
        .managed
        .iter()
        .map(|f| (f.name.as_str(), f.crate_name.as_deref()))
        .collect()
}

/// Card paths labelled as no longer in their folder's Crate.
fn left(s: &Setup) -> Vec<String> {
    let contents = s.core.card_contents().unwrap();
    let crate_folders = contents.managed.into_iter();
    crate_folders
        .flat_map(|crate_folder| crate_folder.folders)
        .flat_map(|folder| folder.files)
        .filter(|file| file.left_crate)
        .map(|file| file.card_path)
        .collect()
}

#[test]
fn a_folder_names_the_crate_it_belongs_to_after_a_rename() {
    let s = setup();
    s.upload(&[KICK]);
    s.core.rename_crate(s.kit, "Live Set").unwrap();
    s.upload_crate("Kit", &[KICK]);

    let contents = s.core.card_contents().unwrap();

    assert_eq!(
        owners(&contents),
        [("Kit", Some("Live Set")), ("Kit-2", Some("Kit"))]
    );
}

#[test]
fn a_deleted_crates_folder_is_still_listed_and_can_be_removed() {
    let s = setup();
    s.upload(&[KICK, HAT]);
    s.upload_crate("Live", &[KICK]);
    s.core.delete_crate(s.kit).unwrap();

    let contents = s.core.card_contents().unwrap();
    assert_eq!(owners(&contents), [("Kit", None), ("Live", Some("Live"))]);
    assert_eq!(left(&s), Vec::<String>::new());
    s.core
        .remove_from_card(&paths(&[
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/HAT/808 CH 01.wav",
        ]))
        .unwrap();

    assert_eq!(
        listed(&s.core.card_contents().unwrap()),
        [("Live", "KICK", "808 Kick 01.wav")]
    );
    assert_eq!(recorded_ids(&s), [KICK]);
}

#[test]
fn a_deleted_crates_folder_is_not_a_new_crates_until_that_is_uploaded() {
    let s = setup();
    s.upload(&[KICK, HAT]);
    s.core.delete_crate(s.kit).unwrap();
    let new = s.core.create_crate("Kit").unwrap().id;

    assert_eq!(owners(&s.core.card_contents().unwrap()), [("Kit", None)]);
    assert_eq!(left(&s), Vec::<String>::new());

    s.core.add_to_crate(new, &paths(&[KICK])).unwrap();
    s.core.upload(new).unwrap();

    assert_eq!(
        owners(&s.core.card_contents().unwrap()),
        [("Kit", Some("Kit"))]
    );
    assert_eq!(left(&s), ["/LIB/Kit/HAT/808 CH 01.wav"]);
}

#[test]
fn a_file_whose_sample_left_the_crate_is_labelled_and_stays_on_the_card() {
    let s = setup();
    s.upload(&[KICK, KICK_2, HAT]);
    s.upload_crate("Live", &[KICK]);
    std::fs::write(s.card.root().join("LIB/Kit/KICK/mine.wav"), b"mine").unwrap();
    std::fs::remove_file(s.card.root().join("LIB/Kit/HAT/808 CH 01.wav")).unwrap();
    assert_eq!(left(&s), Vec::<String>::new());

    s.core
        .remove_from_crate(s.kit, &paths(&[KICK, HAT]))
        .unwrap();
    s.core.upload(s.kit).unwrap();

    assert_eq!(
        left(&s),
        [
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/HAT/808 CH 01.wav"
        ]
    );
    assert!(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav").is_file());
    assert_eq!(recorded_ids(&s).len(), 4);
}

#[test]
fn a_sample_the_last_rescan_did_not_find_has_not_left_its_crate() {
    let s = setup();
    s.upload(&[KICK_2, HAT]);
    std::fs::remove_file(s.library.root().join(KICK_2)).unwrap();
    s.core.rescan().unwrap();
    assert!(s.core.crate_samples(s.kit).unwrap()[1].sample.is_none());

    assert_eq!(left(&s), Vec::<String>::new());
}

#[test]
fn a_folders_totals_count_what_needs_attention_and_only_the_space_taken_on_the_card() {
    let s = setup();
    s.upload(&[KICK, KICK_2, HAT]);
    let kit = s.card.root().join("LIB/Kit");
    std::fs::write(kit.join("KICK/mine.wav"), b"mine").unwrap();
    std::fs::remove_file(kit.join("HAT/808 CH 01.wav")).unwrap();
    s.core
        .remove_from_crate(s.kit, &paths(&[KICK, HAT]))
        .unwrap();

    let contents = s.core.card_contents().unwrap();

    assert_eq!(
        contents.managed[0].totals,
        FolderTotals {
            files: 4,
            size: 188,
            missing: 1,
            unrecognised: 1,
            left_crate: 2,
        }
    );
}
