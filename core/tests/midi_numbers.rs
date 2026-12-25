//! Multisamples whose notes are named by MIDI number (`SFM-MicroMoog1-60`),
//! and the numbered drum hits that are not.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{Core, LibraryQuery, LibraryRow, RowSelection};
use support::{CardFixture, FakeDrives, LibraryFixture, WavFormat, GB};
use tempfile::TempDir;

const PACK: &str = "Vendor/Micro From Mars/WAV";

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// Adds hits `base` + number, `base` being a folder and the start of a name.
fn numbered(
    library: LibraryFixture,
    base: &str,
    numbers: impl IntoIterator<Item = u32>,
) -> LibraryFixture {
    numbers.into_iter().fold(library, |lib, n| {
        lib.wav(&format!("{PACK}/{base}{n}.wav"), WavFormat::MONO_16)
    })
}

fn all() -> LibraryQuery {
    LibraryQuery {
        limit: 1000,
        ..LibraryQuery::default()
    }
}

fn rows(core: &Core) -> Vec<LibraryRow> {
    core.query_library(&all()).unwrap().rows
}

fn first_row() -> RowSelection {
    RowSelection {
        query: all(),
        rows: vec![0..1],
        ..RowSelection::default()
    }
}

fn moog(number: u32) -> String {
    format!("{PACK}/MicroMoog 1/SFM-MicroMoog1-{number}.wav")
}

#[test]
fn a_set_named_by_midi_number_is_one_multisample_with_note_names_in_pitch_order() {
    let library = LibraryFixture::empty().with_midi_numbered_set();
    let (_data, core) = scanned(&library);

    let rows = rows(&core);
    assert_eq!(rows.len(), 1);
    let set = rows[0].multisample.as_ref().unwrap();
    assert_eq!((set.name.as_str(), set.note_count), ("SFM-MicroMoog1", 61));
    let notes = core.multisample_notes(&set.id, &all()).unwrap();
    let shown: Vec<(&str, &str)> = notes
        .iter()
        .map(|n| (n.name.as_str(), n.note.as_deref().unwrap()))
        .collect();
    assert_eq!(
        shown[..3],
        [
            ("SFM-MicroMoog1-24", "C0"),
            ("SFM-MicroMoog1-25", "C#0"),
            ("SFM-MicroMoog1-26", "D0"),
        ]
    );
    assert_eq!(shown[35], ("SFM-MicroMoog1-59", "B2"));
    assert_eq!(shown[36], ("SFM-MicroMoog1-60", "C3"));
    assert_eq!(shown[60], ("SFM-MicroMoog1-84", "C5"));
}

#[test]
fn a_set_with_gaps_or_an_odd_start_or_end_note_is_a_multisample_too() {
    for (numbers, first, last) in [
        ((12..=84).collect::<Vec<_>>(), "C-1", "C5"),
        ((73..=97).filter(|&n| n != 82).collect(), "C#4", "C#6"),
        ((24..=59).collect(), "C0", "B2"),
        ((108..=127).collect(), "C7", "G8"),
        ((12..=31).collect(), "C-1", "G0"),
    ] {
        let library = numbered(
            LibraryFixture::empty(),
            "MicroMoog 1/SFM-MicroMoog1-",
            numbers,
        );
        let (_data, core) = scanned(&library);

        let sets = core.list_multisamples().unwrap();
        assert_eq!(sets.len(), 1, "{first} to {last}");
        assert_eq!(sets[0].notes.first().unwrap().note, first);
        assert_eq!(sets[0].notes.last().unwrap().note, last);
    }
}

#[test]
fn numbered_drum_hits_stay_series() {
    for (base, numbers) in [
        ("HHCH/HHCH-606_", 1..=102),
        ("Kit 3/Toms_2600 ", 13..=18),
        ("White Noise/Noise_2600 ", 25..=40),
        ("MicroMoog FX2/SFM-MicroMoogFX2-", 38..=53),
        ("Clap/Clap-MO ", 12..=30),
        ("Clap/Clap-MO ", 11..=60),
        ("Clap/Clap-MO ", 60..=128),
    ] {
        let count = numbers.clone().count();
        let library = numbered(LibraryFixture::empty(), base, numbers.clone());
        let (_data, core) = scanned(&library);

        let rows = rows(&core);
        assert_eq!(rows.len(), 1, "{base}{numbers:?}");
        let series = rows[0].series.as_ref();
        assert_eq!(
            series.map(|s| s.hit_count),
            Some(count),
            "{base}{numbers:?}"
        );
    }
}

#[test]
fn long_numbered_runs_sharing_a_folder_stay_series() {
    let flams = numbered(
        LibraryFixture::empty(),
        "Tom/Tom Lo 707 Mod Flam A ",
        20..=65,
    );
    let both = numbered(flams, "Tom/Tom Lo 707 Mod Flam B ", 20..=65);
    let (_data, core) = scanned(&both);

    let rows = rows(&core);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.series.is_some()));
}

#[test]
fn repeated_numbers_count_once_towards_a_set() {
    let plain = numbered(LibraryFixture::empty(), "Snare/SD ", 60..=70);
    let library = numbered(plain, "Snare/SD 0", 60..=70);
    let (_data, core) = scanned(&library);

    assert_eq!(core.list_multisamples().unwrap(), vec![]);
}

#[test]
fn its_row_plays_the_note_nearest_c3_and_checking_takes_its_cs() {
    let library = LibraryFixture::empty().with_midi_numbered_set();
    let (_data, core) = scanned(&library);

    assert_eq!(rows(&core)[0].id, moog(60));
    core.check_selected(&first_row()).unwrap();
    assert_eq!(
        core.checked_samples().unwrap(),
        [36, 48, 60, 72, 84].map(moog)
    );
}

const M8: &str = "1A2B-3C4D";

fn scanned_with_card(library: &LibraryFixture) -> (CardFixture, TempDir, Core) {
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data_dir.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.choose_card(M8).unwrap();
    (card, data_dir, core)
}

fn uploaded(core: &Core, crate_id: i64) -> Vec<String> {
    let added = core.upload(crate_id).unwrap().added;
    added.into_iter().map(|f| f.card_path).collect()
}

#[test]
fn an_uploaded_note_s_card_name_ends_in_its_note_name() {
    let library = numbered(LibraryFixture::empty(), "Set/Bass-", 24..=84);
    let (_card, _data, core) = scanned_with_card(&library);
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_selected_to_crate(kit, &first_row()).unwrap();
    core.add_to_crate(kit, &[format!("{PACK}/Set/Bass-61.wav")])
        .unwrap();

    assert_eq!(
        uploaded(&core, kit),
        [
            "/LIB/Kit/BASS/Micro Bass C1.wav",
            "/LIB/Kit/BASS/Micro Bass C2.wav",
            "/LIB/Kit/BASS/Micro Bass C3.wav",
            "/LIB/Kit/BASS/Micro Bass C#3.wav",
            "/LIB/Kit/BASS/Micro Bass C4.wav",
            "/LIB/Kit/BASS/Micro Bass C5.wav",
        ]
    );
}

#[test]
fn a_series_that_becomes_a_multisample_keeps_its_checks_crates_and_card_names() {
    let mut library = numbered(LibraryFixture::empty(), "Set/Bass-", 50..=60);
    let (_card, _data, core) = scanned_with_card(&library);
    let kit = core.create_crate("Kit").unwrap().id;
    let bass = |n: u32| format!("{PACK}/Set/Bass-{n}.wav");
    let chosen = [bass(51), bass(60)];
    core.check_samples(&chosen).unwrap();
    core.add_to_crate(kit, &chosen).unwrap();
    let old_names = [
        "/LIB/Kit/BASS/Micro Bass 51.wav",
        "/LIB/Kit/BASS/Micro Bass 60.wav",
    ];
    assert_eq!(uploaded(&core, kit), old_names);

    library = numbered(library, "Set/Bass-", 61..=80);
    core.rescan().unwrap();

    assert_eq!(core.list_multisamples().unwrap().len(), 1);
    assert_eq!(core.checked_samples().unwrap(), chosen);
    let members = core.crate_samples(kit).unwrap();
    assert_eq!(
        members.into_iter().map(|s| s.id).collect::<Vec<_>>(),
        chosen
    );
    core.add_to_crate(kit, &[bass(72)]).unwrap();
    let again = core.upload(kit).unwrap();
    assert_eq!(again.skipped, chosen);
    assert_eq!(again.added[0].card_path, "/LIB/Kit/BASS/Micro Bass C4.wav");
    drop(library);
}
