//! Uploading every Crate at once, each into its own folder.

mod support;

use sample_library_core::{Core, Error, UploadPreview, UploadSummary};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use support::{CardFixture, FakeDrives, LibraryFixture, CLUSTER, GB};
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
    _data: TempDir,
}

/// A scanned Library and a used Card, chosen and plugged in; no Crate yet.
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
    Setup {
        card,
        drives,
        core,
        library,
        _data: data,
    }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn paths(summary: &UploadSummary) -> Vec<&str> {
    summary.added.iter().map(|f| f.card_path.as_str()).collect()
}

/// Each failure's Crate and Sample.
fn failed(summary: &UploadSummary) -> Vec<(&str, &str)> {
    summary
        .failed
        .iter()
        .map(|f| (f.crate_name.as_str(), f.sample_id.as_str()))
        .collect()
}

impl Setup {
    fn crate_of(&self, name: &str, samples: &[&str]) -> i64 {
        let id = self.core.create_crate(name).unwrap().id;
        self.core.add_to_crate(id, &ids(samples)).unwrap();
        id
    }

    fn upload_all(&self) -> sample_library_core::Result<UploadSummary> {
        let job = self.core.start_upload_all()?;
        self.core.finish_upload(job.run(|_| {}))
    }

    fn on_card(&self, card_path: &str) -> PathBuf {
        self.card.root().join(card_path.trim_start_matches('/'))
    }

    /// The Sample of each file in the Record file itself, by Card path.
    fn recorded(&self) -> BTreeMap<String, String> {
        let bytes = fs::read(self.on_card("/LIB/sample-library.json")).unwrap();
        let record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let text = |v: &serde_json::Value| v.as_str().unwrap().to_string();
        let files = record["files"].as_array().unwrap();
        files
            .iter()
            .map(|f| (text(&f["card_path"]), text(&f["sample_id"])))
            .collect()
    }

    /// Everything in the Managed Folder: a file's bytes, or `None` for a folder.
    /// The Record file's bytes hold times, so it counts as empty.
    fn managed(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        fn walk(folder: &Path, name: &str, found: &mut BTreeMap<String, Option<Vec<u8>>>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let file = path.file_name().unwrap().to_string_lossy();
                let name = format!("{name}/{file}");
                if path.is_dir() {
                    walk(&path, &name, found);
                    found.insert(name, None);
                } else if name == "/LIB/sample-library.json" {
                    found.insert(name, Some(Vec::new()));
                } else {
                    found.insert(name, Some(fs::read(&path).unwrap()));
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(&self.on_card("/LIB"), "/LIB", &mut found);
        found
    }
}

#[test]
fn it_puts_on_the_card_what_uploading_each_crate_in_turn_would() {
    let prepared = || {
        let s = setup();
        // Named like the next two, but empty, so it takes no folder from them.
        s.crate_of("A*B", &[]);
        s.crate_of("A/B", &[KICK, HAT]);
        s.crate_of("A:B", &[KICK]);
        let kit = s.crate_of("Kit", &[KICK, HAT]);
        s.core.upload(kit).unwrap();
        fs::remove_file(s.on_card("/LIB/Kit/KICK/808 Kick 01.wav")).unwrap();
        s.core.add_to_crate(kit, &ids(&[KICK_2])).unwrap();
        // Uploaded under the folder that "Live/Set" would otherwise get.
        let taken = s.crate_of("Live:Set", &[HAT]);
        s.core.upload(taken).unwrap();
        s.crate_of("Live/Set", &[HAT]);
        s
    };
    let at_once = prepared();
    let in_turn = prepared();

    let summary = at_once.upload_all().unwrap();
    for c in in_turn.core.list_crates().unwrap() {
        in_turn.core.upload(c.id).unwrap();
    }

    assert_eq!(
        paths(&summary),
        [
            "/LIB/A-B/HAT/808 CH 01.wav",
            "/LIB/A-B/KICK/808 Kick 01.wav",
            "/LIB/A-B-2/KICK/808 Kick 01.wav",
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/KICK/808 Kick 02.wav",
            "/LIB/Live-Set-2/HAT/808 CH 01.wav",
        ]
    );
    assert_eq!(summary.skipped, ids(&[HAT, HAT]));
    assert!(summary.failed.is_empty());
    assert_eq!(at_once.managed(), in_turn.managed());
    assert_eq!(at_once.recorded(), in_turn.recorded());

    let again = at_once.upload_all().unwrap();
    assert!(again.added.is_empty() && again.failed.is_empty());
}

/// Three Crates of the same three Samples, and one with none.
fn three_alike(s: &Setup) {
    for name in ["Kit", "Live", "Set"] {
        s.crate_of(name, &[KICK, KICK_2, HAT]);
    }
    s.crate_of("Empty", &[]);
}

#[test]
fn the_preview_counts_a_shared_sample_once_for_each_crate() {
    let s = setup();
    three_alike(&s);

    let preview = s.core.preview_upload_all().unwrap();

    assert_eq!(
        preview,
        UploadPreview {
            folder: None,
            crates: 3,
            to_copy: 9,
            skipped: 0,
            not_in_library: 0,
            // Nine files, LIB, three Crate folders with two Sound Types each,
            // and the Record file and its additions: nine entries of 512 bytes
            // take two clusters in each.
            bytes_needed: (9 + 1 + 3 * 3 + 2 + 2) * CLUSTER,
            free_bytes: GB,
            fits: true,
        }
    );
    assert!(!s.on_card("/LIB").exists());

    let kit = &s.core.list_crates().unwrap()[1];
    s.core.upload(kit.id).unwrap();
    let preview = s.core.preview_upload_all().unwrap();
    assert_eq!(
        (preview.crates, preview.to_copy, preview.skipped),
        (3, 6, 3)
    );
}

#[test]
fn the_preview_counts_members_not_in_the_library_even_with_nothing_to_copy() {
    let s = setup();
    let kit = s.crate_of("Kit", &[KICK, KICK_2]);
    s.crate_of("Gone", &[KICK_2]);
    fs::remove_file(s.library.root().join(KICK_2)).unwrap();
    s.core.rescan().unwrap();
    s.core.upload(kit).unwrap();
    let counts = |p: UploadPreview| (p.to_copy, p.skipped, p.not_in_library);

    assert_eq!(counts(s.core.preview_upload(kit).unwrap()), (0, 1, 1));
    assert_eq!(counts(s.core.preview_upload_all().unwrap()), (0, 1, 2));
}

#[test]
fn it_is_refused_before_writing_when_the_crates_do_not_all_fit() {
    let s = setup();
    three_alike(&s);
    let free = 23 * CLUSTER - 1;
    s.drives.mount(M8, "M8", s.card.root(), free);
    for c in s.core.list_crates().unwrap() {
        assert!(s.core.preview_upload(c.id).unwrap().fits, "{}", c.name);
    }
    assert!(!s.core.preview_upload_all().unwrap().fits);

    let result = s.upload_all();

    assert!(
        matches!(result, Err(Error::CardFull { needed, free: f }) if needed == 23 * CLUSTER && f == free)
    );
    assert!(!s.on_card("/LIB").exists());
}

#[test]
fn progress_covers_every_crate_and_names_the_one_being_copied() {
    let s = setup();
    s.crate_of("Kit", &[HAT, KICK]);
    s.crate_of("Live", &[HAT]);
    let mut seen = Vec::new();

    let job = s.core.start_upload_all().unwrap();
    let ended = job.run(|p| {
        seen.push((
            p.crate_name,
            p.files_done,
            p.files_total,
            p.bytes_done,
            p.bytes_total,
        ))
    });
    s.core.finish_upload(ended).unwrap();

    // The kick is 92 bytes, the hat 60.
    assert_eq!(
        seen,
        [
            ("Kit".to_string(), 1, 3, 60, 212),
            ("Live".to_string(), 2, 3, 152, 212),
            ("Live".to_string(), 3, 3, 212, 212),
        ]
    );
}

#[test]
fn a_cancelled_upload_keeps_what_it_copied_and_a_second_copies_the_rest() {
    let s = setup();
    s.crate_of("A/B", &[HAT, KICK]);
    s.crate_of("A:B", &[HAT, KICK]);
    s.crate_of("Live", &[HAT]);
    let done = Cell::new(0);

    let job = s.core.start_upload_all().unwrap();
    let ended = job.run_until(|p| done.set(p.files_done), || done.get() == 3);
    let first = s.core.finish_upload(ended).unwrap();

    assert!(first.cancelled);
    assert_eq!(
        paths(&first),
        [
            "/LIB/A-B/HAT/808 CH 01.wav",
            "/LIB/A-B/KICK/808 Kick 01.wav",
            "/LIB/A-B-2/HAT/808 CH 01.wav",
        ]
    );
    assert_eq!(s.recorded().len(), 3);

    let second = s.upload_all().unwrap();
    assert!(!second.cancelled);
    assert_eq!(
        paths(&second),
        [
            "/LIB/A-B-2/KICK/808 Kick 01.wav",
            "/LIB/Live/HAT/808 CH 01.wav",
        ]
    );
    assert_eq!(second.skipped, ids(&[HAT, KICK, HAT]));
    assert_eq!(s.recorded().len(), 5);
}

#[test]
fn a_failure_is_reported_with_its_crate_and_the_rest_carry_on() {
    let s = setup();
    s.crate_of("Gone", &[KICK_2]);
    s.crate_of("Kit", &[KICK_2, KICK]);
    s.crate_of("Live", &[KICK, HAT]);
    fs::remove_file(s.library.root().join(KICK_2)).unwrap();
    s.core.rescan().unwrap();
    let job = s.core.start_upload_all().unwrap();
    // Something else puts a file where one of Kit's would go.
    fs::create_dir_all(s.on_card("/LIB/Kit/KICK")).unwrap();
    fs::write(s.on_card("/LIB/Kit/KICK/808 Kick 01.wav"), b"mine").unwrap();

    let summary = s.core.finish_upload(job.run(|_| {})).unwrap();

    assert_eq!(
        failed(&summary),
        [("Gone", KICK_2), ("Kit", KICK_2), ("Kit", KICK)]
    );
    assert_eq!(
        paths(&summary),
        [
            "/LIB/Live/HAT/808 CH 01.wav",
            "/LIB/Live/KICK/808 Kick 01.wav",
        ]
    );
    assert!(!s.on_card("/LIB/Gone").exists());
}

#[test]
fn with_only_empty_crates_or_none_nothing_is_written() {
    let s = setup();
    for empty_crates in 0..2 {
        let summary = s.upload_all().unwrap();
        assert!(summary.added.is_empty() && summary.failed.is_empty());
        assert_eq!(s.core.preview_upload_all().unwrap().crates, 0);
        assert!(!s.on_card("/LIB").exists());
        s.crate_of(&format!("Empty {empty_crates}"), &[]);
    }
}
