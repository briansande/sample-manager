mod support;

use sample_library_core::{
    BackupDescription, CardChoice, Core, Crate, Error, LocalTime, SoundType, Tag, TagSource,
    TagTarget,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use support::{only, tree_hash, CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};
use tempfile::TempDir;

const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const KICK_16BIT: &str = "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav";
const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";
const LEAD: &str = "Vendor/SID From Mars/WAV/Leads/Lead 01.wav";
const M8: &str = "1A2B-3C4D";
const OTHER_CARD: &str = "5555-6666";

fn at(time: &str) -> LocalTime {
    LocalTime::parse(time).unwrap()
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

/// A folder standing in for Documents, holding a core's data folder too.
struct Pc {
    dir: TempDir,
    drives: FakeDrives,
}

impl Pc {
    fn new() -> Self {
        Pc {
            dir: tempfile::tempdir().unwrap(),
            drives: FakeDrives::default(),
        }
    }

    fn open(&self) -> Core {
        Core::open_with_drives(&self.dir.path().join("data"), Box::new(self.drives.clone()))
            .unwrap()
            .with_documents(&self.dir.path().join("Documents"))
    }

    fn backups(&self) -> PathBuf {
        self.dir.path().join("Documents/Sample Library Backups")
    }

    /// Names in the default backup folder, in order.
    fn backup_names(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.backups()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn scanned(pc: &Pc, library: &LibraryFixture) -> Core {
    let core = pc.open();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core
}

fn tag(core: &Core, name: &str, sample: &str) {
    let target = TagTarget::Samples {
        ids: ids(&[sample]),
    };
    core.add_user_tag(name, &target).unwrap();
}

fn user_tags(core: &Core, sample: &str) -> Vec<String> {
    core.get_sample_detail(sample)
        .unwrap()
        .tags
        .into_iter()
        .filter(|t| t.source == TagSource::User)
        .map(|t| t.name)
        .collect()
}

fn crates(core: &Core) -> Vec<(String, Vec<String>)> {
    core.list_crates()
        .unwrap()
        .into_iter()
        .map(|c: Crate| {
            let members = core.crate_samples(c.id).unwrap();
            (c.name, members.into_iter().map(|m| m.id).collect())
        })
        .collect()
}

#[test]
fn a_restore_brings_back_every_kind_of_choice_and_drops_later_ones() {
    let library = LibraryFixture::typical();
    let before = tree_hash(library.root());
    let card = CardFixture::used();
    let other_card = tempfile::tempdir().unwrap();
    let pc = Pc::new();
    pc.drives.mount(M8, "M8", card.root(), GB);
    pc.drives.mount(OTHER_CARD, "OTHER", other_card.path(), GB);
    let core = scanned(&pc, &library);

    tag(&core, "Techno", KICK);
    let kit = core.create_crate("Techno Kit").unwrap();
    core.add_to_crate(kit.id, &ids(&[KICK, LEAD])).unwrap();
    core.create_crate("Empty").unwrap();
    core.check_samples(&ids(&[KICK_2])).unwrap();
    core.choose_version(KICK, KICK_16BIT).unwrap();
    core.set_sound_type(&only(LEAD), Some(SoundType::Pad))
        .unwrap();
    core.mark_pack(Path::new("Vendor/SID From Mars")).unwrap();
    core.set_skip_list(&ids(&["Maschine", "MPC*"])).unwrap();
    core.choose_card(M8).unwrap();
    core.set_preview_volume(0.12345678901234568).unwrap();
    core.set_audio_cache_limit(64 * 1024 * 1024).unwrap();

    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    assert_eq!(backup, pc.backups().join("Backup 2026-07-01 09-30-05.json"));

    let techno = TagTarget::Samples { ids: ids(&[KICK]) };
    core.remove_user_tag("Techno", &techno).unwrap();
    tag(&core, "later", KICK_2);
    core.delete_crate(kit.id).unwrap();
    let later = core.create_crate("Later").unwrap();
    core.add_to_crate(later.id, &ids(&[KICK_2])).unwrap();
    core.clear_checks().unwrap();
    core.check_samples(&ids(&[LEAD])).unwrap();
    core.choose_version(KICK, KICK).unwrap();
    core.choose_version(KICK_2, KICK_2).unwrap();
    core.set_sound_type(&only(LEAD), None).unwrap();
    core.set_sound_type(&only(KICK), Some(SoundType::Fx))
        .unwrap();
    core.unmark_pack(Path::new("Vendor/SID From Mars")).unwrap();
    core.mark_pack(Path::new("Vendor")).unwrap();
    core.set_skip_list(&ids(&["Other"])).unwrap();
    core.choose_card(OTHER_CARD).unwrap();
    core.set_preview_volume(0.9).unwrap();
    core.set_audio_cache_limit(1).unwrap();

    core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();

    assert_eq!(user_tags(&core, KICK), ["Techno"]);
    assert_eq!(user_tags(&core, KICK_2), Vec::<String>::new());
    assert_eq!(
        crates(&core),
        [
            ("Empty".to_string(), vec![]),
            ("Techno Kit".to_string(), ids(&[KICK, LEAD])),
        ]
    );
    assert_eq!(core.checked_samples().unwrap(), [KICK_2]);
    assert_eq!(core.get_sample_detail(KICK).unwrap().path, KICK_16BIT);
    let overridden = |id| core.get_sample_detail(id).unwrap().sound_type_override;
    assert_eq!(overridden(LEAD), Some(SoundType::Pad));
    assert_eq!(overridden(KICK), None);
    let settings = core.get_settings().unwrap();
    assert_eq!(settings.library_root.as_deref(), Some(library.root()));
    assert_eq!(settings.pack_folders, ["Vendor/SID From Mars"]);
    assert_eq!(settings.skip_list, ["Maschine", "MPC*"]);
    assert_eq!(settings.preview_volume, 0.12345678901234568);
    assert_eq!(settings.audio_cache_limit, 64 * 1024 * 1024);
    assert_eq!(
        settings.card,
        Some(CardChoice {
            volume_id: M8.to_string(),
            label: "M8".to_string()
        })
    );
    assert_eq!(tree_hash(library.root()), before);
    assert_eq!(fs::read_dir(other_card.path()).unwrap().count(), 0);
}

#[test]
fn a_backup_restored_into_a_new_catalog_applies_after_a_rescan() {
    let library = LibraryFixture::typical();
    let old = Pc::new();
    let core = scanned(&old, &library);
    tag(&core, "Techno", KICK);
    core.choose_version(KICK, KICK_16BIT).unwrap();
    core.set_sound_type(&only(LEAD), Some(SoundType::Pad))
        .unwrap();
    core.check_samples(&ids(&[LEAD])).unwrap();
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &ids(&[KICK])).unwrap();
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();

    let new = Pc::new();
    let core = new.open();
    let outcome = core.restore(&backup, &at("2026-07-02 08:00:00")).unwrap();
    assert!(outcome.rescan_needed);
    core.rescan().unwrap();

    assert_eq!(user_tags(&core, KICK), ["Techno"]);
    let kick = core.get_sample_detail(KICK).unwrap();
    assert_eq!(kick.path, KICK_16BIT);
    let lead = core.get_sample_detail(LEAD).unwrap();
    assert_eq!(lead.sound_type, SoundType::Pad);
    assert_eq!(core.checked_samples().unwrap(), [LEAD]);
    assert_eq!(crates(&core), [("Kit".to_string(), ids(&[KICK]))]);
}

#[test]
fn choices_for_samples_not_in_the_library_survive_a_backup_and_restore() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    tag(&core, "Techno", LEAD);
    core.check_samples(&ids(&[LEAD])).unwrap();
    core.set_sound_type(&only(LEAD), Some(SoundType::Pad))
        .unwrap();
    core.choose_version(LEAD, LEAD).unwrap();
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &ids(&[LEAD])).unwrap();
    let file = library.root().join(LEAD);
    let wav = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    core.rescan().unwrap();
    assert_eq!(core.checked_samples().unwrap(), Vec::<String>::new());

    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    let new = Pc::new();
    let core = new.open();
    core.restore(&backup, &at("2026-07-02 08:00:00")).unwrap();
    core.rescan().unwrap();
    assert_eq!(crates(&core), [("Kit".to_string(), ids(&[LEAD]))]);

    fs::write(&file, wav).unwrap();
    core.rescan().unwrap();
    assert_eq!(user_tags(&core, LEAD), ["Techno"]);
    assert_eq!(core.checked_samples().unwrap(), [LEAD]);
    let lead = core.get_sample_detail(LEAD).unwrap();
    assert_eq!(lead.sound_type_override, Some(SoundType::Pad));
}

#[test]
fn a_backup_holds_no_auto_tags_or_scan_results() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    tag(&core, "Techno", KICK);
    let auto_tagged = core.get_sample_detail(KICK).unwrap().tags;
    assert!(auto_tagged.contains(&Tag {
        name: "kick".to_string(),
        source: TagSource::Auto
    }));

    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();

    let text = fs::read_to_string(backup).unwrap();
    assert!(text.contains("Techno"));
    assert!(!text.contains("\"kick\""));
    assert!(!text.contains("Kick 02"));
    assert!(!text.contains("KICK"));
}

#[test]
fn a_setting_absent_from_the_backup_returns_to_its_default() {
    let library = LibraryFixture::typical();
    let card = CardFixture::used();
    let pc = Pc::new();
    pc.drives.mount(M8, "M8", card.root(), GB);
    let core = pc.open();
    let defaults = core.get_settings().unwrap();
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.set_skip_list(&[]).unwrap();
    core.choose_card(M8).unwrap();
    core.set_preview_volume(0.1).unwrap();
    core.set_audio_cache_limit(1).unwrap();

    let outcome = core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();

    assert_eq!(core.get_settings().unwrap(), defaults);
    assert_eq!(defaults.library_root, None);
    assert_eq!(defaults.card, None);
    assert_eq!(defaults.preview_volume, 0.8);
    assert_eq!(core.list_samples().unwrap(), vec![]);
    assert!(outcome.rescan_needed);
}

#[test]
fn an_empty_skip_list_is_restored_as_empty_rather_than_the_default() {
    let pc = Pc::new();
    let core = pc.open();
    core.set_skip_list(&[]).unwrap();
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    core.set_skip_list(&ids(&["Maschine"])).unwrap();

    core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();

    assert_eq!(core.get_settings().unwrap().skip_list, ids(&[]));
}

#[test]
fn restoring_another_library_root_drops_the_samples_until_the_next_rescan() {
    let library = LibraryFixture::typical();
    let other = LibraryFixture::empty().wav("V/P/Snare.wav", WavFormat::MONO_16);
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    core.set_library_root(other.root()).unwrap();
    core.rescan().unwrap();

    let outcome = core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();

    assert!(outcome.rescan_needed);
    assert_eq!(core.list_samples().unwrap(), vec![]);
    core.rescan().unwrap();
    assert_eq!(core.list_samples().unwrap().len(), 5);
}

#[test]
fn a_rescan_is_needed_only_if_the_root_pack_marks_or_skip_list_changed() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    let needed = |second| {
        let now = at(&format!("2026-07-01 10:00:0{second}"));
        core.restore(&backup, &now).unwrap().rescan_needed
    };

    tag(&core, "Techno", KICK);
    core.set_preview_volume(0.1).unwrap();
    assert!(!needed(1));
    assert_eq!(core.list_samples().unwrap().len(), 5);

    core.mark_pack(Path::new("Vendor")).unwrap();
    assert!(needed(2));
    core.set_skip_list(&[]).unwrap();
    assert!(needed(3));
    assert!(!needed(4));
}

#[test]
fn a_restore_first_backs_up_the_current_choices() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    tag(&core, "later", KICK);

    let outcome = core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();
    assert_eq!(
        outcome.previous,
        pc.backups()
            .join("Backup 2026-07-01 10-00-00 (before restore).json")
    );
    assert_eq!(user_tags(&core, KICK), ids(&[]));

    core.restore(&outcome.previous, &at("2026-07-01 10:05:00"))
        .unwrap();
    assert_eq!(user_tags(&core, KICK), ["later"]);
}

#[test]
fn a_restore_changes_nothing_if_the_current_choices_cannot_be_backed_up() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    let elsewhere = pc.dir.path().join("kept.json");
    fs::copy(&backup, &elsewhere).unwrap();
    fs::remove_dir_all(pc.backups()).unwrap();
    fs::write(pc.backups(), "a file where the folder should be").unwrap();
    tag(&core, "later", KICK);

    let refused = core.restore(&elsewhere, &at("2026-07-01 10:00:00"));

    assert!(matches!(refused, Err(Error::RestoreNotBackedUp(_))));
    assert_eq!(user_tags(&core, KICK), ["later"]);
}

#[test]
fn a_damaged_unrelated_or_newer_file_is_refused_and_changes_nothing() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    tag(&core, "Techno", KICK);
    core.create_crate("Kit").unwrap();
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();
    let text = fs::read_to_string(&backup).unwrap();
    tag(&core, "later", KICK);
    let file = pc.dir.path().join("picked.json");
    let now = at("2026-07-01 10:00:00");

    let changed = |from: &str, to: &str| {
        assert!(text.contains(from), "{from} is not in {text}");
        text.replace(from, to).into_bytes()
    };
    for bytes in [
        Vec::new(),
        text.as_bytes()[..text.len() / 2].to_vec(),
        br#"{"tags": [], "crates": []}"#.to_vec(),
        support::wav_bytes(WavFormat::MONO_16, 8),
        changed("sample-library-backup", "something-else"),
        changed("\"checks\"", "\"chocks\""),
        changed("2026-07-01 09:30:05", "yesterday"),
        changed("\"name\": \"Kit\"", "\"name\": \" \""),
        changed(
            "\"crates\": [",
            r#""crates": [{"name": "KIT", "samples": []},"#,
        ),
    ] {
        fs::write(&file, &bytes).unwrap();
        let shown = String::from_utf8_lossy(&bytes);
        let restored = core.restore(&file, &now);
        assert!(matches!(restored, Err(Error::BadBackup(..))), "{shown}");
        let described = Core::describe_backup(&file);
        assert!(matches!(described, Err(Error::BadBackup(..))), "{shown}");
    }

    // A newer version may hold anything beside its version number.
    let newer = br#"{"format": "sample-library-backup", "version": 2, "new": true}"#;
    fs::write(&file, newer).unwrap();
    let restored = core.restore(&file, &now);
    assert!(matches!(restored, Err(Error::NewerBackup(_))));
    let described = Core::describe_backup(&file);
    assert!(matches!(described, Err(Error::NewerBackup(_))));

    assert_eq!(user_tags(&core, KICK), ["Techno", "later"]);
    assert_eq!(pc.backup_names(), ["Backup 2026-07-01 09-30-05.json"]);
}

#[test]
fn a_backup_is_described_by_its_date_and_what_it_holds() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    tag(&core, "Techno", KICK);
    tag(&core, "Dark", KICK);
    tag(&core, "Dark", LEAD);
    core.create_crate("Empty").unwrap();
    core.check_samples(&ids(&[KICK, KICK_2, LEAD])).unwrap();
    core.choose_version(KICK, KICK_16BIT).unwrap();
    core.set_sound_type(&only(LEAD), Some(SoundType::Pad))
        .unwrap();
    core.mark_pack(Path::new("Vendor")).unwrap();
    let backup = core.back_up_now(&at("2026-07-01 09:30:05")).unwrap();

    assert_eq!(
        Core::describe_backup(&backup).unwrap(),
        BackupDescription {
            created: at("2026-07-01 09:30:05"),
            tagged_samples: 2,
            crates: 1,
            checks: 3,
            chosen_versions: 1,
            sound_types: 1,
            pack_folders: 1,
            library_root: Some(library.root().to_path_buf()),
        }
    );
}

#[test]
fn a_backup_never_overwrites_another() {
    let pc = Pc::new();
    let core = pc.open();
    let now = at("2026-07-01 09:30:05");
    core.back_up_now(&now).unwrap();
    core.create_crate("Kit").unwrap();
    let second = core.back_up_now(&now).unwrap();

    assert_eq!(
        pc.backup_names(),
        [
            "Backup 2026-07-01 09-30-05 2.json",
            "Backup 2026-07-01 09-30-05.json"
        ]
    );
    assert_eq!(Core::describe_backup(&second).unwrap().crates, 1);
}

#[test]
fn opening_twice_in_a_day_makes_one_automatic_backup() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();

    let first = core.back_up_if_due(&at("2026-07-01 09:30:05")).unwrap();
    assert_eq!(
        first,
        Some(
            pc.backups()
                .join("Backup 2026-07-01 09-30-05 (automatic).json")
        )
    );
    core.create_crate("Later that day").unwrap();
    let second = core.back_up_if_due(&at("2026-07-01 23:59:59")).unwrap();
    assert_eq!(second, None);
    let next_day = core.back_up_if_due(&at("2026-07-02 00:00:00")).unwrap();
    assert!(next_day.is_some());
    assert_eq!(pc.backup_names().len(), 2);
}

#[test]
fn unchanged_choices_make_no_automatic_backup() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();
    core.back_up_if_due(&at("2026-07-01 09:00:00")).unwrap();

    let unchanged = core.back_up_if_due(&at("2026-07-02 09:00:00")).unwrap();
    assert_eq!(unchanged, None);

    core.set_preview_volume(0.3).unwrap();
    // Only automatic Backups count, so this one doesn't stand in for today's.
    core.back_up_now(&at("2026-07-03 08:00:00")).unwrap();
    let changed = core.back_up_if_due(&at("2026-07-03 09:00:00")).unwrap();
    assert!(changed.is_some());
}

#[test]
fn column_widths_are_not_backed_up_and_a_restore_leaves_them_alone() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();
    let backup = core
        .back_up_if_due(&at("2026-07-01 09:00:00"))
        .unwrap()
        .unwrap();

    let wide = BTreeMap::from([("name".to_string(), 420)]);
    core.set_column_widths(&wide).unwrap();
    let due = core.back_up_if_due(&at("2026-07-02 09:00:00")).unwrap();
    assert_eq!(due, None);

    core.restore(&backup, &at("2026-07-02 10:00:00")).unwrap();
    assert_eq!(core.get_settings().unwrap().column_widths, wide);
}

#[test]
fn a_catalog_with_no_sample_crate_or_pack_choices_makes_no_automatic_backup() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    let core = scanned(&pc, &library);
    core.set_preview_volume(0.3).unwrap();
    core.set_skip_list(&[]).unwrap();

    let none = core.back_up_if_due(&at("2026-07-01 09:00:00")).unwrap();
    assert_eq!(none, None);
    assert_eq!(pc.backup_names(), ids(&[]));

    core.mark_pack(Path::new("Vendor")).unwrap();
    let marked = core.back_up_if_due(&at("2026-07-01 10:00:00")).unwrap();
    assert!(marked.is_some());
}

#[test]
fn an_eleventh_automatic_backup_deletes_only_the_oldest_automatic_one() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();
    let manual = core.back_up_now(&at("2026-05-01 09:00:00")).unwrap();
    core.restore(&manual, &at("2026-05-02 09:00:00")).unwrap();
    // Unrelated files, two of them named or made like an automatic Backup.
    let unrelated = "Backup 2026-05-03 09-00-00 (automatic).json";
    fs::write(pc.backups().join(unrelated), "mine").unwrap();
    fs::write(pc.backups().join("notes.txt"), "mine").unwrap();

    let automatic = |day: usize| {
        core.create_crate(&format!("Day {day}")).unwrap();
        let now = at(&format!("2026-07-{day:02} 09:00:00"));
        core.back_up_if_due(&now).unwrap().unwrap()
    };
    let first = automatic(1);
    let renamed = "Backup 2026-07-01 09-00-00 (automatic) keep.json";
    fs::copy(&first, pc.backups().join(renamed)).unwrap();
    for day in 2..=10 {
        automatic(day);
    }
    assert!(first.exists());
    automatic(11);

    let mut expected = vec![
        "Backup 2026-05-01 09-00-00.json".to_string(),
        "Backup 2026-05-02 09-00-00 (before restore).json".to_string(),
        unrelated.to_string(),
        renamed.to_string(),
        "notes.txt".to_string(),
    ];
    expected
        .extend((2..=11).map(|day| format!("Backup 2026-07-{day:02} 09-00-00 (automatic).json")));
    expected.sort();
    assert_eq!(pc.backup_names(), expected);
}

#[test]
fn an_unavailable_backup_folder_is_reported_and_the_app_still_works() {
    let library = LibraryFixture::typical();
    let pc = Pc::new();
    fs::write(pc.dir.path().join("Documents"), "not a folder").unwrap();
    let core = scanned(&pc, &library);
    core.check_samples(&ids(&[KICK])).unwrap();
    let now = at("2026-07-01 09:00:00");

    let failed = core.back_up_if_due(&now);
    assert!(matches!(failed, Err(Error::BackupNotWritten(..))));
    assert!(core.back_up_now(&now).is_err());

    drop(core);
    assert_eq!(pc.open().checked_samples().unwrap(), [KICK]);
}

#[test]
fn the_backup_folder_defaults_to_documents_and_persists_through_restarts_and_restores() {
    let pc = Pc::new();
    let chosen = pc.dir.path().join("My backups");
    let core = pc.open();
    let folder = |core: &Core| core.get_settings().unwrap().backup_folder;
    assert_eq!(folder(&core), Some(pc.backups()));
    assert!(!pc.backups().exists());
    let backup = core.back_up_now(&at("2026-07-01 09:00:00")).unwrap();

    core.set_backup_folder(&chosen).unwrap();
    core.restore(&backup, &at("2026-07-01 10:00:00")).unwrap();
    drop(core);

    let core = pc.open();
    assert_eq!(folder(&core), Some(chosen.clone()));
    let next = core.back_up_now(&at("2026-07-01 11:00:00")).unwrap();
    assert_eq!(next, chosen.join("Backup 2026-07-01 11-00-00.json"));
    assert!(!fs::read_to_string(next).unwrap().contains("My backups"));
}

#[test]
fn without_a_documents_folder_backups_wait_for_the_user_to_choose_one() {
    let data = tempfile::tempdir().unwrap();
    let core = Core::open(data.path()).unwrap();
    assert_eq!(core.get_settings().unwrap().backup_folder, None);
    let refused = core.back_up_now(&at("2026-07-01 09:00:00"));
    assert!(matches!(refused, Err(Error::NoBackupFolder)));
}

#[test]
fn the_backup_folder_cannot_be_inside_the_library_root_or_on_the_card() {
    let library = LibraryFixture::typical();
    let card = CardFixture::used();
    let pc = Pc::new();
    pc.drives.mount(M8, "M8", card.root(), GB);
    let core = scanned(&pc, &library);
    core.choose_card(M8).unwrap();

    let upper = PathBuf::from(library.root().to_string_lossy().to_uppercase());
    let roundabout = library.root().join("Vendor/../New");
    for inside in [
        library.root().to_path_buf(),
        library.root().join("Vendor"),
        library.root().join("New/Backups"),
        upper.join("Backups"),
        roundabout,
    ] {
        let refused = core.set_backup_folder(&inside);
        assert!(
            matches!(refused, Err(Error::BackupFolderInLibrary(_))),
            "{inside:?}"
        );
    }
    let refused = core.set_backup_folder(&card.root().join("Backups"));
    assert!(matches!(refused, Err(Error::BackupFolderOnCard(_))));
    let settings = core.get_settings().unwrap();
    assert_eq!(settings.backup_folder, Some(pc.backups()));

    let beside = PathBuf::from(format!("{} backups", library.root().display()));
    core.set_backup_folder(&beside).unwrap();
}

#[test]
fn nothing_is_written_once_the_library_root_or_card_takes_in_the_backup_folder() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();
    let kept = core.back_up_now(&at("2026-07-01 09:00:00")).unwrap();
    let now = at("2026-07-02 09:00:00");

    core.set_library_root(&pc.dir.path().join("Documents"))
        .unwrap();
    let refused = core.back_up_now(&now);
    assert!(matches!(refused, Err(Error::BackupFolderInLibrary(_))));
    let refused = core.back_up_if_due(&now);
    assert!(matches!(refused, Err(Error::BackupFolderInLibrary(_))));
    let refused = core.restore(&kept, &now);
    assert!(matches!(refused, Err(Error::RestoreNotBackedUp(_))));

    core.set_library_root(LibraryFixture::empty().root())
        .unwrap();
    pc.drives.mount(M8, "M8", pc.dir.path(), GB);
    core.choose_card(M8).unwrap();
    let refused = core.back_up_now(&now);
    assert!(matches!(refused, Err(Error::BackupFolderOnCard(_))));
    assert_eq!(pc.backup_names(), ["Backup 2026-07-01 09-00-00.json"]);
}

#[test]
fn a_backup_dated_ahead_by_a_wrong_clock_does_not_lift_the_daily_limit() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Ahead").unwrap();
    core.back_up_if_due(&at("2027-01-01 09:00:00")).unwrap();
    core.create_crate("Corrected").unwrap();
    let first = core.back_up_if_due(&at("2026-07-01 09:00:00")).unwrap();
    assert!(first.is_some());
    core.create_crate("Same day").unwrap();
    let second = core.back_up_if_due(&at("2026-07-01 10:00:00")).unwrap();
    assert_eq!(second, None);
}

#[test]
fn a_future_dated_automatic_backup_does_not_make_unchanged_choices_look_changed() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Ahead").unwrap();
    core.back_up_if_due(&at("2027-01-01 09:00:00")).unwrap();
    core.create_crate("Corrected").unwrap();

    for day in 1..=5 {
        let now = at(&format!("2026-07-0{day} 09:00:00"));
        core.back_up_if_due(&now).unwrap();
    }

    assert_eq!(
        pc.backup_names(),
        [
            "Backup 2026-07-01 09-00-00 (automatic).json",
            "Backup 2027-01-01 09-00-00 (automatic).json",
        ]
    );
}

#[test]
fn future_dated_automatic_backups_never_push_out_the_ones_made_since() {
    let pc = Pc::new();
    let core = pc.open();
    let automatic = |date: &str| {
        core.create_crate(date).unwrap();
        let now = at(&format!("{date} 09:00:00"));
        core.back_up_if_due(&now).unwrap().unwrap()
    };
    for day in 10..20 {
        automatic(&format!("2027-01-{day}"));
    }

    let first = automatic("2026-07-01");
    assert!(first.exists());
    let second = automatic("2026-07-02");
    assert!(first.exists());
    assert!(second.exists());
    assert_eq!(pc.backup_names().len(), 10);
}

#[test]
fn a_backup_folder_that_cannot_be_read_is_reported_as_that() {
    let pc = Pc::new();
    let core = pc.open();
    core.create_crate("Kit").unwrap();
    fs::create_dir_all(pc.dir.path().join("Documents")).unwrap();
    fs::write(pc.backups(), "not a folder").unwrap();

    let failed = core.back_up_if_due(&at("2026-07-01 09:00:00"));
    assert!(failed
        .unwrap_err()
        .to_string()
        .contains("could not be read"));
}
