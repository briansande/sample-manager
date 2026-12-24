//! Multisamples in the Library query: one row per Multisample, whose notes are
//! fetched on their own when the row is expanded.

mod support;

use sample_library_core::{Core, LibraryQuery, LibraryRow, MultisampleSummary};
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

/// One folder holding a four-note Multisample with no C3, between two
/// ordinary Samples.
fn library() -> LibraryFixture {
    [
        "Arp.wav",
        "Pluck C2.wav",
        "Pluck D3.wav",
        "Pluck G3.wav",
        "Pluck C5.wav",
        "Zap.wav",
    ]
    .iter()
    .fold(LibraryFixture::empty(), |lib, name| {
        lib.wav(&format!("{SET}/{name}"), WavFormat::MONO_16)
    })
}

fn all() -> LibraryQuery {
    LibraryQuery {
        limit: 1000,
        ..LibraryQuery::default()
    }
}

fn path(name: &str) -> String {
    format!("{SET}/{name}")
}

fn ids(rows: &[LibraryRow]) -> Vec<String> {
    rows.iter().map(|r| r.id.clone()).collect()
}

fn pluck(note_count: usize, taken: &[&str]) -> Option<MultisampleSummary> {
    Some(MultisampleSummary {
        id: path("Pluck"),
        name: "Pluck".into(),
        note_count,
        taken: taken.iter().map(|name| path(name)).collect(),
    })
}

#[test]
fn a_multisample_is_one_row_standing_for_its_note_nearest_c3() {
    let (_data, core) = scanned(&library());

    let page = core.query_library(&all()).unwrap();

    assert_eq!(page.total, 3);
    assert_eq!(
        ids(&page.rows),
        vec![path("Arp.wav"), path("Pluck D3.wav"), path("Zap.wav")]
    );
    let row = &page.rows[1];
    assert_eq!(row.multisample, pluck(4, &["Pluck C2.wav", "Pluck C5.wav"]));
    assert_eq!(row.note.as_deref(), Some("D3"));
    assert_eq!(page.rows[0].multisample, None);
    assert_eq!(page.rows[0].note, None);
}

#[test]
fn paging_counts_a_multisample_once_and_never_splits_it() {
    let (_data, core) = scanned(&library());
    let page = |offset| {
        core.query_library(&LibraryQuery {
            offset,
            limit: 1,
            ..LibraryQuery::default()
        })
        .unwrap()
    };

    let pages: Vec<_> = (0..4).map(page).collect();

    assert!(pages.iter().all(|p| p.total == 3));
    assert_eq!(ids(&pages[0].rows), vec![path("Arp.wav")]);
    assert_eq!(ids(&pages[1].rows), vec![path("Pluck D3.wav")]);
    assert_eq!(
        pages[1].rows[0].multisample,
        pluck(4, &["Pluck C2.wav", "Pluck C5.wav"])
    );
    assert_eq!(ids(&pages[2].rows), vec![path("Zap.wav")]);
    assert!(pages[3].rows.is_empty());
}

#[test]
fn a_multisamples_notes_come_in_pitch_order() {
    let (_data, core) = scanned(&library());

    let notes = core.multisample_notes(&path("Pluck"), &all()).unwrap();

    assert_eq!(
        ids(&notes),
        vec![
            path("Pluck C2.wav"),
            path("Pluck D3.wav"),
            path("Pluck G3.wav"),
            path("Pluck C5.wav")
        ]
    );
    let names: Vec<_> = notes.iter().map(|n| n.note.as_deref()).collect();
    assert_eq!(names, vec![Some("C2"), Some("D3"), Some("G3"), Some("C5")]);
    assert!(notes.iter().all(|n| n.multisample.is_none()));
}

#[test]
fn a_search_matching_only_some_notes_still_lists_the_multisample_with_those_notes() {
    let (_data, core) = scanned(&library());
    let query = LibraryQuery {
        search: "pluck g3".into(),
        ..all()
    };

    let page = core.query_library(&query).unwrap();
    let notes = core.multisample_notes(&path("Pluck"), &query).unwrap();

    assert_eq!(page.total, 1);
    assert_eq!(ids(&page.rows), vec![path("Pluck G3.wav")]);
    assert_eq!(page.rows[0].multisample, pluck(1, &["Pluck G3.wav"]));
    assert_eq!(ids(&notes), vec![path("Pluck G3.wav")]);
}

#[test]
fn a_crate_filter_lists_only_the_crates_samples_grouped_the_same_way() {
    let (_data, core) = scanned(&library());
    let crate_ = core.create_crate("Keys").unwrap();
    core.add_to_crate(
        crate_.id,
        &[path("Zap.wav"), path("Pluck G3.wav"), path("Pluck C5.wav")],
    )
    .unwrap();
    let query = LibraryQuery {
        crate_id: Some(crate_.id),
        ..all()
    };

    let page = core.query_library(&query).unwrap();
    let notes = core.multisample_notes(&path("Pluck"), &query).unwrap();

    assert_eq!(page.total, 2);
    assert_eq!(ids(&page.rows), vec![path("Pluck G3.wav"), path("Zap.wav")]);
    assert_eq!(
        page.rows[0].multisample,
        pluck(2, &["Pluck C5.wav", "Pluck G3.wav"])
    );
    assert_eq!(
        ids(&notes),
        vec![path("Pluck G3.wav"), path("Pluck C5.wav")]
    );
}
