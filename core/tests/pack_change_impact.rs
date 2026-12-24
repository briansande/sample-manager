mod support;

use sample_library_core::{Core, PackChangeImpact, SoundType, TagTarget};
use std::collections::HashMap;
use std::path::Path;
use support::{only, tree_hash, CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};
use tempfile::TempDir;

const KICK_24: &str = "Vendor/808 From Mars/WAV/Kick 01.wav";
const KICK_16: &str = "Vendor/808 From Mars - 16bit/WAV/Kick 01.wav";

fn kick_in_a_pack_and_its_16bit_sibling() -> LibraryFixture {
    LibraryFixture::empty()
        .wav(KICK_24, WavFormat::STEREO_24)
        .wav(KICK_16, WavFormat::MONO_16)
}

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn tag(core: &Core, tag: &str, id: &str) {
    core.add_user_tag(
        tag,
        &TagTarget::Samples {
            ids: vec![id.to_string()],
        },
    )
    .unwrap();
}

fn no_card(samples_with_choices: usize) -> PackChangeImpact {
    PackChangeImpact {
        samples_with_choices,
        samples_on_card: None,
    }
}

#[test]
fn marking_both_halves_of_a_pack_and_its_16bit_sibling_reports_the_tagged_sample_they_split() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let (_data, core) = scanned(&library);
    tag(&core, "techno", KICK_24);
    core.mark_pack(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();

    let impact = core
        .mark_pack_impact(Path::new("Vendor/808 From Mars - 16bit/WAV"))
        .unwrap();

    assert_eq!(impact, no_card(1));
    assert_eq!(
        core.get_settings().unwrap().pack_folders,
        vec!["Vendor/808 From Mars/WAV"]
    );
}

#[test]
fn marking_a_pack_folder_with_no_16bit_sibling_hides_nothing() {
    let library = LibraryFixture::empty()
        .wav(KICK_24, WavFormat::STEREO_24)
        .wav(
            "Vendor/808 From Mars/WAV/Hats/CH 01.wav",
            WavFormat::MONO_16,
        );
    let (_data, core) = scanned(&library);
    tag(&core, "techno", KICK_24);
    tag(&core, "techno", "Vendor/808 From Mars/WAV/Hats/CH 01.wav");

    let impact = core
        .mark_pack_impact(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();

    assert_eq!(impact, no_card(0));
}

#[test]
fn unmarking_split_packs_reports_the_split_off_sample_only_when_it_has_choices() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let (_data, core) = scanned(&library);
    core.mark_pack(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();
    core.mark_pack(Path::new("Vendor/808 From Mars - 16bit/WAV"))
        .unwrap();
    core.rescan().unwrap();
    let split_off = "Vendor/808 From Mars - 16bit/WAV/Kick 01.wav";
    tag(&core, "techno", KICK_24);
    let unmark = Path::new("Vendor/808 From Mars - 16bit/WAV");

    assert_eq!(core.unmark_pack_impact(unmark).unwrap(), no_card(0));

    core.set_sound_type(&only(split_off), Some(SoundType::Kick))
        .unwrap();

    assert_eq!(core.unmark_pack_impact(unmark).unwrap(), no_card(1));
}

/// Every Version's Library-relative path with the identity of its Sample.
fn sample_of_each_version(core: &Core) -> HashMap<String, String> {
    core.list_samples()
        .unwrap()
        .into_iter()
        .flat_map(|row| {
            let versions = core.get_sample_detail(&row.id).unwrap().versions;
            versions.into_iter().map(move |v| (v.path, row.id.clone()))
        })
        .collect()
}

/// How many of `with_choices` had a Version that, after the Rescan, is no
/// longer theirs: what the prediction should have counted.
fn hidden_by_rescan(core: &Core, with_choices: &[&str]) -> usize {
    let before = sample_of_each_version(core);
    core.rescan().unwrap();
    let after = sample_of_each_version(core);
    with_choices
        .iter()
        .filter(|id| {
            before
                .iter()
                .any(|(path, old)| old == *id && after.get(path) != Some(old))
        })
        .count()
}

#[test]
fn each_prediction_matches_what_the_following_rescan_does() {
    let pack = "Vendor/808 From Mars/WAV";
    let sibling = "Vendor/808 From Mars - 16bit/WAV";
    let names = [
        "Kick 01", "Kick 02", "Snare 01", "Hat 01", "Clap 01", "Perc 01", "Rim 01",
    ];
    let library = names
        .iter()
        .fold(LibraryFixture::empty(), |lib, name| {
            lib.wav(&format!("{pack}/{name}.wav"), WavFormat::STEREO_24)
                .wav(&format!("{sibling}/{name}.wav"), WavFormat::MONO_16)
        })
        .wav("Vendor/SID From Mars/WAV/Lead 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Maschine/Kick.wav", WavFormat::MONO_16);
    let library_before = tree_hash(library.root());
    let (_data, core) = scanned(&library);
    let id = |name: &str| format!("{pack}/{name}.wav");

    tag(&core, "techno", &id("Kick 01"));
    let techno_kit = core.create_crate("Techno Kit").unwrap();
    core.add_to_crate(techno_kit.id, &[id("Kick 02")]).unwrap();
    core.check_samples(&[id("Snare 01")]).unwrap();
    core.choose_version(&id("Hat 01"), &format!("{sibling}/Hat 01.wav"))
        .unwrap();
    core.set_sound_type(&only(&id("Clap 01")), Some(SoundType::Perc))
        .unwrap();
    core.import(&format!(
        r#"{{"tags": [{{"path": "{}", "tags": ["dusty"]}}]}}"#,
        id("Perc 01")
    ))
    .unwrap();
    tag(&core, "lead", "Vendor/SID From Mars/WAV/Lead 01.wav");
    tag(&core, "mine", "Vendor/Maschine/Kick.wav");
    let with_choices = [
        id("Kick 01"),
        id("Kick 02"),
        id("Snare 01"),
        id("Hat 01"),
        id("Clap 01"),
        id("Perc 01"),
        "Vendor/SID From Mars/WAV/Lead 01.wav".to_string(),
        "Vendor/Maschine/Kick.wav".to_string(),
    ];
    let with_choices: Vec<&str> = with_choices.iter().map(String::as_str).collect();

    let mut predicted = Vec::new();
    let mut happened = Vec::new();
    for (mark, folder) in [
        (true, pack),
        (true, sibling),
        (false, sibling),
        (true, "Vendor"),
    ] {
        let folder = Path::new(folder);
        let impact = if mark {
            core.mark_pack_impact(folder).unwrap()
        } else {
            core.unmark_pack_impact(folder).unwrap()
        };
        if mark {
            core.mark_pack(folder).unwrap();
        } else {
            core.unmark_pack(folder).unwrap();
        }
        predicted.push(impact.samples_with_choices);
        happened.push(hidden_by_rescan(&core, &with_choices));
    }

    assert_eq!(happened, predicted);
    // Marking "Vendor" splits the 16bit sibling off again (its files now
    // belong to the Pack "Vendor") and hides the "Maschine" folder inside it.
    assert_eq!(predicted, vec![0, 6, 0, 7]);
    assert_eq!(tree_hash(library.root()), library_before);
}

#[test]
fn an_uploaded_sample_whose_identity_would_change_is_counted_while_the_card_is_plugged_in() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let library_before = tree_hash(library.root());
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount("M8", "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives.clone())).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card("M8").unwrap();
    core.choose_version(KICK_24, KICK_16).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &[KICK_24.to_string()]).unwrap();
    core.upload(kit).unwrap();
    // On the Card twice, but still one Sample.
    let live = core.create_crate("Live").unwrap().id;
    core.add_to_crate(live, &[KICK_24.to_string()]).unwrap();
    core.upload(live).unwrap();
    core.mark_pack(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();
    let sibling = Path::new("Vendor/808 From Mars - 16bit/WAV");

    assert_eq!(
        core.mark_pack_impact(sibling).unwrap(),
        PackChangeImpact {
            samples_with_choices: 1,
            samples_on_card: Some(1),
        }
    );

    drives.unmount("M8");
    assert_eq!(core.mark_pack_impact(sibling).unwrap(), no_card(1));

    drives.mount("M8", "M8", card.root(), GB);
    core.mark_pack(sibling).unwrap();
    core.rescan().unwrap();
    let ids: Vec<String> = core
        .list_samples()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, vec![KICK_16, KICK_24]);
    assert_eq!(core.samples_on_card().unwrap(), vec![KICK_24]);
    assert_eq!(tree_hash(library.root()), library_before);
}

#[test]
fn changing_the_library_root_hides_choices_only_when_there_are_some() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let (_data, core) = scanned(&library);
    let parent = library.root().parent().unwrap();

    assert!(!core.library_root_change_hides_choices(parent).unwrap());

    core.check_samples(&[KICK_24.to_string()]).unwrap();

    assert!(core.library_root_change_hides_choices(parent).unwrap());
    assert!(!core
        .library_root_change_hides_choices(library.root())
        .unwrap());
}

#[test]
fn an_uploaded_file_missing_from_the_card_is_not_counted() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let library_before = tree_hash(library.root());
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount("M8", "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card("M8").unwrap();
    core.choose_version(KICK_24, KICK_16).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_to_crate(kit, &[KICK_24.to_string()]).unwrap();
    let uploaded = core.upload(kit).unwrap().added;
    std::fs::remove_file(
        card.root()
            .join(uploaded[0].card_path.trim_start_matches('/')),
    )
    .unwrap();
    core.mark_pack(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();

    assert_eq!(
        core.mark_pack_impact(Path::new("Vendor/808 From Mars - 16bit/WAV"))
            .unwrap(),
        PackChangeImpact {
            samples_with_choices: 1,
            samples_on_card: Some(0),
        }
    );
    assert_eq!(tree_hash(library.root()), library_before);
}

#[test]
fn an_unreadable_record_file_leaves_the_card_count_out_but_still_counts_choices() {
    let library = kick_in_a_pack_and_its_16bit_sibling();
    let card = CardFixture::used();
    std::fs::create_dir_all(card.root().join("LIB")).unwrap();
    std::fs::write(card.root().join("LIB/sample-library.json"), b"not json").unwrap();
    let drives = FakeDrives::default();
    drives.mount("M8", "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card("M8").unwrap();
    tag(&core, "techno", KICK_24);
    core.mark_pack(Path::new("Vendor/808 From Mars/WAV"))
        .unwrap();
    let sibling = Path::new("Vendor/808 From Mars - 16bit/WAV");

    assert_eq!(core.mark_pack_impact(sibling).unwrap(), no_card(1));
    assert_eq!(core.unmark_pack_impact(sibling).unwrap(), no_card(0));
}
