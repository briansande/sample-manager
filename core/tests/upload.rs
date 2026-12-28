mod support;

use sample_library_core::{
    Core, Error, LibraryQuery, SoundType, UploadPreview, UploadProgress, UploadedFile,
};
use std::cell::Cell;
use support::{only, tree_hash, CardFixture, FakeDrives, LibraryFixture, WavFormat, CLUSTER, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";

/// A scanned Library, an empty Crate, and a used Card, chosen and plugged in with plenty of room.
struct Setup {
    library: LibraryFixture,
    card: CardFixture,
    drives: FakeDrives,
    core: Core,
    kit: i64,
    _data: TempDir,
}

fn setup(library: LibraryFixture) -> Setup {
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
        library,
        card,
        drives,
        core,
        kit,
        _data: data,
    }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn added(sample_id: &str, card_path: &str) -> UploadedFile {
    UploadedFile {
        sample_id: sample_id.to_string(),
        card_path: card_path.to_string(),
        joined: false,
    }
}

#[test]
fn uploading_a_crate_copies_its_samples_chosen_versions_into_sound_type_folders() {
    let s = setup(LibraryFixture::typical());
    let library_before = tree_hash(s.library.root());
    let outside_before = s.card.outside_lib_hash();
    s.core.add_to_crate(s.kit, &ids(&[KICK, HAT])).unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        summary.added,
        vec![
            added(HAT, "/LIB/Kit/HAT/808 CH 01.wav"),
            added(KICK, "/LIB/Kit/KICK/808 Kick 01.wav"),
        ]
    );
    assert_eq!(summary.skipped, Vec::<String>::new());
    assert!(summary.failed.is_empty());
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(KICK)).unwrap()
    );
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/Kit/HAT/808 CH 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(HAT)).unwrap()
    );
    assert_eq!(s.card.outside_lib_hash(), outside_before);
    assert_eq!(tree_hash(s.library.root()), library_before);
}

const KICK_16: &str = "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav";
const LEGACY_KICK: &str = "Vendor/808 From Mars - Legacy/WAV/Kick 01.wav";
const LEAD: &str = "Vendor/SID From Mars/WAV/Leads/Lead 01.wav";

fn card_paths(summary: &sample_library_core::UploadSummary) -> Vec<&str> {
    summary.added.iter().map(|f| f.card_path.as_str()).collect()
}

#[test]
fn card_names_are_short_pack_prefixes_plus_cleaned_names() {
    const CYMBAL: &str =
        "V/808 From Mars/WAV/01. Individual Hits/14. Cymbal/Tape/Cym A 808 Tape Decay B 03.wav";
    const SP_KICK: &str =
        "V/SP 909 From Mars/WAV/01. Individual Hits/01. Bass Drum/BD C SP 909 11.wav";
    const AMBIENCE: &str =
        "V/Databenders_Toolkit - Samples From Mars/WAV/FX/FX_AMBIENCE/FX-Ambience-42.wav";
    const LONG: &str = "V/Kawaii Dreams From Mars/WAV/Pads/Shimmering Glass Evolving Pad.wav";
    const MPC_KICK: &str = "V/MPC3000 From Mars/WAV/Kicks/Kick 05.wav";
    let library = [CYMBAL, SP_KICK, AMBIENCE, LONG, MPC_KICK]
        .iter()
        .fold(LibraryFixture::empty(), |lib, rel| {
            lib.wav(rel, WavFormat::MONO_16)
        });
    let s = setup(library);
    s.core
        .add_to_crate(s.kit, &ids(&[CYMBAL, SP_KICK, AMBIENCE, LONG, MPC_KICK]))
        .unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec![
            "/LIB/Kit/CYMBAL/808 Cym A Tape De 03.wav",
            "/LIB/Kit/FX/DatabenT FX Ambie 42.wav",
            "/LIB/Kit/PAD/KawaiiD Shimmering G.wav",
            "/LIB/Kit/KICK/MPC3000 Kick 05.wav",
            "/LIB/Kit/KICK/SP909 BD C 11.wav",
        ]
    );
    for path in card_paths(&summary) {
        let name = path.rsplit('/').next().unwrap();
        assert!(name.len() <= 24, "{name:?} is longer than 24 characters");
        assert!(s.card.root().join(&path[1..]).is_file());
    }
}

#[test]
fn a_loops_card_name_ends_in_its_bpm_only_while_it_is_a_loop() {
    const LOOP: &str = "V/Lin Loops From Mars/WAV/03. Bass Drum/BD Sketch Lin Loops 120 Tape.wav";
    const SAME_CUT: &str =
        "V/Lin Loops From Mars/WAV/03. Bass Drum/BD Sketch Lin Loops 120 Tame.wav";
    const NOW_A_LOOP: &str = "V/808 From Mars/WAV/Kicks/Kick 120 Dry.wav";
    const NO_LOOP: &str = "V/Grooves From Mars/WAV/Loops/Tom 120 Dry.wav";
    let all = [LOOP, SAME_CUT, NOW_A_LOOP, NO_LOOP];
    let library = all.iter().fold(LibraryFixture::empty(), |lib, rel| {
        lib.wav(rel, WavFormat::MONO_16)
    });
    let s = setup(library);
    s.core
        .set_sound_type(&only(NOW_A_LOOP), Some(SoundType::Loop))
        .unwrap();
    s.core
        .set_sound_type(&only(NO_LOOP), Some(SoundType::Tom))
        .unwrap();
    s.core.add_to_crate(s.kit, &ids(&all)).unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    let mut paths = card_paths(&summary);
    paths.sort();
    assert_eq!(
        paths,
        vec![
            "/LIB/Kit/LOOP/808 Kick Dry 120.wav",
            "/LIB/Kit/LOOP/LinL BD Sketch 120-2.wav",
            "/LIB/Kit/LOOP/LinL BD Sketch T 120.wav",
            "/LIB/Kit/TOM/Grooves Tom 120 Dry.wav",
        ]
    );
}

#[test]
fn a_loop_uploaded_before_card_names_ended_in_the_bpm_keeps_its_name_until_removed() {
    const LOOP: &str = "V/Lin Loops From Mars/WAV/03. Bass Drum/BD Sketch Lin Loops 120 Tape.wav";
    const OLD_PATH: &str = "/LIB/Kit/LOOP/LinL BD Sketch 120 T.wav";
    let s = setup(LibraryFixture::empty().wav(LOOP, WavFormat::MONO_16));
    std::fs::create_dir_all(s.card.root().join("LIB/Kit/LOOP")).unwrap();
    std::fs::write(s.card.root().join(&OLD_PATH[1..]), b"old upload").unwrap();
    let record = serde_json::json!({
        "files": [{
            "card_path": OLD_PATH,
            "sample_id": LOOP,
            "version_path": LOOP,
            "size": 10,
            "uploaded_at": 0,
        }],
    });
    std::fs::write(
        s.card.root().join("LIB/sample-library.json"),
        record.to_string(),
    )
    .unwrap();
    s.core.add_to_crate(s.kit, &ids(&[LOOP])).unwrap();

    let again = s.core.upload(s.kit).unwrap();
    assert_eq!(again.skipped, ids(&[LOOP]));
    assert!(s.card.root().join(&OLD_PATH[1..]).is_file());

    s.core.remove_from_card(&ids(&[OLD_PATH])).unwrap();
    let summary = s.core.upload(s.kit).unwrap();
    assert_eq!(
        card_paths(&summary),
        vec!["/LIB/Kit/LOOP/LinL BD Sketch T 120.wav"]
    );
}

#[test]
fn names_already_in_the_folder_get_a_numeric_suffix() {
    let s = setup(LibraryFixture::typical());
    let hand_placed = s.card.root().join("LIB/Kit/KICK/808 KICK 01.wav");
    std::fs::create_dir_all(hand_placed.parent().unwrap()).unwrap();
    std::fs::write(&hand_placed, b"put here on the M8").unwrap();
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec!["/LIB/Kit/KICK/808 Kick 01-2.wav"]
    );
    assert_eq!(std::fs::read(&hand_placed).unwrap(), b"put here on the M8");
}

#[test]
fn a_legacy_pack_gets_its_own_prefix() {
    let s = setup(LibraryFixture::typical());
    s.core
        .add_to_crate(s.kit, &ids(&[KICK, LEGACY_KICK]))
        .unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec![
            "/LIB/Kit/KICK/808L Kick 01.wav",
            "/LIB/Kit/KICK/808 Kick 01.wav"
        ]
    );
}

#[test]
fn files_named_by_an_older_prefix_rule_keep_their_names_and_stay_taken() {
    const OLD_KICK: &str = "V/808 From Mars/WAV/Kick 01.wav";
    const OLD_LEGACY_KICK: &str = "V/808 From Mars - Legacy/WAV/Kick 01.wav";
    const TAPE_KICK: &str = "V/808 From Mars/WAV/Tape/Kick 01.wav";
    const LEGACY_KICK_2: &str = "V/808 From Mars - Legacy/WAV/Kick 02.wav";
    let library = LibraryFixture::empty()
        .wav(OLD_KICK, WavFormat::MONO_16)
        .wav(TAPE_KICK, WavFormat::MONO_16)
        .wav(OLD_LEGACY_KICK, WavFormat::MONO_16)
        .wav(LEGACY_KICK_2, WavFormat::MONO_16);
    let s = setup(library);
    let lib = s.card.root().join("LIB");
    std::fs::create_dir_all(lib.join("Kit/KICK")).unwrap();
    // Today's rule cannot make these names, so the Card and its Record file
    // are written as an Upload under the old rule left them.
    let old = [
        ("808 Kick 01.wav", OLD_KICK),
        ("808 Kick 01-2.wav", OLD_LEGACY_KICK),
    ];
    for (name, _) in old {
        std::fs::write(lib.join("Kit/KICK").join(name), b"old upload").unwrap();
    }
    let record = serde_json::json!({
        "files": old.map(|(name, id)| serde_json::json!({
            "card_path": format!("/LIB/Kit/KICK/{name}"),
            "sample_id": id,
            "version_path": id,
            "size": 10,
            "uploaded_at": 0,
        })),
    });
    std::fs::write(lib.join("sample-library.json"), record.to_string()).unwrap();
    s.core
        .add_to_crate(s.kit, &ids(&[OLD_LEGACY_KICK, TAPE_KICK, LEGACY_KICK_2]))
        .unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec![
            "/LIB/Kit/KICK/808L Kick 02.wav",
            "/LIB/Kit/KICK/808 Kick 01-3.wav"
        ]
    );
    assert_eq!(summary.skipped, ids(&[OLD_LEGACY_KICK]));
    for (name, _) in old {
        assert_eq!(
            std::fs::read(lib.join("Kit/KICK").join(name)).unwrap(),
            b"old upload"
        );
    }
}

#[test]
fn the_chosen_version_is_the_one_copied() {
    let s = setup(LibraryFixture::typical());
    s.core.choose_version(KICK, KICK_16).unwrap();
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();

    s.core.upload(s.kit).unwrap();

    assert_eq!(
        std::fs::read(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(KICK_16)).unwrap()
    );
}

#[test]
fn the_record_file_maps_each_card_file_to_its_sample() {
    let s = setup(LibraryFixture::typical());
    s.core.choose_version(KICK, KICK_16).unwrap();
    s.core.add_to_crate(s.kit, &ids(&[KICK, HAT])).unwrap();
    let before = now();

    s.core.upload(s.kit).unwrap();

    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(s.card.root().join("LIB/sample-library.json")).unwrap(),
    )
    .unwrap();
    let files = record["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let kick = files
        .iter()
        .find(|f| f["card_path"] == "/LIB/Kit/KICK/808 Kick 01.wav")
        .unwrap();
    assert_eq!(kick["sample_id"], KICK);
    assert_eq!(kick["version_path"], KICK_16);
    assert_eq!(kick["size"], 60);
    let uploaded_at = kick["uploaded_at"].as_u64().unwrap();
    assert!((before..=now()).contains(&uploaded_at));
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn samples_already_on_the_card_are_skipped() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();
    s.core.upload(s.kit).unwrap();
    s.core.add_to_crate(s.kit, &ids(&[HAT])).unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(card_paths(&summary), vec!["/LIB/Kit/HAT/808 CH 01.wav"]);
    assert_eq!(summary.skipped, ids(&[KICK]));
    assert!(!s
        .card
        .root()
        .join("LIB/Kit/KICK/808 Kick 01-2.wav")
        .exists());
}

#[test]
fn an_upload_that_does_not_fit_is_refused_and_writes_nothing() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK, HAT])).unwrap();
    let plan = s.core.plan_upload(s.kit).unwrap();
    // Two files, the new LIB, Kit, KICK and HAT folders, the Record file and the
    // list of additions beside it: one cluster each.
    assert_eq!(plan.bytes_needed, 8 * CLUSTER);
    s.drives
        .mount(M8, "M8", s.card.root(), plan.bytes_needed - 1);
    let card_before = tree_hash(s.card.root());

    let result = s.core.upload(s.kit);

    assert!(
        matches!(result, Err(Error::CardFull { needed, free }) if needed == 8 * CLUSTER && free == 8 * CLUSTER - 1)
    );
    assert_eq!(tree_hash(s.card.root()), card_before);
    assert!(!s.card.root().join("LIB").exists());
}

#[test]
fn a_card_path_stays_fixed_when_the_sound_type_changes() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();
    s.core.upload(s.kit).unwrap();

    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();
    s.core.add_to_crate(s.kit, &ids(&[HAT])).unwrap();
    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(summary.skipped, ids(&[KICK]));
    assert!(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav").is_file());
    assert!(!s.card.root().join("LIB/Kit/PERC").exists());
}

#[test]
fn a_recorded_file_missing_from_the_card_goes_back_to_its_recorded_path() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();
    s.core.upload(s.kit).unwrap();
    std::fs::remove_file(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav")).unwrap();
    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(card_paths(&summary), vec!["/LIB/Kit/KICK/808 Kick 01.wav"]);
    assert!(s.card.root().join("LIB/Kit/KICK/808 Kick 01.wav").is_file());
}

#[test]
fn progress_is_reported_after_each_file() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK, HAT])).unwrap();
    let mut seen = Vec::new();

    let job = s.core.start_upload(s.kit).unwrap();
    s.core.finish_upload(job.run(|p| seen.push(p))).unwrap();

    // The kick is 24-bit stereo (92 bytes), the hat 16-bit mono (60 bytes).
    assert_eq!(
        seen,
        vec![
            UploadProgress {
                crate_name: "Kit".into(),
                files_done: 1,
                files_total: 2,
                bytes_done: 60,
                bytes_total: 152
            },
            UploadProgress {
                crate_name: "Kit".into(),
                files_done: 2,
                files_total: 2,
                bytes_done: 152,
                bytes_total: 152
            },
        ]
    );
}

#[test]
fn uploading_needs_the_card_plugged_in() {
    let s = setup(LibraryFixture::typical());
    s.core.add_to_crate(s.kit, &ids(&[KICK])).unwrap();
    s.drives.unmount(M8);

    let result = s.core.upload(s.kit);

    assert!(matches!(result, Err(Error::CardNotPlugged(label)) if label == "M8"));
}

#[test]
fn a_whole_pack_checked_into_a_crate_is_uploaded_and_no_other_pack() {
    // Two Packs named alike, one of them with a Multisample.
    let library = LibraryFixture::empty()
        .with_multisample_sets()
        .wav("Other/Synth From Mars/Toms/Tom 01.wav", WavFormat::MONO_16);
    let s = setup(library);
    let pack = LibraryQuery {
        pack_group: Some("Vendor/Synth From Mars".to_string()),
        ..LibraryQuery::default()
    };
    s.core.check_matching(&pack).unwrap();
    s.core.add_checked_to_crate(s.kit).unwrap();
    let checks_before = s.core.checked_samples().unwrap();
    let mut crates = s.core.list_crates().unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    // Four Samples and the one C from C1 to C5 of the Multisample.
    assert_eq!(summary.added.len(), 5);
    assert!(summary
        .added
        .iter()
        .all(|f| f.sample_id.starts_with("Vendor/Synth From Mars/")
            && f.card_path.starts_with("/LIB/Kit/SYNTH/")));
    assert!(!s.card.root().join("LIB/Kit/TOM").exists());
    assert_eq!(s.core.checked_samples().unwrap(), checks_before);
    crates[0].folder = Some("Kit".to_string()); // all an Upload changes
    assert_eq!(s.core.list_crates().unwrap(), crates);
}

#[test]
fn only_the_samples_of_the_crate_are_uploaded() {
    let s = setup(LibraryFixture::typical());
    let other = s.core.create_crate("Other").unwrap();
    s.core.add_to_crate(other.id, &ids(&[HAT])).unwrap();
    s.core.check_samples(&ids(&[KICK_2])).unwrap();
    s.core.add_to_crate(s.kit, &ids(&[KICK, LEAD])).unwrap();

    let summary = s.core.upload(s.kit).unwrap();

    assert_eq!(
        summary.added,
        vec![
            added(KICK, "/LIB/Kit/KICK/808 Kick 01.wav"),
            added(LEAD, "/LIB/Kit/SYNTH/SID Lead 01.wav"),
        ]
    );
}

#[test]
fn a_crate_that_does_not_exist_is_refused() {
    let s = setup(LibraryFixture::typical());
    s.core.delete_crate(s.kit).unwrap();
    let result = s.core.upload(s.kit);
    assert!(matches!(result, Err(Error::UnknownCrate(id)) if id == s.kit));
}

#[test]
fn the_preview_matches_what_is_then_copied() {
    let s = setup(LibraryFixture::typical());
    s.core
        .set_sound_type(&only(KICK_2), Some(SoundType::Tom))
        .unwrap();
    s.core.add_to_crate(s.kit, &ids(&[HAT])).unwrap();
    s.core.upload(s.kit).unwrap();
    s.core.add_to_crate(s.kit, &ids(&[KICK, KICK_2])).unwrap();

    let preview = s.core.preview_upload(s.kit).unwrap();

    assert_eq!(
        preview,
        UploadPreview {
            folder: Some("Kit".to_string()),
            crates: 1,
            to_copy: 2,
            skipped: 1,
            not_in_library: 0,
            // Two files, the KICK and TOM folders, the Record file and the
            // list of additions beside it.
            bytes_needed: 6 * CLUSTER,
            free_bytes: GB,
            fits: true,
        }
    );
    let summary = s.core.upload(s.kit).unwrap();
    assert_eq!(
        summary.added,
        vec![
            added(KICK, "/LIB/Kit/KICK/808 Kick 01.wav"),
            added(KICK_2, "/LIB/Kit/TOM/808 Kick 02.wav"),
        ]
    );
    assert_eq!(summary.skipped, ids(&[HAT]));
}

#[test]
fn the_preview_says_when_a_crate_does_not_fit() {
    let s = setup(LibraryFixture::typical());
    s.drives.mount(M8, "M8", s.card.root(), CLUSTER);
    s.core
        .add_to_crate(s.kit, &ids(&[HAT, KICK, KICK_2]))
        .unwrap();

    let preview = s.core.preview_upload(s.kit).unwrap();

    assert_eq!((preview.fits, preview.free_bytes), (false, CLUSTER));
    assert!(!s.card.root().join("LIB").exists());
}

#[test]
fn a_cancelled_upload_keeps_what_it_copied_and_a_second_finishes_the_job() {
    let s = setup(LibraryFixture::typical());
    s.core
        .add_to_crate(s.kit, &ids(&[HAT, KICK, KICK_2]))
        .unwrap();
    let done = Cell::new(0);

    let job = s.core.start_upload(s.kit).unwrap();
    let ended = job.run_until(|p| done.set(p.files_done), || done.get() == 1);
    let summary = s.core.finish_upload(ended).unwrap();

    assert!(summary.cancelled);
    assert_eq!(
        summary.added,
        vec![added(HAT, "/LIB/Kit/HAT/808 CH 01.wav")]
    );
    assert!(summary.failed.is_empty());
    assert_eq!(recorded_ids(&s), ids(&[HAT]));
    assert_eq!(
        lib_files(&s),
        ["Kit/HAT/808 CH 01.wav", "sample-library.json"]
    );

    let second = s.core.upload(s.kit).unwrap();
    assert!(!second.cancelled);
    assert_eq!(
        card_paths(&second),
        vec![
            "/LIB/Kit/KICK/808 Kick 01.wav",
            "/LIB/Kit/KICK/808 Kick 02.wav"
        ]
    );
    assert_eq!(second.skipped, ids(&[HAT]));
    assert_eq!(recorded_ids(&s), ids(&[HAT, KICK, KICK_2]));
}

const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";

/// Identities in `sample-library.json` itself.
fn recorded_ids(s: &Setup) -> Vec<String> {
    let bytes = std::fs::read(s.card.root().join("LIB/sample-library.json")).unwrap();
    let record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    record["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["sample_id"].as_str().unwrap().to_string())
        .collect()
}

/// Every file in the Managed Folder, in order.
fn lib_files(s: &Setup) -> Vec<String> {
    let lib = s.card.root().join("LIB");
    let mut files = Vec::new();
    let mut folders = vec![lib.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let rel = path.strip_prefix(&lib).unwrap().to_string_lossy();
                files.push(rel.replace('\\', "/"));
            }
        }
    }
    files.sort();
    files
}
