//! A Selection: rows of the Library view picked together, which the core turns
//! into the Samples a right-click action reaches.
// `rows` is a list of row ranges, so a one-range list is meant.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{Core, Error, LibraryQuery, RowSelection};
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
