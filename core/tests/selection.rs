//! A Selection: rows of the Library view picked together, which the core turns
//! into the Samples a right-click action reaches.
// `rows` is a list of row ranges, so a one-range list is meant.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{Core, Error, LibraryQuery, RowSelection, TagTarget, UserTagCount};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const SET: &str = "Vendor/Synth Pack/WAV/Set";

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// Rows in list order: Arp, Bell, the Pluck Multisample, Zap.
fn library() -> LibraryFixture {
    [
        "Arp.wav",
        "Bell.wav",
        "Pluck C2.wav",
        "Pluck D3.wav",
        "Pluck G3.wav",
        "Zap.wav",
    ]
    .iter()
    .fold(LibraryFixture::empty(), |lib, name| {
        lib.wav(&format!("{SET}/{name}"), WavFormat::MONO_16)
    })
}

fn path(name: &str) -> String {
    format!("{SET}/{name}")
}

#[test]
fn a_range_of_rows_is_the_samples_shown_there() {
    let (_data, core) = scanned(&library());

    let samples = core
        .selected_samples(&RowSelection {
            rows: vec![0..2],
            ..RowSelection::default()
        })
        .unwrap();

    assert_eq!(samples, vec![path("Arp.wav"), path("Bell.wav")]);
}

#[test]
fn a_multisample_row_stands_for_every_note_matching_the_query() {
    let (_data, core) = scanned(&library());

    let all = core
        .selected_samples(&RowSelection {
            rows: vec![2..3],
            ..RowSelection::default()
        })
        .unwrap();
    let searched = core
        .selected_samples(&RowSelection {
            query: LibraryQuery {
                search: "3".into(),
                ..LibraryQuery::default()
            },
            rows: vec![0..1],
            ..RowSelection::default()
        })
        .unwrap();

    assert_eq!(
        all,
        vec![
            path("Pluck C2.wav"),
            path("Pluck D3.wav"),
            path("Pluck G3.wav")
        ]
    );
    assert_eq!(searched, vec![path("Pluck D3.wav"), path("Pluck G3.wav")]);
}

#[test]
fn rows_and_single_samples_together_reach_each_sample_once() {
    let (_data, core) = scanned(&library());

    let samples = core
        .selected_samples(&RowSelection {
            rows: vec![3..4, 0..1],
            samples: vec![path("Pluck G3.wav"), path("Zap.wav")],
            ..RowSelection::default()
        })
        .unwrap();

    assert_eq!(
        samples,
        vec![path("Arp.wav"), path("Pluck G3.wav"), path("Zap.wav")]
    );
}

#[test]
fn a_sample_not_in_the_catalog_fails() {
    let (_data, core) = scanned(&library());

    let result = core.selected_samples(&RowSelection {
        samples: vec![path("Gone.wav")],
        ..RowSelection::default()
    });

    assert!(matches!(result, Err(Error::UnknownSample(id)) if id == path("Gone.wav")));
}

/// Ctrl+A, then Ctrl-click on Bell: every shown row but the second.
fn all_but_bell() -> RowSelection {
    RowSelection {
        rows: vec![0..1, 2..4],
        ..RowSelection::default()
    }
}

#[test]
fn checking_a_selection_checks_every_sample_it_reaches() {
    let (_data, core) = scanned(&library());

    let newly = core.check_selected(&all_but_bell()).unwrap();

    let all_but_bell = vec![
        path("Arp.wav"),
        path("Pluck C2.wav"),
        path("Pluck D3.wav"),
        path("Pluck G3.wav"),
        path("Zap.wav"),
    ];
    assert_eq!(newly, 5);
    assert_eq!(core.checked_samples().unwrap(), all_but_bell);
}

#[test]
fn unchecking_a_selection_leaves_the_rest_checked() {
    let (_data, core) = scanned(&library());
    core.check_selected(&RowSelection {
        rows: vec![0..4],
        ..RowSelection::default()
    })
    .unwrap();

    let unchecked = core.uncheck_selected(&all_but_bell()).unwrap();

    assert_eq!(unchecked, 5);
    assert_eq!(core.checked_samples().unwrap(), vec![path("Bell.wav")]);
}

#[test]
fn a_selection_counts_the_samples_it_reaches() {
    let (_data, core) = scanned(&library());

    assert_eq!(core.count_selected(&all_but_bell()).unwrap(), 5);
}

#[test]
fn user_tags_go_on_and_come_off_every_sample_a_selection_reaches() {
    let (_data, core) = scanned(&library());
    let selection = TagTarget::Selection {
        selection: all_but_bell(),
    };
    core.add_user_tag(
        "dark",
        &TagTarget::Samples {
            ids: vec![path("Bell.wav"), path("Zap.wav")],
        },
    )
    .unwrap();

    let added = core.add_user_tag("Dark", &selection).unwrap();
    let tags = core.user_tags_on(&selection).unwrap();
    let removed = core.remove_user_tag("dark", &selection).unwrap();

    assert_eq!(added, 4);
    assert_eq!(
        tags,
        vec![UserTagCount {
            name: "dark".into(),
            samples: 5
        }]
    );
    assert_eq!(removed, 5);
    assert_eq!(
        core.user_tags_on(&TagTarget::Samples {
            ids: vec![path("Bell.wav")]
        })
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn every_row_of_a_crate_view_is_the_crate_s_samples() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &[path("Zap.wav"), path("Bell.wav")])
        .unwrap();

    let checked = core
        .check_selected(&RowSelection {
            query: LibraryQuery {
                crate_id: Some(kit.id),
                ..LibraryQuery::default()
            },
            rows: vec![0..2],
            ..RowSelection::default()
        })
        .unwrap();

    assert_eq!(checked, 2);
    assert_eq!(
        core.checked_samples().unwrap(),
        vec![path("Bell.wav"), path("Zap.wav")]
    );
}

#[test]
fn adding_a_selection_to_a_crate_tells_new_samples_from_ones_already_in_it() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap();
    core.add_to_crate(kit.id, &[path("Zap.wav"), path("Bell.wav")])
        .unwrap();

    let first = core.add_selected_to_crate(kit.id, &all_but_bell()).unwrap();
    let again = core.add_selected_to_crate(kit.id, &all_but_bell()).unwrap();

    assert_eq!((first.added, first.already_in), (4, 1));
    assert_eq!((again.added, again.already_in), (0, 5));
    assert_eq!(core.list_crates().unwrap()[0].sample_count, 6);
}

#[test]
fn adding_a_multisample_row_to_a_crate_adds_the_notes_matching_the_query() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap();

    core.add_selected_to_crate(
        kit.id,
        &RowSelection {
            query: LibraryQuery {
                search: "3".into(),
                ..LibraryQuery::default()
            },
            rows: vec![0..1],
            ..RowSelection::default()
        },
    )
    .unwrap();

    let members: Vec<String> = core
        .crate_samples(kit.id)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(members, vec![path("Pluck D3.wav"), path("Pluck G3.wav")]);
}

#[test]
fn adding_a_selection_with_an_unknown_sample_or_crate_fails_and_adds_nothing() {
    let (_data, core) = scanned(&library());
    let kit = core.create_crate("Kit").unwrap();
    let with_gone = RowSelection {
        rows: vec![0..2],
        samples: vec![path("Gone.wav")],
        ..RowSelection::default()
    };

    let unknown_sample = core.add_selected_to_crate(kit.id, &with_gone);
    let unknown_crate = core.add_selected_to_crate(kit.id + 1, &all_but_bell());

    assert!(matches!(unknown_sample, Err(Error::UnknownSample(id)) if id == path("Gone.wav")));
    assert!(matches!(unknown_crate, Err(Error::UnknownCrate(id)) if id == kit.id + 1));
    assert_eq!(core.list_crates().unwrap()[0].sample_count, 0);
}
