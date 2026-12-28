//! Which notes the row of a Multisample that is not joined, here one of toms,
//! stands for when it is Checked or added to a Crate: its Cs from C1 to C5.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{Core, LibraryQuery, RowSelection, SoundType, TagTarget};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const SET: &str = "Vendor/Synth Pack/WAV/Set";

/// A Library of one folder holding "Arp", then the Multisample "Pluck" with
/// these notes.
fn plucks<'a>(notes: impl IntoIterator<Item = &'a str>) -> (LibraryFixture, TempDir, Core) {
    let library = notes.into_iter().fold(
        LibraryFixture::empty().wav(&path("Arp"), WavFormat::MONO_16),
        |lib, note| lib.wav(&pluck(note), WavFormat::MONO_16),
    );
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    core.set_sound_type(&pluck_row(), Some(SoundType::Tom))
        .unwrap();
    (library, data_dir, core)
}

/// Every note from C-2 to G8, as real Multisamples have.
fn full_set() -> (LibraryFixture, TempDir, Core) {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B",
    ];
    let notes: Vec<String> = (0..128)
        .map(|midi| format!("{}{}", NAMES[midi % 12], midi as i32 / 12 - 2))
        .collect();
    plucks(notes.iter().map(String::as_str))
}

fn path(name: &str) -> String {
    format!("{SET}/{name}.wav")
}

fn pluck(note: &str) -> String {
    path(&format!("Pluck {note}"))
}

fn pluck_ids(notes: &[&str]) -> Vec<String> {
    notes.iter().map(|note| pluck(note)).collect()
}

fn searching(search: &str) -> LibraryQuery {
    LibraryQuery {
        search: search.into(),
        limit: 100,
        ..LibraryQuery::default()
    }
}

fn row(query: LibraryQuery, index: usize) -> RowSelection {
    RowSelection {
        query,
        rows: vec![index..index + 1],
        ..RowSelection::default()
    }
}

fn pluck_row() -> RowSelection {
    row(LibraryQuery::default(), 1)
}

/// What Checking the Multisample's row leaves checked.
fn checked_by_row(core: &Core, selection: &RowSelection) -> Vec<String> {
    core.clear_checks().unwrap();
    core.check_selected(selection).unwrap();
    core.checked_samples().unwrap()
}

fn members(core: &Core, crate_id: i64) -> Vec<String> {
    core.crate_samples(crate_id)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect()
}

const CS: [&str; 5] = ["C1", "C2", "C3", "C4", "C5"];

#[test]
fn a_full_set_s_row_takes_its_five_cs() {
    let (_library, _data, core) = full_set();
    let kit = core.create_crate("Kit").unwrap().id;

    let added = core.add_selected_to_crate(kit, &pluck_row()).unwrap();
    let again = core.add_selected_to_crate(kit, &pluck_row()).unwrap();

    assert_eq!(checked_by_row(&core, &pluck_row()), pluck_ids(&CS));
    assert_eq!(members(&core, kit), pluck_ids(&CS));
    assert_eq!((added.added, added.already_in), (5, 0));
    assert_eq!((again.added, again.already_in), (0, 5));
}

#[test]
fn a_set_gives_the_cs_it_has_or_else_its_one_note_closest_to_c3() {
    for (notes, taken) in [
        (vec!["C0", "C2", "D2", "C5", "C6"], vec!["C2", "C5"]),
        (vec!["C0", "E2", "G#3", "C6"], vec!["E2"]),
        (vec!["C-2", "C0", "C6"], vec!["C0"]),
        // As far below C3 as above: the lower, as the row plays.
        (vec!["A2", "D#3", "G4"], vec!["A2"]),
    ] {
        let (_library, _data, core) = plucks(notes);
        assert_eq!(checked_by_row(&core, &pluck_row()), pluck_ids(&taken));
    }
}

#[test]
fn with_a_search_or_filter_the_row_takes_among_the_notes_that_match() {
    let (_library, _data, core) = full_set();
    let tagged = pluck_ids(&["C#3", "A5", "C6"]);
    core.add_user_tag("keep", &TagTarget::Samples { ids: tagged })
        .unwrap();
    let by_tag = LibraryQuery {
        tags: vec!["keep".into()],
        ..LibraryQuery::default()
    };

    assert_eq!(
        checked_by_row(&core, &row(searching("4"), 0)),
        pluck_ids(&["C4"])
    );
    assert_eq!(checked_by_row(&core, &row(by_tag, 0)), pluck_ids(&["C#3"]));
}

#[test]
fn checking_every_shown_row_or_a_pack_follows_the_rule_and_unchecking_reaches_every_note() {
    let (_library, _data, core) = full_set();
    let pack = LibraryQuery {
        pack_group: Some("Vendor/Synth Pack".into()),
        ..LibraryQuery::default()
    };
    for query in [LibraryQuery::default(), pack] {
        assert_eq!(core.check_matching(&query).unwrap(), 6);
        let mut arp_and_cs = vec![path("Arp")];
        arp_and_cs.extend(pluck_ids(&CS));
        assert_eq!(core.checked_samples().unwrap(), arp_and_cs);

        core.check_samples(&pluck_ids(&["F#6"])).unwrap();
        assert_eq!(core.uncheck_matching(&query).unwrap(), 7);
        assert_eq!(core.check_summary().unwrap().count, 0);
    }
}

#[test]
fn unchecking_a_row_unchecks_notes_checked_by_hand_too() {
    let (_library, _data, core) = full_set();
    core.check_selected(&pluck_row()).unwrap();
    core.check_samples(&pluck_ids(&["F#6"])).unwrap();

    assert_eq!(core.uncheck_selected(&pluck_row()).unwrap(), 6);

    assert_eq!(core.check_summary().unwrap().count, 0);
}

#[test]
fn a_note_picked_by_hand_is_taken_whatever_its_pitch() {
    let (_library, _data, core) = full_set();
    let kit = core.create_crate("Kit").unwrap().id;
    let by_hand = RowSelection {
        samples: pluck_ids(&["F#6"]),
        ..RowSelection::default()
    };
    let row_and_note = RowSelection {
        samples: pluck_ids(&["C3", "F#6"]),
        ..pluck_row()
    };

    core.add_selected_to_crate(kit, &by_hand).unwrap();

    assert_eq!(members(&core, kit), pluck_ids(&["F#6"]));
    assert_eq!(
        checked_by_row(&core, &row_and_note),
        pluck_ids(&["C1", "C2", "C3", "C4", "C5", "F#6"])
    );
}

#[test]
fn in_a_crate_view_a_row_takes_all_the_notes_the_crate_holds() {
    let (_library, _data, core) = full_set();
    let kit = core.create_crate("Kit").unwrap().id;
    let copy = core.create_crate("Copy").unwrap().id;
    let held = pluck_ids(&["C2", "C3", "F#6"]);
    core.add_to_crate(kit, &held).unwrap();
    let in_kit = LibraryQuery {
        crate_id: Some(kit),
        ..LibraryQuery::default()
    };

    core.add_selected_to_crate(copy, &row(in_kit.clone(), 0))
        .unwrap();
    core.check_matching(&in_kit).unwrap();

    assert_eq!(members(&core, copy), held);
    assert_eq!(core.checked_samples().unwrap(), held);
    assert_eq!(checked_by_row(&core, &row(in_kit, 0)), held);
}

#[test]
fn user_tags_and_sound_types_still_reach_every_note() {
    let (_library, _data, core) = full_set();
    let selection = TagTarget::Selection {
        selection: pluck_row(),
    };

    assert_eq!(core.add_user_tag("dark", &selection).unwrap(), 128);
    assert_eq!(
        core.set_sound_type(&pluck_row(), Some(SoundType::Bass))
            .unwrap(),
        128
    );
}

#[test]
fn a_selection_counts_what_it_takes_apart_from_what_it_reaches() {
    let (_library, _data, core) = full_set();
    let both_rows = RowSelection {
        rows: vec![0..2],
        samples: pluck_ids(&["F#6"]),
        ..RowSelection::default()
    };

    assert_eq!(core.count_taken(&both_rows).unwrap(), 7);
    assert_eq!(core.count_selected(&both_rows).unwrap(), 129);
}

#[test]
fn a_multisample_s_row_lists_the_notes_it_takes() {
    let (_library, _data, core) = full_set();
    let kit = core.create_crate("Kit").unwrap().id;
    let held = pluck_ids(&["C2", "F#6"]);
    core.add_to_crate(kit, &held).unwrap();
    let in_kit = LibraryQuery {
        crate_id: Some(kit),
        ..searching("")
    };
    let taken = |query| {
        let row = core.query_library(&query).unwrap().rows.pop().unwrap();
        row.multisample.unwrap().taken
    };

    assert_eq!(taken(searching("pluck")), pluck_ids(&CS));
    assert_eq!(taken(searching("pluck f#")), pluck_ids(&["F#2"]));
    assert_eq!(taken(in_kit), held);
}

#[test]
fn a_pack_is_fully_checked_once_every_note_it_would_take_is() {
    let (_library, _data, core) = full_set();
    let pack = || {
        let pack = core.pack_groups().unwrap().remove(0);
        (pack.checked_count, pack.fully_checked)
    };
    assert_eq!(pack(), (0, false));

    core.check_matching(&LibraryQuery::default()).unwrap();
    assert_eq!(pack(), (6, true));
    core.check_samples(&pluck_ids(&["F#6"])).unwrap();
    assert_eq!(pack(), (7, true));
    core.uncheck_samples(&pluck_ids(&["C4"])).unwrap();
    assert_eq!(pack(), (6, false));
}
