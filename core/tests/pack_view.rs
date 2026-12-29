mod support;

use sample_library_core::{Core, LibraryQuery, PackGroup, RowSelection, SoundType, TagTarget};
use std::collections::HashMap;
use support::{CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// (path, name, Samples, rows, checked) of every Pack-group.
fn summaries(packs: &[PackGroup]) -> Vec<(&str, &str, usize, usize, usize)> {
    packs
        .iter()
        .map(|p| {
            (
                p.path.as_str(),
                p.name.as_str(),
                p.sample_count,
                p.row_count,
                p.checked_count,
            )
        })
        .collect()
}

#[test]
fn each_pack_group_is_listed_once_by_name_with_its_samples_and_rows() {
    let library = LibraryFixture::typical()
        .with_multisample_sets()
        .wav("Vendor/acid From Mars/Line 01.wav", WavFormat::MONO_16)
        .wav("Loose.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert_eq!(
        summaries(&core.pack_groups().unwrap()),
        vec![
            ("Vendor/808 From Mars", "808 From Mars", 3, 3, 0),
            (
                "Vendor/808 From Mars - Legacy",
                "808 From Mars - Legacy",
                1,
                1,
                0
            ),
            ("Vendor/acid From Mars", "acid From Mars", 1, 1, 0),
            ("Vendor/SID From Mars", "SID From Mars", 1, 1, 0),
            // Seven notes in one Multisample row, and four Samples beside it.
            ("Vendor/Synth From Mars", "Synth From Mars", 11, 5, 0),
        ]
    );
}

#[test]
fn checks_tags_and_crates_survive_the_upgrade_that_adds_pack_groups() {
    const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
    let library = LibraryFixture::typical();
    let (data, core) = scanned(&library);
    let kick = vec![KICK.to_string()];
    core.check_samples(&kick).unwrap();
    let samples = TagTarget::Samples { ids: kick.clone() };
    core.add_user_tag("techno", &samples).unwrap();
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &kick).unwrap();
    drop(core);
    // The Catalog as the app left it before Pack-groups were recorded.
    rusqlite::Connection::open(data.path().join("catalog.sqlite"))
        .unwrap()
        .execute_batch(
            "DROP INDEX samples_by_pack_group;
             ALTER TABLE samples DROP COLUMN pack_group;
             PRAGMA user_version = 3;",
        )
        .unwrap();

    let core = Core::open(data.path()).unwrap();
    assert_eq!(core.pack_groups().unwrap(), vec![]);
    core.rescan().unwrap();

    assert_eq!(core.pack_groups().unwrap()[0].checked_count, 1);
    assert_eq!(core.checked_samples().unwrap(), kick);
    assert_eq!(core.user_tag_names().unwrap(), vec!["techno"]);
    assert_eq!(core.list_crates().unwrap()[0].sample_count, 1);
}

fn pack_query(path: &str) -> LibraryQuery {
    LibraryQuery {
        pack_group: Some(path.into()),
        limit: 100,
        ..LibraryQuery::default()
    }
}

/// Ids of the rows shown on opening a Pack.
fn opened(core: &Core, path: &str) -> Vec<String> {
    let page = core.query_library(&pack_query(path)).unwrap();
    assert_eq!(page.total, page.rows.len());
    page.rows.into_iter().map(|r| r.id).collect()
}

#[test]
fn same_named_packs_open_and_check_only_their_own_samples() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Drums/Kick 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Drums/Kick 02.wav", WavFormat::MONO_16)
        .wav("Other/drums/Snare 01.wav", WavFormat::MONO_16)
        .wav("Other/Bass/Sub 01.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert_eq!(opened(&core, "Other/drums"), ["Other/drums/Snare 01.wav"]);
    assert_eq!(
        opened(&core, "Vendor/Drums"),
        ["Vendor/Drums/Kick 01.wav", "Vendor/Drums/Kick 02.wav"]
    );
    assert_eq!(core.check_matching(&pack_query("Vendor/Drums")).unwrap(), 2);

    let packs = core.pack_groups().unwrap();
    assert_eq!(
        summaries(&packs),
        vec![
            ("Other/Bass", "Bass", 1, 1, 0),
            ("Other/drums", "drums", 1, 1, 0),
            ("Vendor/Drums", "Drums", 2, 2, 2),
        ]
    );
    // The folder is there only to tell the two Drums apart.
    let folders: Vec<_> = packs
        .iter()
        .map(|p| p.shared_name_folder.as_deref())
        .collect();
    assert_eq!(folders, [None, Some("Other"), Some("Vendor")]);
}

#[test]
fn a_pack_marked_inside_another_is_apart_from_it() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Big Pack/Kick 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Big Pack/Extras/Deep/Hat 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Big Pack/Extras/Deep/Hat 02.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    core.mark_pack("Vendor/Big Pack/Extras/Deep".as_ref())
        .unwrap();
    core.rescan().unwrap();

    core.check_matching(&pack_query("Vendor/Big Pack")).unwrap();

    assert_eq!(
        summaries(&core.pack_groups().unwrap()),
        vec![
            ("Vendor/Big Pack", "Big Pack", 1, 1, 1),
            ("Vendor/Big Pack/Extras/Deep", "Deep", 2, 2, 0),
        ]
    );
    assert_eq!(
        opened(&core, "Vendor/Big Pack"),
        ["Vendor/Big Pack/Kick 01.wav"]
    );
    assert_eq!(
        opened(&core, "Vendor/Big Pack/Extras/Deep"),
        [
            "Vendor/Big Pack/Extras/Deep/Hat 01.wav",
            "Vendor/Big Pack/Extras/Deep/Hat 02.wav"
        ]
    );
    core.uncheck_matching(&pack_query("Vendor/Big Pack"))
        .unwrap();
    core.check_matching(&pack_query("Vendor/Big Pack/Extras/Deep"))
        .unwrap();
    let checked: Vec<_> = core
        .pack_groups()
        .unwrap()
        .iter()
        .map(|p| p.checked_count)
        .collect();
    assert_eq!(checked, [0, 2]);
}

#[test]
fn unchecking_a_pack_reaches_every_note_and_no_other_pack() {
    let library = LibraryFixture::typical().with_multisample_sets();
    let (_data, core) = scanned(&library);
    let synth = pack_query("Vendor/Synth From Mars");
    let everything = RowSelection {
        samples: core
            .list_samples()
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect(),
        ..RowSelection::default()
    };
    assert_eq!(core.check_selected(&everything).unwrap(), 10);

    assert_eq!(core.uncheck_matching(&synth).unwrap(), 5);

    assert_eq!(core.check_summary().unwrap().count, 5);
    // The four Samples beside the Multisample, and the Multisample as one.
    assert_eq!(core.check_matching(&synth).unwrap(), 5);
}

#[test]
fn a_check_on_a_sample_gone_from_the_library_is_not_counted_on_its_pack() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    core.check_matching(&pack_query("Vendor/808 From Mars"))
        .unwrap();
    std::fs::remove_file(
        library
            .root()
            .join("Vendor/808 From Mars/WAV/Kicks/Kick 02.wav"),
    )
    .unwrap();
    core.rescan().unwrap();

    assert_eq!(
        summaries(&core.pack_groups().unwrap())[0],
        ("Vendor/808 From Mars", "808 From Mars", 2, 2, 2)
    );
}

#[test]
fn each_pack_counts_its_samples_on_the_card() {
    let library = LibraryFixture::empty()
        .wav("Vendor/Drums/Kick 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Drums/Kick 02.wav", WavFormat::MONO_16)
        .wav("Vendor/Drums/Kick 03.wav", WavFormat::MONO_16)
        .wav("Other/drums/Snare 01.wav", WavFormat::MONO_16)
        .wav("Other/Bass/Sub 01.wav", WavFormat::MONO_16);
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives.clone())).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    assert_eq!(core.packs_on_card().unwrap(), HashMap::new());
    drives.mount("M8", "M8", card.root(), GB);
    core.choose_card("M8").unwrap();
    let counts = |counts: &[(&str, usize)]| -> HashMap<String, usize> {
        counts.iter().map(|(p, n)| (p.to_string(), *n)).collect()
    };
    for path in ["Vendor/Drums", "Other/drums"] {
        core.check_matching(&pack_query(path)).unwrap();
    }
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_checked_to_crate(kit).unwrap();
    core.upload(kit).unwrap();

    assert_eq!(
        core.packs_on_card().unwrap(),
        counts(&[("Vendor/Drums", 3), ("Other/drums", 1)])
    );

    // One Removed, one deleted on the M8, one gone from the Library.
    core.remove_from_card(&["/LIB/Kit/KICK/Drums Kick 01.wav".to_string()])
        .unwrap();
    std::fs::remove_file(card.root().join("LIB/Kit/KICK/Drums Kick 02.wav")).unwrap();
    std::fs::remove_file(library.root().join("Other/drums/Snare 01.wav")).unwrap();
    core.rescan().unwrap();
    assert_eq!(
        core.packs_on_card().unwrap(),
        counts(&[("Vendor/Drums", 1)])
    );

    drives.unmount("M8");
    assert_eq!(core.packs_on_card().unwrap(), HashMap::new());
}

#[test]
fn a_pack_says_what_sounds_it_holds_counting_a_multisample_once() {
    let library = LibraryFixture::typical()
        .with_multisample_sets()
        .wav(
            "Legowelt/Wizardry/BASEDRUMS/Basedrum 001.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "Legowelt/Wizardry/BASEDRUMS/Basedrum 002.wav",
            WavFormat::MONO_16,
        )
        .wav("Legowelt/Wizardry/FXLaser.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    let pack = |name: &str| {
        let packs = core.pack_groups().unwrap();
        packs.into_iter().find(|p| p.name == name).unwrap()
    };

    assert_eq!(
        pack("Wizardry").sound_types,
        vec![(SoundType::Kick, 2), (SoundType::Fx, 1)]
    );
    // Eleven Samples, seven of them the notes of one Multisample.
    let synth: usize = pack("Synth From Mars")
        .sound_types
        .iter()
        .map(|t| t.1)
        .sum();
    assert_eq!(synth, 5);
}

#[test]
fn bells_are_percussion_unless_they_are_the_notes_of_a_multisample() {
    let mut library = LibraryFixture::typical()
        .wav("Vendor/Hits/Bell Air 01.wav", WavFormat::MONO_16)
        .wav("Vendor/Juno/106 SYnth Basic.wav", WavFormat::MONO_16)
        .wav(
            "Vendor/Oberheim Matrix 1000/Egelsynth.wav",
            WavFormat::MONO_16,
        );
    for note in ["C2", "E2", "G2", "C3", "E3", "G3", "C4"] {
        library = library.wav(
            &format!("Vendor/Keys/Tubular Bells/TBells {note}.wav"),
            WavFormat::MONO_16,
        );
    }
    let (_data, core) = scanned(&library);
    let packs = core.pack_groups().unwrap();
    let types = |name: &str| {
        packs
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .sound_types
            .clone()
    };

    assert_eq!(types("Hits"), vec![(SoundType::Perc, 1)]);
    assert_eq!(types("Keys"), vec![(SoundType::Synth, 1)]);
    assert_eq!(types("Juno"), vec![(SoundType::Synth, 1)]);
    assert_eq!(types("Oberheim Matrix 1000"), vec![(SoundType::Synth, 1)]);
}
