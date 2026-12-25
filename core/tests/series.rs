//! Series: numbered hits of a sound shown as one row, which stands for every
//! hit matching the search and filters.
#![allow(clippy::single_range_in_vec_init)]

mod support;

use sample_library_core::{
    Core, LibraryQuery, LibraryRow, LibrarySort, RowSelection, SortColumn, SoundType, TagTarget,
};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const KICKS: &str = "Vendor/808 From Mars/WAV/Kicks";

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

/// A Library of one folder of one Pack, holding these Samples.
fn kicks<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> (LibraryFixture, TempDir, Core) {
    let library = names
        .into_iter()
        .fold(LibraryFixture::empty(), |lib, name| {
            lib.wav(&kick(name.as_ref()), WavFormat::MONO_16)
        });
    let (data, core) = scanned(&library);
    (library, data, core)
}

fn kick(name: &str) -> String {
    format!("{KICKS}/{name}.wav")
}

fn kick_ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| kick(name)).collect()
}

fn all() -> LibraryQuery {
    searching("")
}

fn searching(search: &str) -> LibraryQuery {
    LibraryQuery {
        search: search.into(),
        limit: 1000,
        ..LibraryQuery::default()
    }
}

/// How a list shows a query's rows: each Series as its name and hits, any
/// other Sample as its name alone.
fn shown(core: &Core, query: &LibraryQuery) -> Vec<(String, Vec<String>)> {
    core.query_library(query)
        .unwrap()
        .rows
        .into_iter()
        .map(|row| match row.series {
            Some(series) => {
                let hits = core.series_hits(&series.id, query).unwrap();
                assert_eq!(series.hit_count, hits.len());
                (series.name, names(&hits))
            }
            None => (row.name, Vec::new()),
        })
        .collect()
}

fn names(rows: &[LibraryRow]) -> Vec<String> {
    rows.iter().map(|r| r.name.clone()).collect()
}

fn series(name: &str, hits: &[&str]) -> (String, Vec<String>) {
    (name.into(), hits.iter().map(|h| h.to_string()).collect())
}

#[test]
fn numbered_hits_show_as_one_row_per_name() {
    let library = LibraryFixture::empty().with_numbered_hits();
    let (_data, core) = scanned(&library);

    assert_eq!(
        shown(&core, &all()),
        vec![
            series(
                "BD A 808 Decay A",
                &[
                    "BD A 808 Decay A 01",
                    "BD A 808 Decay A 02",
                    "BD A 808 Decay A 03",
                    "BD A 808 Decay A 04",
                    "BD A 808 Decay A 05",
                    "BD A 808 Decay A 06",
                ]
            ),
            series(
                "BD A 808 Decay B",
                &[
                    "BD A 808 Decay B 01",
                    "BD A 808 Decay B 02",
                    "BD A 808 Decay B 03",
                    "BD A 808 Decay B 04",
                    "BD A 808 Decay B 05",
                    "BD A 808 Decay B 06",
                ]
            ),
        ]
    );
    assert_eq!(core.query_library(&all()).unwrap().total, 2);
}

#[test]
fn hits_are_in_number_order_with_or_without_leading_zeros() {
    let (_library, _data, core) = kicks([
        "Clap-MO 10",
        "Clap-MO 2",
        "Clap-MO 1",
        "Snare_Clean_C_808 100",
        "Snare_Clean_C_808 020",
        "Snare_Clean_C_808 3",
        "Tom9",
        "Tom11",
        "Tom10",
    ]);

    assert_eq!(
        shown(&core, &all()),
        vec![
            series("Clap-MO", &["Clap-MO 1", "Clap-MO 2", "Clap-MO 10"]),
            series(
                "Snare_Clean_C_808",
                &[
                    "Snare_Clean_C_808 3",
                    "Snare_Clean_C_808 020",
                    "Snare_Clean_C_808 100",
                ]
            ),
            series("Tom", &["Tom9", "Tom10", "Tom11"]),
        ]
    );
}

#[test]
fn fewer_than_three_or_hits_in_other_folders_or_bare_numbers_are_no_series() {
    let library = [
        "Kicks/BD 01",
        "Kicks/BD 02",
        "Snares/BD 03",
        "Hats/OH 808 MPC 60",
        "Hats/OH 808 MPC 3000",
        "Loose/01",
        "Loose/02",
        "Loose/03",
        "Letters/BD A",
        "Letters/BD B",
        "Letters/BD C",
    ]
    .iter()
    .fold(LibraryFixture::empty(), |lib, name| {
        lib.wav(&format!("Vendor/Pack/WAV/{name}.wav"), WavFormat::MONO_16)
    });
    let (_data, core) = scanned(&library);

    let page = core.query_library(&all()).unwrap();

    assert_eq!(page.total, 11);
    assert!(page.rows.iter().all(|r| r.series.is_none()));
}

#[test]
fn a_multisample_and_a_series_of_the_same_name_are_two_rows() {
    let (_library, _data, core) = kicks([
        "Pluck C2", "Pluck C3", "Pluck E3", "Pluck 01", "Pluck 02", "Pluck 03",
    ]);

    let page = core.query_library(&all()).unwrap();

    assert_eq!(page.total, 2);
    let multisample = page
        .rows
        .iter()
        .find_map(|r| r.multisample.as_ref())
        .unwrap();
    assert_eq!(
        (multisample.name.as_str(), multisample.note_count),
        ("Pluck", 3)
    );
    assert_eq!(multisample.taken, kick_ids(&["Pluck C2", "Pluck C3"]));
    let hits = page.rows.iter().find_map(|r| r.series.as_ref()).unwrap();
    assert_eq!((hits.name.as_str(), hits.hit_count), ("Pluck", 3));
}

/// "Arp", then the Series "BD" of hits 1 to 12, then "Zap".
fn twelve_hits() -> (LibraryFixture, TempDir, Core) {
    let hits = (1..=12).map(|n| format!("BD {n}"));
    kicks(
        ["Arp".to_string(), "Zap".to_string()]
            .into_iter()
            .chain(hits),
    )
}

fn row(query: LibraryQuery, index: usize) -> RowSelection {
    RowSelection {
        query,
        rows: vec![index..index + 1],
        ..RowSelection::default()
    }
}

fn members(core: &Core, crate_id: i64) -> Vec<String> {
    core.crate_samples(crate_id)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect()
}

const MATCHING_1: [&str; 4] = ["BD 1", "BD 10", "BD 11", "BD 12"];

#[test]
fn a_row_plays_its_lowest_numbered_matching_hit() {
    let (_library, _data, core) = twelve_hits();
    core.add_user_tag(
        "keep",
        &TagTarget::Samples {
            ids: kick_ids(&["BD 10", "BD 9"]),
        },
    )
    .unwrap();
    let tagged = LibraryQuery {
        tags: vec!["keep".into()],
        ..all()
    };

    assert_eq!(core.query_library(&all()).unwrap().rows[1].id, kick("BD 1"));
    let rows = core.query_library(&tagged).unwrap().rows;
    assert_eq!(names(&rows), ["BD 9"]);
    assert_eq!(
        rows[0].series.as_ref().unwrap().taken,
        kick_ids(&["BD 9", "BD 10"])
    );
}

#[test]
fn checking_or_adding_a_row_takes_every_matching_hit_and_unchecking_reaches_them() {
    let (_library, _data, core) = twelve_hits();
    let kit = core.create_crate("Kit").unwrap().id;
    let matching = row(searching("BD 1"), 0);

    core.add_selected_to_crate(kit, &matching).unwrap();
    assert_eq!(core.check_selected(&matching).unwrap(), 4);

    assert_eq!(core.count_taken(&matching).unwrap(), 4);
    assert_eq!(members(&core, kit), kick_ids(&MATCHING_1));
    assert_eq!(core.checked_samples().unwrap(), kick_ids(&MATCHING_1));

    core.check_selected(&row(all(), 1)).unwrap();
    assert_eq!(core.checked_samples().unwrap().len(), 12);
    assert_eq!(core.uncheck_selected(&matching).unwrap(), 4);
    assert_eq!(core.uncheck_selected(&row(all(), 1)).unwrap(), 8);
}

#[test]
fn a_whole_pack_takes_every_hit_and_counts_a_series_as_one_row() {
    let (_library, _data, core) = twelve_hits();
    let kit = core.create_crate("Kit").unwrap().id;
    let pack = LibraryQuery {
        pack_group: Some("Vendor/808 From Mars".into()),
        ..LibraryQuery::default()
    };

    core.add_pack_to_crate(kit, "Vendor/808 From Mars", &[])
        .unwrap();
    assert_eq!(core.check_matching(&pack).unwrap(), 14);

    assert_eq!(members(&core, kit).len(), 14);
    let card = core.pack_groups().unwrap().remove(0);
    assert_eq!((card.sample_count, card.row_count), (14, 3));
    assert!(card.fully_checked);
    core.uncheck_samples(&kick_ids(&["BD 7"])).unwrap();
    assert!(!core.pack_groups().unwrap()[0].fully_checked);
}

#[test]
fn tags_and_sound_types_reach_a_row_s_matching_hits_or_one_hit_alone() {
    let (_library, _data, core) = twelve_hits();
    let matching = row(searching("BD 1"), 0);
    let of_type = |sound_type| LibraryQuery {
        sound_type: Some(sound_type),
        ..all()
    };

    let tagged = TagTarget::Selection {
        selection: matching.clone(),
    };
    assert_eq!(core.add_user_tag("dark", &tagged).unwrap(), 4);

    assert_eq!(core.sound_type_summary(&matching).unwrap().samples, 4);
    assert_eq!(
        core.set_sound_type(&matching, Some(SoundType::Tom))
            .unwrap(),
        4
    );
    assert_eq!(
        shown(&core, &of_type(SoundType::Tom)),
        vec![series("BD", &MATCHING_1)]
    );

    let one = support::only(&kick("BD 10"));
    assert_eq!(core.sound_type_summary(&one).unwrap().samples, 1);
    assert_eq!(core.set_sound_type(&one, Some(SoundType::Vox)).unwrap(), 1);
    assert_eq!(
        shown(&core, &of_type(SoundType::Vox)),
        vec![series("BD", &["BD 10"])]
    );
}

#[test]
fn a_crate_view_shows_and_takes_the_hits_that_crate_holds() {
    let (_library, _data, core) = twelve_hits();
    let kit = core.create_crate("Kit").unwrap().id;
    let copy = core.create_crate("Copy").unwrap().id;
    core.add_to_crate(kit, &kick_ids(&["BD 10", "BD 2", "Zap"]))
        .unwrap();
    let in_kit = LibraryQuery {
        crate_id: Some(kit),
        ..all()
    };

    core.add_selected_to_crate(copy, &row(in_kit.clone(), 0))
        .unwrap();

    assert_eq!(
        shown(&core, &in_kit),
        vec![series("BD", &["BD 2", "BD 10"]), series("Zap", &[])]
    );
    assert_eq!(members(&core, copy), kick_ids(&["BD 10", "BD 2"]));
}

#[test]
fn sorting_and_paging_treat_a_series_as_one_row() {
    let (_library, _data, core) = twelve_hits();
    let sorted = |column, descending| LibraryQuery {
        sort: Some(LibrarySort { column, descending }),
        ..all()
    };
    let order = |query: &LibraryQuery| {
        shown(&core, query)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };

    assert_eq!(order(&sorted(SortColumn::Name, true)), ["Zap", "BD", "Arp"]);
    let by_size = sorted(SortColumn::Size, true);
    assert_eq!(order(&by_size), ["BD", "Arp", "Zap"]);
    let rows = core.query_library(&by_size).unwrap().rows;
    assert_eq!(rows[0].size, 12 * rows[1].size);
    for (query, position) in [(all(), 1), (by_size, 0)] {
        assert_eq!(
            core.library_position(&query, &kick("BD 7")).unwrap(),
            Some(position)
        );
    }
    let second = core
        .query_library(&LibraryQuery {
            offset: 1,
            limit: 1,
            ..all()
        })
        .unwrap();
    assert_eq!(
        (second.total, names(&second.rows)),
        (3, vec!["BD 1".into()])
    );
}
