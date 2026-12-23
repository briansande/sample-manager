mod support;

use sample_library_core::{
    Core, Error, SoundType, SoundTypeCount, UploadPreview, UploadProgress, UploadSource,
    UploadedFile,
};
use std::cell::Cell;
use support::{only, tree_hash, CardFixture, FakeDrives, LibraryFixture, WavFormat, CLUSTER, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";

/// A scanned Library and a used Card, chosen and plugged in with plenty of room.
struct Setup {
    library: LibraryFixture,
    card: CardFixture,
    drives: FakeDrives,
    core: Core,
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
    Setup {
        library,
        card,
        drives,
        core,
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
    }
}

#[test]
fn uploading_the_checked_samples_copies_their_chosen_versions_into_sound_type_folders() {
    let s = setup(LibraryFixture::typical());
    let library_before = tree_hash(s.library.root());
    let outside_before = s.card.outside_lib_hash();
    s.core.check_samples(&ids(&[KICK, HAT])).unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(
        summary.added,
        vec![
            added(HAT, "/LIB/HAT/808 CH 01.wav"),
            added(KICK, "/LIB/KICK/808 Kick 01.wav"),
        ]
    );
    assert_eq!(summary.skipped, Vec::<String>::new());
    assert!(summary.failed.is_empty());
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/KICK/808 Kick 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(KICK)).unwrap()
    );
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/HAT/808 CH 01.wav")).unwrap(),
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
        .check_samples(&ids(&[CYMBAL, SP_KICK, AMBIENCE, LONG, MPC_KICK]))
        .unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec![
            "/LIB/CYMBAL/808 Cym A Tape De 03.wav",
            "/LIB/FX/DatabenT FX Ambie 42.wav",
            "/LIB/PAD/KawaiiD Shimmering G.wav",
            "/LIB/KICK/MPC3000 Kick 05.wav",
            "/LIB/KICK/SP909 BD C 11.wav",
        ]
    );
    for path in card_paths(&summary) {
        let name = path.rsplit('/').next().unwrap();
        assert!(name.len() <= 24, "{name:?} is longer than 24 characters");
        assert!(s.card.root().join(&path[1..]).is_file());
    }
}

#[test]
fn names_already_in_the_folder_get_a_numeric_suffix() {
    let s = setup(LibraryFixture::typical());
    let hand_placed = s.card.root().join("LIB/KICK/808 KICK 01.wav");
    std::fs::create_dir_all(hand_placed.parent().unwrap()).unwrap();
    std::fs::write(&hand_placed, b"put here on the M8").unwrap();
    s.core.check_samples(&ids(&[KICK])).unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(card_paths(&summary), vec!["/LIB/KICK/808 Kick 01-2.wav"]);
    assert_eq!(std::fs::read(&hand_placed).unwrap(), b"put here on the M8");
}

#[test]
fn a_legacy_pack_gets_its_own_prefix() {
    let s = setup(LibraryFixture::typical());
    s.core.check_samples(&ids(&[KICK, LEGACY_KICK])).unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec!["/LIB/KICK/808L Kick 01.wav", "/LIB/KICK/808 Kick 01.wav"]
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
    std::fs::create_dir_all(lib.join("KICK")).unwrap();
    // Today's rule cannot make these names, so the Card and its Record file
    // are written as an Upload under the old rule left them.
    let old = [
        ("808 Kick 01.wav", OLD_KICK),
        ("808 Kick 01-2.wav", OLD_LEGACY_KICK),
    ];
    for (name, _) in old {
        std::fs::write(lib.join("KICK").join(name), b"old upload").unwrap();
    }
    let record = serde_json::json!({
        "files": old.map(|(name, id)| serde_json::json!({
            "card_path": format!("/LIB/KICK/{name}"),
            "sample_id": id,
            "version_path": id,
            "size": 10,
            "uploaded_at": 0,
        })),
    });
    std::fs::write(lib.join("sample-library.json"), record.to_string()).unwrap();
    s.core
        .check_samples(&ids(&[OLD_LEGACY_KICK, TAPE_KICK, LEGACY_KICK_2]))
        .unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(
        card_paths(&summary),
        vec!["/LIB/KICK/808L Kick 02.wav", "/LIB/KICK/808 Kick 01-3.wav"]
    );
    assert_eq!(summary.skipped, ids(&[OLD_LEGACY_KICK]));
    for (name, _) in old {
        assert_eq!(
            std::fs::read(lib.join("KICK").join(name)).unwrap(),
            b"old upload"
        );
    }
}

#[test]
fn uploading_a_crate_copies_all_its_samples() {
    let s = setup(LibraryFixture::typical());
    let techno = s.core.create_crate("Techno").unwrap();
    s.core.add_to_crate(techno.id, &ids(&[KICK, LEAD])).unwrap();

    let summary = s
        .core
        .upload(&UploadSource::Crate {
            crate_id: techno.id,
        })
        .unwrap();

    assert_eq!(
        summary.added,
        vec![
            added(KICK, "/LIB/KICK/808 Kick 01.wav"),
            added(LEAD, "/LIB/SYNTH/SID Lead 01.wav"),
        ]
    );
    assert_eq!(
        std::fs::read(s.card.root().join("LIB/SYNTH/SID Lead 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(LEAD)).unwrap()
    );
}

#[test]
fn the_chosen_version_is_the_one_copied() {
    let s = setup(LibraryFixture::typical());
    s.core.choose_version(KICK, KICK_16).unwrap();
    s.core.check_samples(&ids(&[KICK])).unwrap();

    s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(
        std::fs::read(s.card.root().join("LIB/KICK/808 Kick 01.wav")).unwrap(),
        std::fs::read(s.library.root().join(KICK_16)).unwrap()
    );
}

#[test]
fn the_record_file_maps_each_card_file_to_its_sample() {
    let s = setup(LibraryFixture::typical());
    s.core.choose_version(KICK, KICK_16).unwrap();
    s.core.check_samples(&ids(&[KICK, HAT])).unwrap();
    let before = now();

    s.core.upload(&UploadSource::Checked).unwrap();

    let record: serde_json::Value = serde_json::from_slice(
        &std::fs::read(s.card.root().join("LIB/sample-library.json")).unwrap(),
    )
    .unwrap();
    let files = record["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let kick = files
        .iter()
        .find(|f| f["card_path"] == "/LIB/KICK/808 Kick 01.wav")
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
    s.core.check_samples(&ids(&[KICK])).unwrap();
    s.core.upload(&UploadSource::Checked).unwrap();
    s.core.check_samples(&ids(&[HAT])).unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(card_paths(&summary), vec!["/LIB/HAT/808 CH 01.wav"]);
    assert_eq!(summary.skipped, ids(&[KICK]));
    assert!(!s.card.root().join("LIB/KICK/808 Kick 01-2.wav").exists());
}

#[test]
fn an_upload_that_does_not_fit_is_refused_and_writes_nothing() {
    let s = setup(LibraryFixture::typical());
    s.core.check_samples(&ids(&[KICK, HAT])).unwrap();
    let plan = s.core.plan_upload(&UploadSource::Checked).unwrap();
    // Two files, the new LIB, KICK and HAT folders, the Record file and the
    // list of additions beside it: one cluster each.
    assert_eq!(plan.bytes_needed, 7 * CLUSTER);
    s.drives
        .mount(M8, "M8", s.card.root(), plan.bytes_needed - 1);
    let card_before = tree_hash(s.card.root());

    let result = s.core.upload(&UploadSource::Checked);

    assert!(
        matches!(result, Err(Error::CardFull { needed, free }) if needed == 7 * CLUSTER && free == 7 * CLUSTER - 1)
    );
    assert_eq!(tree_hash(s.card.root()), card_before);
    assert!(!s.card.root().join("LIB").exists());
}

#[test]
fn a_card_path_stays_fixed_when_the_sound_type_changes() {
    let s = setup(LibraryFixture::typical());
    s.core.check_samples(&ids(&[KICK])).unwrap();
    s.core.upload(&UploadSource::Checked).unwrap();

    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();
    s.core.check_samples(&ids(&[HAT])).unwrap();
    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(summary.skipped, ids(&[KICK]));
    assert!(s.card.root().join("LIB/KICK/808 Kick 01.wav").is_file());
    assert!(!s.card.root().join("LIB/PERC").exists());
}

#[test]
fn a_recorded_file_missing_from_the_card_goes_back_to_its_recorded_path() {
    let s = setup(LibraryFixture::typical());
    s.core.check_samples(&ids(&[KICK])).unwrap();
    s.core.upload(&UploadSource::Checked).unwrap();
    std::fs::remove_file(s.card.root().join("LIB/KICK/808 Kick 01.wav")).unwrap();
    s.core
        .set_sound_type(&only(KICK), Some(SoundType::Perc))
        .unwrap();

    let summary = s.core.upload(&UploadSource::Checked).unwrap();

    assert_eq!(card_paths(&summary), vec!["/LIB/KICK/808 Kick 01.wav"]);
    assert!(s.card.root().join("LIB/KICK/808 Kick 01.wav").is_file());
}

#[test]
fn progress_is_reported_after_each_file() {
    let s = setup(LibraryFixture::typical());
    s.core.check_samples(&ids(&[KICK, HAT])).unwrap();
    let mut seen = Vec::new();

    s.core
        .start_upload(&UploadSource::Checked)
        .unwrap()
        .run(|p| seen.push(p))
        .unwrap();

    // The kick is 24-bit stereo (92 bytes), the hat 16-bit mono (60 bytes).
    assert_eq!(
        seen,
        vec![
            UploadProgress {
                files_done: 1,
                files_total: 2,
                bytes_done: 60,
                bytes_total: 152
            },
            UploadProgress {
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
    s.core.check_samples(&ids(&[KICK])).unwrap();
    s.drives.unmount(M8);

    let result = s.core.upload(&UploadSource::Checked);

    assert!(matches!(result, Err(Error::CardNotPlugged(label)) if label == "M8"));
}

fn pack(pack_group: &str) -> UploadSource {
    UploadSource::Pack {
        pack_group: pack_group.to_string(),
        leave_out: Vec::new(),
    }
}

#[test]
fn uploading_a_pack_copies_every_sample_of_that_pack_group_and_no_other() {
    // Two Packs named alike, one of them with a Multisample.
    let library = LibraryFixture::empty()
        .with_multisample_sets()
        .wav("Other/Synth From Mars/Toms/Tom 01.wav", WavFormat::MONO_16);
    let s = setup(library);
    s.core
        .check_samples(&ids(&["Other/Synth From Mars/Toms/Tom 01.wav"]))
        .unwrap();
    let techno = s.core.create_crate("Techno").unwrap();
    let checks_before = s.core.checked_samples().unwrap();

    let summary = s.core.upload(&pack("Vendor/Synth From Mars")).unwrap();

    assert_eq!(summary.added.len(), 11);
    assert!(summary
        .added
        .iter()
        .all(|f| f.sample_id.starts_with("Vendor/Synth From Mars/")
            && f.card_path.starts_with("/LIB/SYNTH/")));
    assert!(!s.card.root().join("LIB/TOM").exists());
    assert_eq!(s.core.checked_samples().unwrap(), checks_before);
    assert_eq!(s.core.list_crates().unwrap(), vec![techno]);

    let other = s.core.upload(&pack("Other/Synth From Mars")).unwrap();
    assert_eq!(card_paths(&other), vec!["/LIB/TOM/Synth Tom 01.wav"]);
}

#[test]
fn a_pack_the_library_does_not_have_is_refused() {
    let s = setup(LibraryFixture::typical());
    let result = s.core.upload(&pack("Vendor/Gone"));
    assert!(matches!(result, Err(Error::UnknownPack(p)) if p == "Vendor/Gone"));
}

fn count(sound_type: SoundType, to_copy: usize) -> SoundTypeCount {
    SoundTypeCount {
        sound_type,
        to_copy,
    }
}

#[test]
fn the_preview_of_a_pack_matches_what_is_then_copied() {
    let s = setup(LibraryFixture::typical());
    s.core
        .set_sound_type(&only(KICK_2), Some(SoundType::Tom))
        .unwrap();
    s.core.check_samples(&ids(&[HAT])).unwrap();
    s.core.upload(&UploadSource::Checked).unwrap();

    let preview = s
        .core
        .preview_upload(&pack("Vendor/808 From Mars"))
        .unwrap();

    assert_eq!(
        preview,
        UploadPreview {
            to_copy: 2,
            skipped: 1,
            // Two files, the KICK and TOM folders, the Record file and the
            // list of additions beside it.
            bytes_needed: 6 * CLUSTER,
            free_bytes: GB,
            fits: true,
            sound_types: vec![
                count(SoundType::Kick, 1),
                count(SoundType::Hat, 0),
                count(SoundType::Tom, 1),
            ],
        }
    );
    let summary = s.core.upload(&pack("Vendor/808 From Mars")).unwrap();
    assert_eq!(
        summary.added,
        vec![
            added(KICK, "/LIB/KICK/808 Kick 01.wav"),
            added(KICK_2, "/LIB/TOM/808 Kick 02.wav"),
        ]
    );
    assert_eq!(summary.skipped, ids(&[HAT]));
}

#[test]
fn sound_types_left_out_are_not_counted_or_copied() {
    let s = setup(LibraryFixture::typical());
    let kicks_only = UploadSource::Pack {
        pack_group: "Vendor/808 From Mars".to_string(),
        leave_out: vec![SoundType::Hat],
    };

    let preview = s.core.preview_upload(&kicks_only).unwrap();

    assert_eq!((preview.to_copy, preview.skipped), (2, 0));
    // Two files, LIB and KICK, the Record file and its additions.
    assert_eq!(preview.bytes_needed, 6 * CLUSTER);
    assert_eq!(
        preview.sound_types,
        vec![count(SoundType::Kick, 2), count(SoundType::Hat, 1)]
    );
    let summary = s.core.upload(&kicks_only).unwrap();
    assert_eq!(
        summary.added,
        vec![
            added(KICK, "/LIB/KICK/808 Kick 01.wav"),
            added(KICK_2, "/LIB/KICK/808 Kick 02.wav"),
        ]
    );
    assert!(!s.card.root().join("LIB/HAT").exists());
}

#[test]
fn the_preview_says_when_a_pack_does_not_fit() {
    let s = setup(LibraryFixture::typical());
    s.drives.mount(M8, "M8", s.card.root(), CLUSTER);

    let preview = s
        .core
        .preview_upload(&pack("Vendor/808 From Mars"))
        .unwrap();

    assert_eq!((preview.fits, preview.free_bytes), (false, CLUSTER));
    assert!(!s.card.root().join("LIB").exists());
}

#[test]
fn a_cancelled_upload_keeps_what_it_copied_and_a_second_finishes_the_job() {
    let s = setup(LibraryFixture::typical());
    let done = Cell::new(0);

    let summary = s
        .core
        .start_upload(&pack("Vendor/808 From Mars"))
        .unwrap()
        .run_until(|p| done.set(p.files_done), || done.get() == 1)
        .unwrap();

    assert!(summary.cancelled);
    assert_eq!(summary.added, vec![added(HAT, "/LIB/HAT/808 CH 01.wav")]);
    assert!(summary.failed.is_empty());
    assert_eq!(recorded_ids(&s), ids(&[HAT]));
    assert_eq!(lib_files(&s), ["HAT/808 CH 01.wav", "sample-library.json"]);

    let second = s.core.upload(&pack("Vendor/808 From Mars")).unwrap();
    assert!(!second.cancelled);
    assert_eq!(
        card_paths(&second),
        vec!["/LIB/KICK/808 Kick 01.wav", "/LIB/KICK/808 Kick 02.wav"]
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
    for entry in std::fs::read_dir(&lib).unwrap() {
        let path = entry.unwrap().path();
        let inside = if path.is_dir() {
            std::fs::read_dir(&path)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect()
        } else {
            vec![path]
        };
        files.extend(inside.iter().map(|p| {
            let rel = p.strip_prefix(&lib).unwrap().to_string_lossy();
            rel.replace('\\', "/")
        }));
    }
    files.sort();
    files
}
