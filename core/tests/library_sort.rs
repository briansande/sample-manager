//! Sorting the Library list by Name, Pack or Size.
// `rows` is a list of row ranges, so a one-range list is meant.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{Core, LibraryQuery, LibrarySort, RowSelection, SortColumn};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// Mono 16-bit WAVs of these lengths in frames, so each is 44 + 2 x frames bytes.
fn library(files: &[(&str, u32)]) -> LibraryFixture {
    files
        .iter()
        .fold(LibraryFixture::empty(), |lib, (path, frames)| {
            lib.wav_frames(path, WavFormat::MONO_16, *frames)
        })
}

/// In folder order: Bell, the Pluck Multisample, amber, Cone, Low.
fn mixed() -> LibraryFixture {
    library(&[
        ("Vendor/apex/WAV/Low.wav", 50),
        ("Vendor/Beta/WAV/amber.wav", 300),
        ("Vendor/Beta/WAV/Set/Bell.wav", 10),
        ("Vendor/Beta/WAV/Set/Pluck C2.wav", 100),
        ("Vendor/Beta/WAV/Set/Pluck D3.wav", 101),
        ("Vendor/Beta/WAV/Set/Pluck G3.wav", 102),
        ("Vendor/Coil/WAV/Cone.wav", 50),
    ])
}

fn sorted(column: SortColumn, descending: bool) -> LibraryQuery {
    LibraryQuery {
        sort: Some(LibrarySort { column, descending }),
        limit: 1000,
        ..LibraryQuery::default()
    }
}

/// The name each row shows.
fn names(core: &Core, query: &LibraryQuery) -> Vec<String> {
    core.query_library(query)
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.multisample.map_or(r.name, |m| m.name))
        .collect()
}

#[test]
fn rows_sort_by_the_name_they_show_whatever_its_case() {
    let (_data, core) = scanned(&mixed());

    assert_eq!(
        names(&core, &sorted(SortColumn::Name, false)),
        ["amber", "Bell", "Cone", "Low", "Pluck"]
    );
    assert_eq!(
        names(&core, &sorted(SortColumn::Name, true)),
        ["Pluck", "Low", "Cone", "Bell", "amber"]
    );
}

#[test]
fn rows_of_one_pack_stay_in_folder_order_in_both_directions() {
    let (_data, core) = scanned(&mixed());

    assert_eq!(
        names(&core, &sorted(SortColumn::Pack, false)),
        ["Low", "Bell", "Pluck", "amber", "Cone"]
    );
    assert_eq!(
        names(&core, &sorted(SortColumn::Pack, true)),
        ["Cone", "Bell", "Pluck", "amber", "Low"]
    );
}

#[test]
fn a_multisample_sorts_by_the_total_size_of_its_matching_notes() {
    let (_data, core) = scanned(&mixed());
    let sizes = |query: &LibraryQuery| -> Vec<u64> {
        let page = core.query_library(query).unwrap();
        page.rows.iter().map(|r| r.size).collect()
    };

    let all = sorted(SortColumn::Size, false);
    assert_eq!(
        names(&core, &all),
        ["Bell", "Cone", "Low", "amber", "Pluck"]
    );
    assert_eq!(sizes(&all), [64, 144, 144, 644, 738]);

    // Only the notes D3 and G3 match.
    let some = LibraryQuery {
        search: "Set 3".into(),
        ..sorted(SortColumn::Size, false)
    };
    assert_eq!(sizes(&some), [494]);
    let notes = core
        .multisample_notes("Vendor/Beta/WAV/Set/Pluck", &some)
        .unwrap();
    assert_eq!(notes.iter().map(|n| n.size).collect::<Vec<_>>(), [246, 248]);
}

#[test]
fn choosing_another_version_changes_the_size_and_the_place() {
    let small = "Vendor/Kit - 16bit/WAV/Kick.wav";
    let library = library(&[(small, 10), ("Vendor/Kit/WAV/Snare.wav", 40)]).wav_frames(
        "Vendor/Kit/WAV/Kick.wav",
        WavFormat::STEREO_24,
        100,
    );
    let (_data, core) = scanned(&library);
    let by_size = sorted(SortColumn::Size, false);
    assert_eq!(names(&core, &by_size), ["Snare", "Kick"]);

    core.choose_version("Vendor/Kit/WAV/Kick.wav", small)
        .unwrap();

    assert_eq!(names(&core, &by_size), ["Kick", "Snare"]);
    assert_eq!(core.query_library(&by_size).unwrap().rows[0].size, 64);
}

#[test]
fn paging_through_ties_gives_every_row_once() {
    let paths: Vec<String> = (0..25)
        .map(|n| format!("Vendor/Kit/WAV/{n:02}/Hit.wav"))
        .collect();
    let files: Vec<(&str, u32)> = paths.iter().map(|p| (p.as_str(), 8)).collect();
    let (_data, core) = scanned(&library(&files));

    for column in [SortColumn::Name, SortColumn::Pack, SortColumn::Size] {
        for descending in [false, true] {
            let mut seen = Vec::new();
            for offset in (0..28).step_by(7) {
                let page = core
                    .query_library(&LibraryQuery {
                        offset,
                        limit: 7,
                        ..sorted(column, descending)
                    })
                    .unwrap();
                assert_eq!(page.total, 25);
                seen.extend(page.rows.into_iter().map(|r| r.id));
            }
            assert_eq!(seen, paths);
        }
    }
}

#[test]
fn sorting_combines_with_filters_and_a_crate() {
    let (_data, core) = scanned(&mixed());
    let kit = core.create_crate("Kit").unwrap();
    let ids = ["Vendor/Coil/WAV/Cone.wav", "Vendor/Beta/WAV/amber.wav"];
    core.add_to_crate(kit.id, &ids.map(String::from)).unwrap();

    let in_pack = LibraryQuery {
        pack_group: Some("Vendor/Beta".into()),
        ..sorted(SortColumn::Name, true)
    };
    let in_crate = LibraryQuery {
        crate_id: Some(kit.id),
        ..sorted(SortColumn::Size, false)
    };

    assert_eq!(names(&core, &in_pack), ["Pluck", "Bell", "amber"]);
    assert_eq!(names(&core, &in_crate), ["Cone", "amber"]);
}

#[test]
fn the_order_follows_a_change_to_what_matches() {
    let (_data, core) = scanned(&mixed());
    let kit = core.create_crate("Kit").unwrap();
    let query = LibraryQuery {
        crate_id: Some(kit.id),
        ..sorted(SortColumn::Name, false)
    };
    assert_eq!(names(&core, &query), Vec::<String>::new());

    core.add_to_crate(kit.id, &["Vendor/apex/WAV/Low.wav".into()])
        .unwrap();

    assert_eq!(names(&core, &query), ["Low"]);
}

#[test]
fn a_selection_in_a_sorted_list_reaches_the_rows_shown_there() {
    let (_data, core) = scanned(&mixed());
    let reached = |column, descending, rows| {
        core.selected_samples(&RowSelection {
            query: sorted(column, descending),
            rows,
            ..RowSelection::default()
        })
        .unwrap()
    };

    // Bell and Cone.
    assert_eq!(
        reached(SortColumn::Name, false, vec![1..3]),
        ["Vendor/Beta/WAV/Set/Bell.wav", "Vendor/Coil/WAV/Cone.wav"]
    );
    // Pluck, then amber apart from it.
    assert_eq!(
        reached(SortColumn::Name, true, vec![0..1, 4..5]),
        [
            "Vendor/Beta/WAV/Set/Pluck C2.wav",
            "Vendor/Beta/WAV/Set/Pluck D3.wav",
            "Vendor/Beta/WAV/Set/Pluck G3.wav",
            "Vendor/Beta/WAV/amber.wav",
        ]
    );
    assert_eq!(reached(SortColumn::Size, false, vec![0..5]).len(), 7);
    // Rows past the end of the list are no rows.
    assert_eq!(
        reached(SortColumn::Pack, false, vec![4..9, 20..30]),
        ["Vendor/Coil/WAV/Cone.wav"]
    );
}

#[test]
fn a_selected_multisample_reaches_only_its_matching_notes() {
    let (_data, core) = scanned(&mixed());

    core.check_selected(&RowSelection {
        query: LibraryQuery {
            search: "Set 3".into(),
            ..sorted(SortColumn::Size, true)
        },
        rows: vec![0..1],
        ..RowSelection::default()
    })
    .unwrap();

    assert_eq!(
        core.checked_samples().unwrap(),
        [
            "Vendor/Beta/WAV/Set/Pluck D3.wav",
            "Vendor/Beta/WAV/Set/Pluck G3.wav"
        ]
    );
}

#[test]
fn check_all_shown_checks_the_same_samples_whatever_the_sort() {
    let (_data, core) = scanned(&mixed());

    let checked = core
        .check_matching(&LibraryQuery {
            pack: Some("Beta".into()),
            ..sorted(SortColumn::Size, true)
        })
        .unwrap();

    assert_eq!(checked, 5);
}

#[test]
fn a_samples_row_can_be_found_in_the_list() {
    let (_data, core) = scanned(&mixed());
    let position = |query: &LibraryQuery, id: &str| core.library_position(query, id).unwrap();

    let by_size = sorted(SortColumn::Size, false);
    assert_eq!(position(&by_size, "Vendor/Beta/WAV/amber.wav"), Some(3));
    // Any note finds its Multisample's row.
    assert_eq!(
        position(&by_size, "Vendor/Beta/WAV/Set/Pluck D3.wav"),
        Some(4)
    );
    let unsorted = LibraryQuery::default();
    assert_eq!(position(&unsorted, "Vendor/Coil/WAV/Cone.wav"), Some(3));
    let searched = LibraryQuery {
        search: "bell".into(),
        ..by_size
    };
    assert_eq!(position(&searched, "Vendor/Beta/WAV/amber.wav"), None);
}

#[test]
fn a_catalog_from_before_sizes_were_kept_by_sample_shows_them_without_a_rescan() {
    let (data, core) = scanned(&mixed());
    drop(core);
    rusqlite::Connection::open(data.path().join("catalog.sqlite"))
        .unwrap()
        .execute_batch(
            "DROP INDEX samples_by_list_key_with_size;
             ALTER TABLE samples DROP COLUMN default_size;",
        )
        .unwrap();

    let core = Core::open(data.path()).unwrap();

    let page = core
        .query_library(&sorted(SortColumn::Size, false))
        .unwrap();
    assert_eq!(
        page.rows.iter().map(|r| r.size).collect::<Vec<_>>(),
        [64, 144, 144, 644, 738]
    );
}

#[test]
fn a_multisamples_size_counts_the_chosen_version_of_each_note() {
    let small = "Vendor/Keys - 16bit/WAV/Set/Pluck C2.wav";
    let library = library(&[
        (small, 10),
        ("Vendor/Keys/WAV/Set/Pluck D3.wav", 20),
        ("Vendor/Keys/WAV/Set/Pluck G3.wav", 30),
    ])
    .wav_frames(
        "Vendor/Keys/WAV/Set/Pluck C2.wav",
        WavFormat::STEREO_24,
        100,
    );
    let (_data, core) = scanned(&library);
    let by_size = sorted(SortColumn::Size, false);
    let size = || core.query_library(&by_size).unwrap().rows[0].size;
    assert_eq!(size(), 644 + 84 + 104);

    core.choose_version("Vendor/Keys/WAV/Set/Pluck C2.wav", small)
        .unwrap();

    assert_eq!(size(), 64 + 84 + 104);
}
