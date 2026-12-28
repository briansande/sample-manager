//! Each Crate Uploaded into its own folder of the Managed Folder.

mod support;

use sample_library_core::{Core, LocalTime, RowSelection, SoundType, UploadSummary};
use std::cell::Cell;
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use support::{only, CardFixture, FakeDrives, LibraryFixture, WavFormat, CLUSTER, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";
const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";

struct Setup {
    card: CardFixture,
    drives: FakeDrives,
    core: Core,
    library: LibraryFixture,
    data: TempDir,
}

/// A scanned Library and a used Card, chosen and plugged in; no Crate yet.
fn setup(library: LibraryFixture) -> Setup {
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives.clone())).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    Setup {
        card,
        drives,
        core,
        library,
        data,
    }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn paths(summary: &UploadSummary) -> Vec<&str> {
    assert!(summary.failed.is_empty(), "{:?}", summary.failed);
    summary.added.iter().map(|f| f.card_path.as_str()).collect()
}

impl Setup {
    fn crate_of(&self, name: &str, samples: &[&str]) -> i64 {
        let id = self.core.create_crate(name).unwrap().id;
        self.core.add_to_crate(id, &ids(samples)).unwrap();
        id
    }

    fn on_card(&self, card_path: &str) -> PathBuf {
        self.card.root().join(card_path.trim_start_matches('/'))
    }

    /// The Card path and Sample of every file in the Record file itself.
    fn recorded(&self) -> Vec<(String, String)> {
        let bytes = fs::read(self.on_card("/LIB/sample-library.json")).unwrap();
        let record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
        let mut files: Vec<_> = record["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (text(&f["card_path"]), text(&f["sample_id"])))
            .collect();
        files.sort();
        files
    }

    /// The folder the Crate list gives for the Crate of this name.
    fn listed_folder(&self, name: &str) -> Option<String> {
        let crates = self.core.list_crates().unwrap();
        crates.into_iter().find(|c| c.name == name).unwrap().folder
    }

    /// The folder a new Crate of this name is Uploaded into.
    fn folder_for(&self, name: &str) -> String {
        let id = self.crate_of(name, &[KICK]);
        let summary = self.core.upload(id).unwrap();
        let path = paths(&summary)[0].to_string();
        assert!(self.on_card(&path).is_file(), "{path}");
        let folder = path
            .strip_prefix("/LIB/")
            .and_then(|p| p.strip_suffix("/KICK/808 Kick 01.wav"));
        folder.unwrap_or_else(|| panic!("{path}")).to_string()
    }
}

#[test]
fn a_sample_in_two_crates_has_a_file_in_each_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, HAT]);
    let live = s.crate_of("Live", &[KICK]);
    s.core.upload(kit).unwrap();

    let summary = s.core.upload(live).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Live/KICK/808 Kick 01.wav"]);
    assert!(summary.skipped.is_empty());
    let on_card = [
        ("/LIB/Kit/HAT/808 CH 01.wav", HAT),
        ("/LIB/Kit/KICK/808 Kick 01.wav", KICK),
        ("/LIB/Live/KICK/808 Kick 01.wav", KICK),
    ];
    for (path, _) in on_card {
        assert!(s.on_card(path).is_file(), "{path}");
    }
    assert_eq!(
        s.recorded(),
        on_card.map(|(path, id)| (path.to_string(), id.to_string()))
    );
    assert!(!s.on_card("/LIB/Live/HAT").exists());

    for id in [kit, live] {
        assert!(paths(&s.core.upload(id).unwrap()).is_empty());
    }
}

#[test]
fn both_files_stay_recorded_when_the_second_upload_is_interrupted() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    let live = s.crate_of("Live", &[KICK, KICK_2]);
    s.core.upload(kit).unwrap();
    let job = s.core.start_upload(live).unwrap().in_batches_of(1);
    let crash = AssertUnwindSafe(|| job.run(|_| panic!("the simulated crash")));
    assert!(catch_unwind(crash).is_err());

    assert_eq!(s.core.preview_upload(kit).unwrap().to_copy, 0);
    let summary = s.core.upload(live).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Live/KICK/808 Kick 02.wav"]);
    assert_eq!(
        s.recorded(),
        [
            ("/LIB/Kit/KICK/808 Kick 01.wav", KICK),
            ("/LIB/Live/KICK/808 Kick 01.wav", KICK),
            ("/LIB/Live/KICK/808 Kick 02.wav", KICK_2),
        ]
        .map(|(path, id)| (path.to_string(), id.to_string()))
    );
}

#[test]
fn a_missing_file_goes_back_to_its_path_in_that_crates_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.upload(kit).unwrap();
    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();
    let live = s.crate_of("Live", &[KICK]);
    s.core.upload(live).unwrap();
    fs::remove_file(s.on_card("/LIB/Kit/KICK/808 Kick 01.wav")).unwrap();

    let summary = s.core.upload(kit).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Kit/KICK/808 Kick 01.wav"]);
    assert!(paths(&s.core.upload(live).unwrap()).is_empty());
    assert_eq!(
        s.recorded(),
        [
            ("/LIB/Kit/KICK/808 Kick 01.wav", KICK),
            ("/LIB/Live/PERC/808 Kick 01.wav", KICK),
        ]
        .map(|(path, id)| (path.to_string(), id.to_string()))
    );
}

#[test]
fn a_sample_taken_out_of_a_crate_stays_in_its_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, HAT]);
    s.core.upload(kit).unwrap();
    s.core.remove_from_crate(kit, &ids(&[KICK])).unwrap();

    assert!(paths(&s.core.upload(kit).unwrap()).is_empty());

    assert!(s.on_card("/LIB/Kit/KICK/808 Kick 01.wav").is_file());
    assert_eq!(s.recorded().len(), 2);
}

#[test]
fn the_space_needed_counts_the_copies_in_a_new_crates_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, HAT]);
    s.core.upload(kit).unwrap();
    let live = s.crate_of("Live", &[KICK, HAT]);

    let preview = s.core.preview_upload(live).unwrap();

    assert_eq!((preview.to_copy, preview.skipped), (2, 0));
    // Two files, the Live, KICK and HAT folders, the Record file and the list
    // of additions beside it.
    assert_eq!(preview.bytes_needed, 7 * CLUSTER);
}

#[test]
fn a_sample_is_on_the_card_once_while_any_crate_folder_holds_it() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, HAT]);
    let live = s.crate_of("Live", &[KICK]);
    s.core.upload(kit).unwrap();
    s.core.upload(live).unwrap();
    let pack = "Vendor/808 From Mars";

    assert_eq!(s.core.samples_on_card().unwrap(), ids(&[HAT, KICK]));
    assert_eq!(s.core.packs_on_card().unwrap()[pack], 2);

    s.core
        .remove_from_card(&ids(&["/LIB/Kit/KICK/808 Kick 01.wav"]))
        .unwrap();
    assert_eq!(s.core.samples_on_card().unwrap(), ids(&[HAT, KICK]));
    assert_eq!(s.core.packs_on_card().unwrap()[pack], 2);

    s.core
        .remove_from_card(&ids(&["/LIB/Live/KICK/808 Kick 01.wav"]))
        .unwrap();
    assert_eq!(s.core.samples_on_card().unwrap(), ids(&[HAT]));
}

#[test]
fn a_crate_marks_only_the_samples_in_its_own_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, HAT]);
    let live = s.crate_of("Live", &[KICK, KICK_2]);
    let kit_2 = s.crate_of("Kit 2", &[KICK]);
    let marked = |id| s.core.crate_samples_on_card(id).unwrap();
    s.core.upload(kit).unwrap();

    assert_eq!(marked(kit), ids(&[HAT, KICK]));
    assert!(marked(live).is_empty());
    assert!(marked(kit_2).is_empty());

    s.core.upload(live).unwrap();
    fs::remove_file(s.on_card("/LIB/Live/KICK/808 Kick 02.wav")).unwrap();
    assert_eq!(marked(live), ids(&[KICK]));

    s.drives.unmount(M8);
    assert!(marked(kit).is_empty());
}

#[test]
fn names_the_card_cannot_hold_get_a_safe_folder() {
    let s = setup(LibraryFixture::typical());
    for (name, folder) in [
        ("Techno Kit", "Techno Kit"),
        ("Drums: Live/2026?", "Drums- Live-2026-"),
        (r#"A\B*C"D<E>F|G"#, "A-B-C-D-E-F-G"),
        ("Tab\there", "Tab-here"),
        ("Wait...", "Wait"),
        ("Odd . .", "Odd"),
        ("..", "Crate"),
        ("con", "_con"),
        ("LPT1.old", "_LPT1.old"),
        ("COM¹", "_COM¹"),
        ("Console", "Console"),
        ("sample-library.json", "sample-library.json-2"),
        ("Café Été", "Café Été"),
    ] {
        assert_eq!(s.folder_for(name), folder, "{name:?}");
    }
    assert_eq!(s.folder_for(&"Long ".repeat(60)).len(), 64);
}

#[test]
fn crates_whose_names_come_out_alike_get_folders_of_their_own() {
    let s = setup(LibraryFixture::typical());

    let folders = ["A/B", "A:B", "a-b", "Été", "ÉTÉ"].map(|name| s.folder_for(name));

    assert_eq!(folders, ["A-B", "A-B-2", "a-b-3", "Été", "ÉTÉ-2"]);
    let long = "x".repeat(70);
    assert_eq!(s.folder_for(&long), "x".repeat(64));
    assert_eq!(
        s.folder_for(&format!("{long}y")),
        format!("{}-2", "x".repeat(62))
    );
}

#[test]
fn a_crate_keeps_its_folder_when_another_took_the_plain_name_first() {
    let s = setup(LibraryFixture::typical());
    let slash = s.crate_of("A/B", &[KICK]);
    let colon = s.crate_of("A:B", &[KICK]);
    s.core.upload(colon).unwrap();
    s.core.upload(slash).unwrap();
    s.core.delete_crate(colon).unwrap();
    s.core.add_to_crate(slash, &ids(&[KICK_2])).unwrap();

    let summary = s.core.upload(slash).unwrap();

    assert_eq!(paths(&summary), ["/LIB/A-B-2/KICK/808 Kick 02.wav"]);
}

#[test]
fn a_file_placed_by_hand_where_the_folder_would_go_is_left_alone() {
    let s = setup(LibraryFixture::typical());
    fs::create_dir_all(s.on_card("/LIB")).unwrap();
    fs::write(s.on_card("/LIB/Kit"), b"mine").unwrap();

    assert_eq!(s.folder_for("Kit"), "Kit-2");

    assert_eq!(fs::read(s.on_card("/LIB/Kit")).unwrap(), b"mine");
}

#[test]
fn planning_an_upload_does_not_fix_the_folder() {
    let s = setup(LibraryFixture::typical());
    let first = s.crate_of("A/B", &[KICK]);
    s.core.preview_upload(first).unwrap();
    let empty = s.crate_of("A?B", &[]);
    s.core.upload(empty).unwrap();

    assert_eq!(s.folder_for("A:B"), "A-B");
}

#[test]
fn a_catalog_from_before_crates_had_folders_still_uploads() {
    let library = LibraryFixture::typical();
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let open = || Core::open_with_drives(data.path(), Box::new(drives.clone())).unwrap();
    let core = open();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &ids(&[KICK])).unwrap();
    drop(core);
    rusqlite::Connection::open(data.path().join("catalog.sqlite"))
        .unwrap()
        .execute_batch("ALTER TABLE crates DROP COLUMN folder")
        .unwrap();

    let summary = open().upload(kit).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Kit/KICK/808 Kick 01.wav"]);
}

/// SQLite gives a new Crate the id of the last one deleted.
#[test]
fn a_new_crate_does_not_get_a_deleted_crates_folder_with_its_id() {
    let s = setup(LibraryFixture::typical());
    let old = s.crate_of("Old", &[KICK]);
    s.core.upload(old).unwrap();
    s.core.delete_crate(old).unwrap();
    let new = s.crate_of("New", &[KICK]);
    assert_eq!(new, old);

    let summary = s.core.upload(new).unwrap();

    assert_eq!(paths(&summary), ["/LIB/New/KICK/808 Kick 01.wav"]);
}

#[test]
fn a_restored_crate_carries_on_in_its_folder() {
    let s = setup(LibraryFixture::typical());
    let backups = tempfile::tempdir().unwrap();
    s.core.set_backup_folder(backups.path()).unwrap();
    let slash = s.crate_of("A/B", &[KICK]);
    s.crate_of("Kit", &[KICK]);
    let now = |text| LocalTime::parse(text).unwrap();
    let before_any_upload = s.core.back_up_now(&now("2026-07-01 09:00:00")).unwrap();
    s.core.upload(slash).unwrap();
    let colon = s.crate_of("A:B", &[KICK]);
    s.core.upload(colon).unwrap();
    s.core.delete_crate(slash).unwrap();
    let backup = s.core.back_up_now(&now("2026-07-01 10:00:00")).unwrap();
    let to_copy = |name: &str| {
        let crates = s.core.list_crates().unwrap();
        let id = crates.iter().find(|c| c.name == name).unwrap().id;
        s.core.preview_upload(id).unwrap().to_copy
    };
    let kit = s.core.list_crates().unwrap();
    let kit = kit.iter().find(|c| c.name == "Kit").unwrap().id;
    s.core.upload(kit).unwrap();

    s.core
        .restore(&backup, &now("2026-07-01 11:00:00"))
        .unwrap();
    assert_eq!((to_copy("A:B"), to_copy("Kit")), (0, 0));

    s.core
        .restore(&before_any_upload, &now("2026-07-01 12:00:00"))
        .unwrap();
    assert_eq!((to_copy("A/B"), to_copy("Kit")), (0, 0));
}

#[test]
fn a_backup_with_a_folder_no_upload_could_have_made_is_refused() {
    let s = setup(LibraryFixture::typical());
    let backups = tempfile::tempdir().unwrap();
    s.core.set_backup_folder(backups.path()).unwrap();
    for name in ["Kit", "Live"] {
        let id = s.crate_of(name, &[KICK]);
        s.core.upload(id).unwrap();
    }
    let now = LocalTime::parse("2026-07-01 09:00:00").unwrap();
    let backup = s.core.back_up_now(&now).unwrap();
    let text = fs::read_to_string(&backup).unwrap();
    assert!(text.contains(r#""folder": "Live""#), "{text}");

    for folder in ["..", "../Songs", "KIT", ""] {
        let edited = text.replace(r#""folder": "Live""#, &format!(r#""folder": "{folder}""#));
        fs::write(&backup, edited).unwrap();
        assert!(s.core.restore(&backup, &now).is_err(), "{folder:?}");
    }
}

#[test]
fn a_renamed_crate_keeps_uploading_into_its_first_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.upload(kit).unwrap();
    s.core.rename_crate(kit, "Techno Kit").unwrap();
    s.core.add_to_crate(kit, &ids(&[KICK_2])).unwrap();

    let summary = s.core.upload(kit).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Kit/KICK/808 Kick 02.wav"]);
    assert_eq!(summary.skipped, ids(&[KICK]));
    assert!(!s.on_card("/LIB/Techno Kit").exists());
}

#[test]
fn a_crate_renamed_before_its_first_upload_gets_a_folder_of_its_new_name() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.preview_upload(kit).unwrap();
    s.core.rename_crate(kit, "Techno Kit").unwrap();

    let summary = s.core.upload(kit).unwrap();

    assert_eq!(paths(&summary), ["/LIB/Techno Kit/KICK/808 Kick 01.wav"]);
}

/// Upload every Crate, but once `files` are copied do `meanwhile`, then cancel.
fn upload_cancelled_after(s: &Setup, files: usize, meanwhile: impl Fn()) -> UploadSummary {
    let job = s.core.start_upload_all().unwrap();
    let done = Cell::new(0);
    let ended = job.run_until(
        |p| done.set(p.files_done),
        || {
            if done.get() == files {
                meanwhile();
            }
            done.get() == files
        },
    );
    s.core.finish_upload(ended).unwrap()
}

#[test]
fn an_upload_that_puts_nothing_in_a_crates_folder_does_not_fix_it() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    let live = s.crate_of("Live", &[KICK, KICK_2]);

    let summary = upload_cancelled_after(&s, 1, || {});

    assert!(summary.cancelled);
    assert_eq!(s.listed_folder("Kit").unwrap(), "Kit");
    assert_eq!(s.listed_folder("Live"), None);
    s.core.rename_crate(kit, "Techno Kit").unwrap();
    s.core.rename_crate(live, "Live Set").unwrap();
    assert!(paths(&s.core.upload(kit).unwrap()).is_empty());
    assert_eq!(
        paths(&s.core.upload(live).unwrap()),
        [
            "/LIB/Live Set/KICK/808 Kick 01.wav",
            "/LIB/Live Set/KICK/808 Kick 02.wav",
        ]
    );
}

#[test]
fn an_upload_whose_every_file_fails_does_not_fix_the_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    fs::remove_file(s.library.root().join(KICK)).unwrap();

    let summary = s.core.upload(kit).unwrap();

    assert_eq!(summary.failed.len(), 1);
    assert_eq!(s.listed_folder("Kit"), None);
}

#[test]
fn an_upload_that_cannot_start_copying_does_not_fix_the_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    let job = s.core.start_upload(kit).unwrap();
    fs::write(s.on_card("/LIB"), b"in the way").unwrap();

    assert!(s.core.finish_upload(job.run(|_| {})).is_err());

    assert_eq!(s.listed_folder("Kit"), None);
}

#[test]
fn a_folder_fixed_before_an_upload_stays_fixed_when_that_puts_nothing_in_it() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.upload(kit).unwrap();
    s.core
        .remove_from_card(&ids(&["/LIB/Kit/KICK/808 Kick 01.wav"]))
        .unwrap();

    let summary = upload_cancelled_after(&s, 0, || {});

    assert!(summary.cancelled);
    assert_eq!(s.listed_folder("Kit").unwrap(), "Kit");
}

#[test]
fn a_new_crate_keeps_a_folder_that_already_holds_its_samples() {
    let s = setup(LibraryFixture::typical());
    let old = s.crate_of("Kit", &[KICK]);
    s.core.upload(old).unwrap();
    s.core.delete_crate(old).unwrap();
    s.crate_of("Kit", &[KICK, KICK_2]);

    let summary = upload_cancelled_after(&s, 0, || {});

    assert_eq!(summary.skipped, ids(&[KICK]));
    assert_eq!(s.listed_folder("Kit").unwrap(), "Kit");
}

#[test]
fn a_crate_renamed_during_its_first_upload_keeps_the_folder_its_files_are_in() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, KICK_2]);

    upload_cancelled_after(&s, 1, || s.core.rename_crate(kit, "Techno Kit").unwrap());

    assert_eq!(s.listed_folder("Techno Kit").unwrap(), "Kit");
    assert_eq!(
        paths(&s.core.upload(kit).unwrap()),
        ["/LIB/Kit/KICK/808 Kick 02.wav"]
    );
}

#[test]
fn a_crash_during_its_first_upload_leaves_the_crate_its_folder() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Kit", &[KICK, KICK_2]);
    let job = s.core.start_upload(kit).unwrap().in_batches_of(1);
    let crash = AssertUnwindSafe(|| job.run(|_| panic!("the simulated crash")));
    assert!(catch_unwind(crash).is_err());

    let reopened = Core::open_with_drives(s.data.path(), Box::new(s.drives.clone())).unwrap();
    reopened.rename_crate(kit, "Techno Kit").unwrap();

    assert_eq!(
        paths(&reopened.upload(kit).unwrap()),
        ["/LIB/Kit/KICK/808 Kick 02.wav"]
    );
}

/// The Restored Crate has the id of the one being Uploaded, and files on the Card.
#[test]
fn an_upload_leaves_alone_the_folder_of_a_crate_restored_while_it_runs() {
    let s = setup(LibraryFixture::typical());
    let backups = tempfile::tempdir().unwrap();
    s.core.set_backup_folder(backups.path()).unwrap();
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.upload(kit).unwrap();
    let now = LocalTime::parse("2026-07-01 09:00:00").unwrap();
    let backup = s.core.back_up_now(&now).unwrap();
    s.core.delete_crate(kit).unwrap();
    assert_eq!(s.crate_of("Live", &[KICK]), kit);

    upload_cancelled_after(&s, 0, || {
        s.core.restore(&backup, &now).unwrap();
    });

    assert_eq!(s.listed_folder("Kit").unwrap(), "Kit");
}

#[test]
fn a_new_crate_with_a_renamed_crates_old_name_gets_another_folder() {
    let s = setup(LibraryFixture::typical());
    let first = s.crate_of("Kit", &[KICK]);
    s.core.upload(first).unwrap();
    s.core.rename_crate(first, "Techno Kit").unwrap();

    assert_eq!(s.folder_for("Kit"), "Kit-2");
}

#[test]
fn a_crate_is_listed_with_its_folder_once_uploaded() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Drums/Live", &[KICK]);
    assert_eq!(s.listed_folder("Drums/Live"), None);

    s.core.upload(kit).unwrap();
    assert_eq!(s.listed_folder("Drums/Live").unwrap(), "Drums-Live");

    s.core.rename_crate(kit, "Techno Kit").unwrap();
    assert_eq!(s.listed_folder("Techno Kit").unwrap(), "Drums-Live");
}

#[test]
fn an_upload_preview_names_the_folder_before_and_after_a_rename() {
    let s = setup(LibraryFixture::typical());
    let kit = s.crate_of("Drums/Live", &[KICK]);
    let folder = || s.core.preview_upload(kit).unwrap().folder.unwrap();
    assert_eq!(folder(), "Drums-Live");

    s.core.upload(kit).unwrap();
    s.core.rename_crate(kit, "Techno Kit").unwrap();

    assert_eq!(folder(), "Drums-Live");
}

#[test]
fn a_backup_keeps_a_renamed_crates_folder() {
    let s = setup(LibraryFixture::typical());
    let backups = tempfile::tempdir().unwrap();
    s.core.set_backup_folder(backups.path()).unwrap();
    let kit = s.crate_of("Kit", &[KICK]);
    s.core.upload(kit).unwrap();
    s.core.rename_crate(kit, "Techno Kit").unwrap();
    let now = LocalTime::parse("2026-07-01 09:00:00").unwrap();
    let backup = s.core.back_up_now(&now).unwrap();
    s.core.delete_crate(kit).unwrap();

    s.core.restore(&backup, &now).unwrap();
    assert_eq!(s.listed_folder("Techno Kit").unwrap(), "Kit");

    let mut from_before: serde_json::Value =
        serde_json::from_slice(&fs::read(&backup).unwrap()).unwrap();
    let saved = from_before["choices"]["crates"][0].as_object_mut().unwrap();
    assert_eq!(saved.remove("folder").unwrap(), "Kit");
    fs::write(&backup, from_before.to_string()).unwrap();
    s.core.restore(&backup, &now).unwrap();
    assert_eq!(s.listed_folder("Techno Kit"), None);
}

/// The names of the note Samples of a Multisample that is not joined, being of
/// toms, Uploaded in one Crate.
fn note_names(folder: &str, names: &[&str]) -> Vec<String> {
    let library = names.iter().fold(LibraryFixture::empty(), |lib, name| {
        lib.wav(&format!("{folder}/{name}.wav"), WavFormat::MONO_16)
    });
    let s = setup(library);
    let id = |name: &&str| format!("{folder}/{name}.wav");
    let samples: Vec<String> = names.iter().map(id).collect();
    let notes = RowSelection {
        samples: samples.clone(),
        ..RowSelection::default()
    };
    s.core.set_sound_type(&notes, Some(SoundType::Tom)).unwrap();
    let kit = s.crate_of("Kit", &[]);
    s.core.add_to_crate(kit, &samples).unwrap();
    let summary = s.core.upload(kit).unwrap();
    paths(&summary);
    samples
        .iter()
        .map(|id| {
            let file = summary.added.iter().find(|f| f.sample_id == *id).unwrap();
            file.card_path.rsplit('/').next().unwrap().to_string()
        })
        .collect()
}

#[test]
fn a_notes_card_name_ends_in_its_note() {
    assert_eq!(
        note_names(
            "V/SH5 From Mars/WAV/Bass/Fisherman",
            &[
                "0_Fisherman_SH5_C-2",
                "48_Fisherman_SH5_C2",
                "60_Fisherman_SH5_C3",
                "13_Fisherman_SH5_C#-1",
            ],
        ),
        [
            "SH5 Fisherman C-2.wav",
            "SH5 Fisherman C2.wav",
            "SH5 Fisherman C3.wav",
            "SH5 Fisherman C#-1.wav",
        ]
    );
}

#[test]
fn text_after_the_note_is_left_out_and_shortening_keeps_the_note() {
    assert_eq!(
        note_names(
            "V/101 From Mars/WAV/Bass/HoldAndSampleMe",
            &[
                "0_HoldAndSampleMe_1_SH101_C-2-NBQM",
                "48_HoldAndSampleMe_1_SH101_C2-8WN3",
                "48_HoldAndSampleMe_1_SH101_C2-V3MU",
                "60_HoldAndSampleMe_1_SH101_C3-11AA",
            ],
        ),
        [
            "101 HoldAndSampl C-2.wav",
            "101 HoldAndSample C2.wav",
            "101 HoldAndSamp C2-2.wav",
            "101 HoldAndSample C3.wav",
        ]
    );
}

#[test]
fn sets_side_by_side_keep_their_notes_before_the_suffix() {
    assert_eq!(
        note_names(
            "V/Kawaii Dreams From Mars/WAV/Bell Air",
            &[
                "0 Bell Air Kawaii C-2",
                "0 Bell Air Kawaii C-2_0001",
                "24 Bell Air Kawaii C0",
                "24 Bell Air Kawaii C0_0001",
                "60 Bell Air Kawaii C3",
                "60 Bell Air Kawaii C3_0001",
            ],
        ),
        [
            "KawaiiD Bell Air C-2.wav",
            "KawaiiD Bell A C-2-2.wav",
            "KawaiiD Bell Air C0.wav",
            "KawaiiD Bell Ai C0-2.wav",
            "KawaiiD Bell Air C3.wav",
            "KawaiiD Bell Ai C3-2.wav",
        ]
    );
}
