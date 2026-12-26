//! The Library query stays fast with a Catalog the size of the real Library.
//! Slow to set up (it writes 150k WAVs), so it runs only when asked:
//! `cargo test --release -p sample_library_core --test library_query_scale -- --ignored --nocapture`

mod support;

use sample_library_core::{
    Core, LibraryQuery, LibrarySort, RowSelection, SortColumn, SoundType, TagTarget,
};
use std::time::{Duration, Instant};
use support::{wav_bytes, WavFormat};

const PACKS: usize = 150;
const FOLDERS: [&str; 7] = [
    "01. Bass Drum",
    "02. Snare",
    "03. Clap",
    "05. Hi Hat",
    "06. Tom",
    "Loops",
    "FX",
];
const PER_FOLDER: usize = 100;
/// Packs whose loops have their BPM only in a folder, for about as many such
/// loops as the real Library.
const FOLDER_BPM_PACKS: usize = 4;
/// Each Pack also holds one Multisample of this many notes.
const NOTES: [&str; 12] = [
    "C2", "C#2", "D2", "D#2", "E2", "F2", "F#2", "G2", "G#2", "A2", "A#2", "B2",
];

/// Each Pack also holds this many Series of ten hits: in all, about as many as
/// the real Library.
const SERIES: usize = 28;

/// Samples in one more Pack, as big as the real Library's biggest.
const LARGE_PACK: usize = 10_000;

const WRITERS: usize = 6;

/// The slowest a page query may take.
const BUDGET: Duration = Duration::from_millis(250);

#[test]
#[ignore = "writes 150k files; run on demand"]
fn a_filtered_page_of_150k_samples_comes_back_quickly() {
    let library = tempfile::tempdir().unwrap();
    let bytes = wav_bytes(WavFormat::MONO_16, 2);
    // Written by a few threads at once: one takes minutes.
    std::thread::scope(|threads| {
        for first in 0..WRITERS {
            let (library, bytes) = (&library, &bytes);
            threads.spawn(move || {
                for pack in (first..PACKS).step_by(WRITERS) {
                    for folder in FOLDERS {
                        let mut dir = library
                            .path()
                            .join(format!("Vendor/Pack {pack:03} From Mars/WAV/{folder}"));
                        if folder == "Loops" && pack < FOLDER_BPM_PACKS {
                            dir.push("120 BPM");
                        }
                        std::fs::create_dir_all(&dir).unwrap();
                        for n in 0..PER_FOLDER {
                            std::fs::write(dir.join(format!("Hit {n:03}a.wav")), bytes).unwrap();
                        }
                    }
                    let keys = library
                        .path()
                        .join(format!("Vendor/Pack {pack:03} From Mars/WAV/Keys"));
                    std::fs::create_dir_all(&keys).unwrap();
                    for note in NOTES {
                        std::fs::write(keys.join(format!("Keys {note}.wav")), bytes).unwrap();
                    }
                    let numbered = library
                        .path()
                        .join(format!("Vendor/Pack {pack:03} From Mars/WAV/Numbered"));
                    std::fs::create_dir_all(&numbered).unwrap();
                    for series in 0..SERIES {
                        for n in 1..=10 {
                            let name = format!("Block {series:02}x {n:02}.wav");
                            std::fs::write(numbered.join(name), bytes).unwrap();
                        }
                    }
                }
            });
        }
    });
    let shots = library.path().join("Vendor/Large Pack/WAV/Shots");
    std::fs::create_dir_all(&shots).unwrap();
    for n in 0..LARGE_PACK {
        std::fs::write(shots.join(format!("One {n:05}a.wav")), &bytes).unwrap();
    }
    let data = tempfile::tempdir().unwrap();
    let core = Core::open(data.path()).unwrap();
    core.set_library_root(library.path()).unwrap();
    let started = Instant::now();
    let summary = core.rescan().unwrap();
    println!(
        "rescan of {} Samples: {:?}",
        summary.samples_found,
        started.elapsed()
    );
    let hits = PACKS * FOLDERS.len() * PER_FOLDER;
    assert_eq!(
        summary.samples_found,
        hits + PACKS * (NOTES.len() + SERIES * 10) + LARGE_PACK
    );

    let page = |label: &str, query: LibraryQuery| {
        let started = Instant::now();
        let page = core
            .query_library(&LibraryQuery {
                limit: 200,
                ..query
            })
            .unwrap();
        let took = started.elapsed();
        println!("{label}: {} of {} in {took:?}", page.rows.len(), page.total);
        assert!(took < BUDGET, "{label} took {took:?}");
        page
    };

    // Each Multisample and each Series is one row.
    assert_eq!(page("everything", LibraryQuery::default()).total, 119_350);
    page(
        "last page",
        LibraryQuery {
            offset: 119_000,
            ..LibraryQuery::default()
        },
    );
    assert_eq!(
        page(
            "Sound Type",
            LibraryQuery {
                sound_type: Some(SoundType::Hat),
                ..LibraryQuery::default()
            }
        )
        .total,
        15_000
    );
    assert_eq!(
        page(
            "search",
            LibraryQuery {
                // Each word matches on its own, in the Pack or the name:
                // Pack 042's Hit 077 and Pack 077's Hit 042, in 7 folders.
                search: "042 hit 077".into(),
                ..LibraryQuery::default()
            }
        )
        .total,
        14
    );
    assert_eq!(
        page(
            "tags",
            LibraryQuery {
                tags: vec!["kick".into(), "Pack 042 From Mars".into()],
                ..LibraryQuery::default()
            }
        )
        .total,
        100
    );
    assert_eq!(
        page(
            "Pack, Sound Type and search",
            LibraryQuery {
                pack: Some("Pack 099 From Mars".into()),
                sound_type: Some(SoundType::Loop),
                // Hit 050 to Hit 059, and Hit 005.
                search: "hit 05".into(),
                ..LibraryQuery::default()
            }
        )
        .total,
        11
    );
    page(
        "rare tag",
        LibraryQuery {
            tags: vec!["Pack 149 From Mars".into()],
            ..LibraryQuery::default()
        },
    );

    let by_size = LibraryQuery {
        sort: Some(LibrarySort {
            column: SortColumn::Size,
            descending: true,
        }),
        ..LibraryQuery::default()
    };
    for column in [SortColumn::Name, SortColumn::Pack, SortColumn::Size] {
        for descending in [false, true] {
            // Each page is asked for afresh, as after a change to the Catalog.
            for offset in [0, 119_000] {
                core.set_preview_volume(0.5).unwrap();
                page(
                    &format!("{column:?}, descending {descending}, from {offset}"),
                    LibraryQuery {
                        sort: Some(LibrarySort { column, descending }),
                        offset,
                        ..LibraryQuery::default()
                    },
                );
            }
        }
    }
    page("a sorted page again", by_size.clone());

    let started = Instant::now();
    let filters = core.library_filters().unwrap();
    let took = started.elapsed();
    println!("filters: {} tags in {took:?}", filters.tags.len());
    assert!(took < BUDGET * 2, "filters took {took:?}");

    let started = Instant::now();
    let checked = core
        .check_matching(&LibraryQuery {
            sound_type: Some(SoundType::Hat),
            ..LibraryQuery::default()
        })
        .unwrap();
    let took = started.elapsed();
    println!("check all shown: {checked} in {took:?}");
    assert_eq!(checked, 15_000);
    assert!(took < BUDGET * 2, "check all shown took {took:?}");

    let timed = |label: &str, budget: Duration, run: &dyn Fn() -> usize| {
        let started = Instant::now();
        let n = run();
        let took = started.elapsed();
        println!("{label}: {n} in {took:?}");
        assert!(took < budget, "{label} took {took:?}");
        n
    };

    // Those checks are in every Pack, the slowest case.
    timed("Pack-groups, all partly checked", BUDGET * 4, &|| {
        core.pack_groups().unwrap().len()
    });
    core.clear_checks().unwrap();
    let packs = timed("Pack-groups", BUDGET, &|| core.pack_groups().unwrap().len());
    assert_eq!(packs, PACKS + 1);
    let large = LibraryQuery {
        pack_group: Some("Vendor/Large Pack".into()),
        ..LibraryQuery::default()
    };
    timed("check a large Pack", BUDGET * 2, &|| {
        core.check_matching(&large).unwrap()
    });
    let unchecked = timed("uncheck a large Pack", BUDGET * 2, &|| {
        core.uncheck_matching(&large).unwrap()
    });
    assert_eq!(unchecked, LARGE_PACK);

    // Ctrl+A on the whole Library, then a Ctrl-click takes one row out.
    let everything = RowSelection {
        rows: vec![0..1_000, 1_001..119_350],
        ..RowSelection::default()
    };
    let all_but_one = 119_350 + PACKS * (NOTES.len() - 1 + SERIES * 9) - 1;
    let selected = TagTarget::Selection {
        selection: everything.clone(),
    };
    assert_eq!(
        timed("count all selected", BUDGET * 2, &|| core
            .count_selected(&everything)
            .unwrap()),
        all_but_one
    );
    let sorted = RowSelection {
        query: by_size,
        ..everything.clone()
    };
    // Largest first, the row taken out is a Series of ten.
    assert_eq!(
        timed("count all selected, sorted", BUDGET * 4, &|| core
            .count_selected(&sorted)
            .unwrap()),
        all_but_one - 9
    );
    timed("check all selected, sorted", BUDGET * 4, &|| {
        core.check_selected(&sorted).unwrap()
    });
    timed("uncheck all selected, sorted", BUDGET * 4, &|| {
        core.uncheck_selected(&sorted).unwrap()
    });
    timed("check all selected", BUDGET * 4, &|| {
        core.check_selected(&everything).unwrap()
    });
    timed("uncheck all selected", BUDGET * 4, &|| {
        core.uncheck_selected(&everything).unwrap()
    });
    // Each Multisample gives one note, its C2, and each Series every hit.
    let all_but_one_taken = 119_350 + PACKS * SERIES * 9 - 1;
    assert_eq!(
        timed("count all taken", BUDGET * 4, &|| core
            .count_taken(&everything)
            .unwrap()),
        all_but_one_taken
    );
    core.check_selected(&everything).unwrap();
    timed("Pack-groups, all checked", BUDGET * 4, &|| {
        core.pack_groups().unwrap().len()
    });
    core.clear_checks().unwrap();
    let kit = core.create_crate("Everything").unwrap();
    assert_eq!(
        timed("add all selected to a Crate", BUDGET * 4, &|| core
            .add_selected_to_crate(kit.id, &everything)
            .unwrap()
            .added),
        all_but_one_taken
    );
    assert_eq!(
        timed("tag all selected", BUDGET * 12, &|| core
            .add_user_tag("everything", &selected)
            .unwrap()),
        all_but_one
    );
    timed("User Tags on all selected", BUDGET * 4, &|| {
        core.user_tags_on(&selected).unwrap().len()
    });
    timed("untag all selected", BUDGET * 12, &|| {
        core.remove_user_tag("everything", &selected).unwrap()
    });
    timed("Sound Types of all selected", BUDGET * 4, &|| {
        core.sound_type_summary(&everything).unwrap().samples
    });
    assert_eq!(
        timed("Sound Type for all selected", BUDGET * 12, &|| core
            .set_sound_type(&everything, Some(SoundType::Perc))
            .unwrap()),
        all_but_one
    );
    page("everything, all overridden", LibraryQuery::default());
    timed("filters, all overridden", BUDGET * 4, &|| {
        core.library_filters().unwrap().sound_types.len()
    });
    timed("Auto for all selected", BUDGET * 12, &|| {
        core.set_sound_type(&everything, None).unwrap()
    });
    core.check_matching(&LibraryQuery {
        sound_type: Some(SoundType::Hat),
        ..LibraryQuery::default()
    })
    .unwrap();

    let started = Instant::now();
    core.user_tags_on(&TagTarget::Checked).unwrap();
    let took = started.elapsed();
    println!("User Tags on the checked Samples: {took:?}");
    assert!(
        took < BUDGET,
        "User Tags on the checked Samples took {took:?}"
    );
}
