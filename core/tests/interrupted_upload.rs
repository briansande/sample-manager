//! The Card after an Upload was cut short: the app crashed, or the Card was
//! pulled out. Each case is what one moment of an Upload leaves in `/LIB`.

mod support;

use sample_library_core::{CardFileState, Core, Error};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use support::{tree_hash, CardFixture, FakeDrives, LibraryFixture, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";
const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";
const LEAD: &str = "Vendor/SID From Mars/WAV/Leads/Lead 01.wav";

const RECORD: &str = "sample-library.json";
const PARTIAL: &str = "sample-library.json.partial";
const ADDITIONS: &str = "sample-library.additions";
/// What the lead, third to be copied, is copied to.
const COPYING: &str = "sample-library.copying-2";
const KICK_FILE: &str = "Kit/KICK/808 Kick 01.wav";
const KICK_2_FILE: &str = "Kit/KICK/808 Kick 02.wav";
const LEAD_FILE: &str = "Kit/SYNTH/SID Lead 01.wav";

struct Setup {
    card: CardFixture,
    core: Core,
    kit: i64,
    library: LibraryFixture,
    _data: TempDir,
}

/// A Card with the hat on it from an earlier Upload, in a Crate with the
/// kicks and the lead still to Upload.
fn setup() -> Setup {
    let library = LibraryFixture::typical();
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &ids(&[HAT])).unwrap();
    core.upload(kit).unwrap();
    core.add_to_crate(kit, &ids(&[KICK, KICK_2, LEAD])).unwrap();
    Setup {
        card,
        core,
        kit,
        library,
        _data: data,
    }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

impl Setup {
    fn lib(&self, rel: &str) -> PathBuf {
        self.card.root().join("LIB").join(rel)
    }

    /// Upload the Crate and crash once `files` are copied.
    fn crash_after(&self, files: usize) {
        let job = self.core.start_upload(self.kit).unwrap().in_batches_of(1);
        let crashed = catch_unwind(AssertUnwindSafe(|| {
            job.run(|p| assert!(p.files_done < files, "the simulated crash"))
        }));
        assert!(crashed.is_err());
    }

    /// Upload the Crate as one batch and crash once `files` are copied.
    fn crash_in_batch(&self, files: usize) {
        let job = self.core.start_upload(self.kit).unwrap();
        let crashed = catch_unwind(AssertUnwindSafe(|| {
            job.run(|p| assert!(p.files_done < files, "the simulated crash"))
        }));
        assert!(crashed.is_err());
    }

    /// Take files, listed in the order they were copied, back out of their
    /// folders, as if they never got there; "" leaves that one.
    fn back_to_copying(&self, files: &[&str]) {
        for (n, file) in files.iter().enumerate().filter(|(_, f)| !f.is_empty()) {
            let copying = self.lib(&format!("sample-library.copying-{n}"));
            fs::rename(self.lib(file), copying).unwrap();
        }
    }

    /// Identity and state of every file of the Managed Folder in the Card view.
    fn shown(&self) -> Vec<(Option<String>, CardFileState)> {
        let mut shown: Vec<_> = self
            .core
            .card_contents()
            .unwrap()
            .managed
            .into_iter()
            .flat_map(|crate_folder| crate_folder.folders)
            .flat_map(|folder| folder.files)
            .map(|f| (f.sample_id, f.state))
            .collect();
        shown.sort_by(|a, b| a.0.cmp(&b.0));
        shown
    }

    /// Identities in the Record file itself.
    fn recorded(&self) -> Vec<String> {
        let record: serde_json::Value =
            serde_json::from_slice(&fs::read(self.lib(RECORD)).unwrap()).unwrap();
        let mut ids: Vec<String> = record["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["sample_id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }

    fn assert_tidy(&self, moment: &str) {
        for entry in fs::read_dir(self.card.root().join("LIB")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let left_over = name.starts_with("sample-library.") && name != RECORD;
            assert!(!left_over, "{moment}: {name}");
        }
    }
}

fn present(sample_ids: &[&str]) -> Vec<(Option<String>, CardFileState)> {
    sample_ids
        .iter()
        .map(|id| (Some(id.to_string()), CardFileState::Present))
        .collect()
}

type Interrupt = fn(&Setup);

/// Every moment an Upload can be cut short once the kicks are copied, and how
/// to leave the Card as it is then.
const MOMENTS: [(&str, Interrupt); 7] = [
    ("between two files", |s| s.crash_after(2)),
    ("while copying the lead", |s| {
        s.crash_after(2);
        fs::write(s.lib(COPYING), b"RIFF").unwrap();
    }),
    ("while recording the lead", |s| {
        s.crash_after(3);
        fs::rename(s.lib(LEAD_FILE), s.lib(COPYING)).unwrap();
        let additions = fs::read(s.lib(ADDITIONS)).unwrap();
        fs::write(s.lib(ADDITIONS), &additions[..additions.len() - 30]).unwrap();
    }),
    ("with the lead recorded but not in its folder yet", |s| {
        s.crash_after(3);
        fs::rename(s.lib(LEAD_FILE), s.lib(COPYING)).unwrap();
    }),
    ("while writing the Record file", |s| {
        s.crash_after(2);
        fs::write(s.lib(PARTIAL), b"{ \"files\": [ {").unwrap();
    }),
    (
        "with the Record file written, the additions still there",
        |s| {
            s.crash_after(2);
            let additions = fs::read(s.lib(ADDITIONS)).unwrap();
            settle(s);
            fs::write(s.lib(ADDITIONS), additions).unwrap();
            fs::write(s.lib(COPYING), b"RIFF").unwrap();
        },
    ),
    ("with only the half copied file still there", |s| {
        s.crash_after(2);
        settle(s);
        fs::write(s.lib(COPYING), b"RIFF").unwrap();
    }),
];

/// Have the app tidy up without changing what is on the Card.
fn settle(s: &Setup) {
    let job = s.core.start_upload(s.kit).unwrap();
    let ended = job.run_until(|_| {}, || true);
    assert!(s.core.finish_upload(ended).unwrap().cancelled);
    s.assert_tidy("settling");
}

#[test]
fn whatever_the_moment_the_files_copied_are_recognised() {
    for (moment, interrupt) in MOMENTS {
        let s = setup();
        interrupt(&s);
        let card_before = tree_hash(s.card.root());

        assert_eq!(s.shown(), present(&[HAT, KICK, KICK_2]), "{moment}");
        assert_eq!(
            s.core.samples_on_card().unwrap(),
            ids(&[HAT, KICK, KICK_2]),
            "{moment}"
        );
        let preview = s.core.preview_upload(s.kit).unwrap();
        assert_eq!((preview.to_copy, preview.skipped), (1, 3), "{moment}");
        assert_eq!(tree_hash(s.card.root()), card_before, "{moment}");
    }
}

#[test]
fn whatever_the_moment_a_second_upload_finishes_the_job() {
    for (moment, interrupt) in MOMENTS {
        let s = setup();
        interrupt(&s);

        let summary = s.core.upload(s.kit).unwrap();

        let added: Vec<_> = summary.added.iter().map(|f| f.card_path.as_str()).collect();
        assert_eq!(added, ["/LIB/Kit/SYNTH/SID Lead 01.wav"], "{moment}");
        assert_eq!(summary.skipped, ids(&[HAT, KICK, KICK_2]), "{moment}");
        assert_eq!(s.shown(), present(&[HAT, KICK, KICK_2, LEAD]), "{moment}");
        assert_eq!(s.recorded(), ids(&[HAT, KICK, KICK_2, LEAD]), "{moment}");
        s.assert_tidy(moment);
    }
}

#[test]
fn whatever_the_moment_removed_files_do_not_come_back_into_the_record() {
    for (moment, interrupt) in MOMENTS {
        let s = setup();
        interrupt(&s);

        s.core
            .remove_from_card(&ids(&[
                "/LIB/Kit/KICK/808 Kick 01.wav",
                "/LIB/Kit/HAT/808 CH 01.wav",
            ]))
            .unwrap();

        assert_eq!(s.shown(), present(&[KICK_2]), "{moment}");
        assert_eq!(s.recorded(), ids(&[KICK_2]), "{moment}");
        s.assert_tidy(moment);
    }
}

/// Every moment an Upload can be cut short while the kicks and the lead are
/// one batch, and which of them had got into their folders.
const BATCH_MOMENTS: [(&str, Interrupt, &[&str]); 4] = [
    ("before the batch is recorded", |s| s.crash_in_batch(2), &[]),
    (
        "while recording the batch",
        |s| {
            s.crash_after(3);
            s.back_to_copying(&[KICK_FILE, KICK_2_FILE, LEAD_FILE]);
            let additions = fs::read(s.lib(ADDITIONS)).unwrap();
            fs::write(s.lib(ADDITIONS), &additions[..additions.len() - 30]).unwrap();
        },
        &[],
    ),
    (
        "with the batch recorded but none of it in its folder",
        |s| {
            s.crash_after(3);
            s.back_to_copying(&[KICK_FILE, KICK_2_FILE, LEAD_FILE]);
        },
        &[],
    ),
    (
        "with only the first of the batch in its folder",
        |s| {
            s.crash_after(3);
            s.back_to_copying(&["", KICK_2_FILE, LEAD_FILE]);
        },
        &[KICK],
    ),
];

#[test]
fn a_batch_cut_short_counts_only_what_got_into_its_folder() {
    for (moment, interrupt, in_place) in BATCH_MOMENTS {
        let s = setup();
        interrupt(&s);
        let card_before = tree_hash(s.card.root());
        let there = [&[HAT], in_place].concat();
        assert_eq!(s.shown(), present(&there), "{moment}");
        assert_eq!(tree_hash(s.card.root()), card_before, "{moment}");

        let summary = s.core.upload(s.kit).unwrap();

        assert_eq!(summary.added.len(), 4 - there.len(), "{moment}");
        assert_eq!(s.shown(), present(&[HAT, KICK, KICK_2, LEAD]), "{moment}");
        assert_eq!(s.recorded(), ids(&[HAT, KICK, KICK_2, LEAD]), "{moment}");
        s.assert_tidy(moment);
        for (file, id) in [(KICK_FILE, KICK), (KICK_2_FILE, KICK_2), (LEAD_FILE, LEAD)] {
            let original = fs::read(s.library.root().join(id)).unwrap();
            assert_eq!(fs::read(s.lib(file)).unwrap(), original, "{moment}: {file}");
        }
    }
}

#[test]
fn a_file_blocked_after_it_was_copied_fails_alone() {
    let s = setup();
    let job = s.core.start_upload(s.kit).unwrap();
    let blocked = s.lib(KICK_FILE);

    // Made by hand while the batch is being copied.
    let ended = job.run(|p| {
        if p.files_done == 1 {
            fs::create_dir_all(blocked.parent().unwrap()).unwrap();
            fs::write(&blocked, b"mine").unwrap();
        }
    });
    let summary = s.core.finish_upload(ended).unwrap();

    assert_eq!(summary.failed.len(), 1);
    assert_eq!(summary.failed[0].sample_id, KICK);
    assert_eq!(fs::read(&blocked).unwrap(), b"mine");
    assert_eq!(s.recorded(), ids(&[HAT, KICK_2, LEAD]));
    s.assert_tidy("after a blocked file");
}

#[test]
fn the_first_upload_to_a_card_cut_short_is_recognised_too() {
    let s = setup();
    fs::remove_dir_all(s.card.root().join("LIB")).unwrap();
    s.crash_after(1);

    assert!(!s.lib(RECORD).exists());
    assert_eq!(s.shown(), present(&[HAT]));
}

#[test]
fn a_file_deleted_on_the_m8_after_an_interrupted_upload_is_missing() {
    let s = setup();
    s.crash_after(2);
    fs::remove_file(s.lib("Kit/KICK/808 Kick 02.wav")).unwrap();

    let missing = (Some(KICK_2.to_string()), CardFileState::Missing);
    let expected = [present(&[HAT, KICK]), vec![missing]].concat();
    assert_eq!(s.shown(), expected);
}

#[test]
fn additions_damaged_in_the_middle_are_refused_and_left_alone() {
    let s = setup();
    s.crash_after(2);
    let additions = fs::read_to_string(s.lib(ADDITIONS)).unwrap();
    fs::write(s.lib(ADDITIONS), additions.replacen('{', "?", 1)).unwrap();
    let card_before = tree_hash(s.card.root());

    let upload = s.core.upload(s.kit);
    let remove = s
        .core
        .remove_from_card(&ids(&["/LIB/Kit/KICK/808 Kick 01.wav"]));

    assert!(matches!(upload, Err(Error::BadCardRecord(..))));
    assert!(matches!(remove, Err(Error::BadCardRecord(..))));
    assert_eq!(tree_hash(s.card.root()), card_before);
}

#[test]
fn the_apps_own_files_cannot_be_removed() {
    let s = setup();
    s.crash_after(2);
    for own in [RECORD, ADDITIONS] {
        let result = s.core.remove_from_card(&[format!("/LIB/{own}")]);
        assert!(matches!(result, Err(Error::NotInManagedFolder(_))), "{own}");
    }
}

#[test]
fn a_file_that_cannot_be_put_in_place_is_failed_and_not_recorded() {
    let s = setup();
    let job = s.core.start_upload(s.kit).unwrap();
    // Made by hand after the Upload was planned.
    fs::create_dir_all(s.lib("Kit/KICK")).unwrap();
    fs::write(s.lib("Kit/KICK/808 Kick 01.wav"), b"mine").unwrap();

    let summary = s.core.finish_upload(job.run(|_| {})).unwrap();

    let failed: Vec<_> = summary
        .failed
        .iter()
        .map(|f| f.sample_id.as_str())
        .collect();
    assert_eq!(failed, [KICK]);
    assert_eq!(summary.added.len(), 2);
    assert_eq!(
        fs::read(s.lib("Kit/KICK/808 Kick 01.wav")).unwrap(),
        b"mine"
    );
    assert_eq!(s.recorded(), ids(&[HAT, KICK_2, LEAD]));
    s.assert_tidy("after a failed file");
}
