mod support;

use sample_library_core::{Core, CrateSample, Error};
use support::{tree_hash, LibraryFixture};
use tempfile::TempDir;

const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const KICK_2: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 02.wav";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";
const LEAD: &str = "Vendor/SID From Mars/WAV/Leads/Lead 01.wav";

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// (name, Sample count) of every Crate, as listed.
fn crates(core: &Core) -> Vec<(String, usize)> {
    core.list_crates()
        .unwrap()
        .into_iter()
        .map(|c| (c.name, c.sample_count))
        .collect()
}

/// Identities of a Crate's Samples, as listed.
fn members(core: &Core, crate_id: i64) -> Vec<String> {
    core.crate_samples(crate_id)
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect()
}

#[test]
fn create_rename_and_delete_crates() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    let techno = core.create_crate("Techno Kit").unwrap();
    core.create_crate("  Chiptune  ").unwrap();
    assert_eq!(
        crates(&core),
        vec![("Chiptune".to_string(), 0), ("Techno Kit".to_string(), 0)]
    );

    core.rename_crate(techno.id, "Acid Kit").unwrap();
    assert_eq!(
        crates(&core),
        vec![("Acid Kit".to_string(), 0), ("Chiptune".to_string(), 0)]
    );

    core.delete_crate(techno.id).unwrap();
    assert_eq!(crates(&core), vec![("Chiptune".to_string(), 0)]);
}

#[test]
fn a_crate_name_must_be_unique_ignoring_case_and_not_blank() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    let house = core.create_crate("House").unwrap();

    assert!(matches!(
        core.create_crate("techno"),
        Err(Error::CrateNameTaken(name)) if name == "techno"
    ));
    assert!(matches!(
        core.rename_crate(house.id, "TECHNO"),
        Err(Error::CrateNameTaken(_))
    ));
    assert!(matches!(
        core.create_crate("   "),
        Err(Error::BlankCrateName)
    ));
    assert!(matches!(
        core.rename_crate(house.id, ""),
        Err(Error::BlankCrateName)
    ));

    // A Crate may change the case of its own name.
    core.rename_crate(techno.id, "TECHNO").unwrap();
    assert_eq!(
        crates(&core),
        vec![("House".to_string(), 0), ("TECHNO".to_string(), 0)]
    );
}

#[test]
fn commands_on_a_missing_crate_fail() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let gone = core.create_crate("Gone").unwrap();
    core.delete_crate(gone.id).unwrap();

    assert!(
        matches!(core.rename_crate(gone.id, "Back"), Err(Error::UnknownCrate(id)) if id == gone.id)
    );
    assert!(matches!(
        core.delete_crate(gone.id),
        Err(Error::UnknownCrate(_))
    ));
    assert!(matches!(
        core.crate_samples(gone.id),
        Err(Error::UnknownCrate(_))
    ));
    assert!(matches!(
        core.add_to_crate(gone.id, &ids(&[KICK])),
        Err(Error::UnknownCrate(_))
    ));
}

#[test]
fn the_checked_samples_are_added_to_a_crate_and_listed_with_their_rows() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    core.check_samples(&ids(&[KICK, HAT])).unwrap();

    core.add_checked_to_crate(techno.id).unwrap();
    // Adding a member again changes nothing.
    core.add_to_crate(techno.id, &ids(&[KICK])).unwrap();

    let listed = core.crate_samples(techno.id).unwrap();
    assert_eq!(
        listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec![HAT, KICK]
    );
    let kick: &CrateSample = &listed[1];
    let row = kick.sample.as_ref().expect("the Kick is in the Library");
    assert_eq!(row.name, "Kick 01");
    assert_eq!(row.pack, "808 From Mars");
    assert_eq!(row.version_count, 2);
    assert_eq!(crates(&core), vec![("Techno".to_string(), 2)]);
}

#[test]
fn adding_an_unknown_sample_fails_and_adds_nothing() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();

    let result = core.add_to_crate(techno.id, &ids(&[KICK, "Vendor/Nowhere/Gone.wav"]));

    assert!(matches!(result, Err(Error::UnknownSample(id)) if id == "Vendor/Nowhere/Gone.wav"));
    assert_eq!(members(&core, techno.id), Vec::<String>::new());
}

#[test]
fn removing_samples_from_a_crate_leaves_its_other_samples_and_other_crates() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    let house = core.create_crate("House").unwrap();
    core.add_to_crate(techno.id, &ids(&[KICK, KICK_2, HAT]))
        .unwrap();
    core.add_to_crate(house.id, &ids(&[KICK])).unwrap();

    core.remove_from_crate(techno.id, &ids(&[KICK, HAT]))
        .unwrap();

    assert_eq!(members(&core, techno.id), ids(&[KICK_2]));
    assert_eq!(members(&core, house.id), ids(&[KICK]));
}

#[test]
fn a_sample_can_belong_to_several_crates() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    let house = core.create_crate("House").unwrap();

    core.add_to_crate(techno.id, &ids(&[KICK, HAT])).unwrap();
    core.add_to_crate(house.id, &ids(&[KICK, LEAD])).unwrap();

    assert_eq!(members(&core, techno.id), ids(&[HAT, KICK]));
    assert_eq!(members(&core, house.id), ids(&[KICK, LEAD]));
}

#[test]
fn deleting_a_crate_leaves_its_samples_in_other_crates_and_the_library_unchanged() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    let house = core.create_crate("House").unwrap();
    core.add_to_crate(techno.id, &ids(&[KICK, HAT])).unwrap();
    core.add_to_crate(house.id, &ids(&[KICK])).unwrap();
    let samples_before = core.list_samples().unwrap();
    let before = tree_hash(library.root());

    core.delete_crate(techno.id).unwrap();

    assert_eq!(tree_hash(library.root()), before);
    assert_eq!(core.list_samples().unwrap(), samples_before);
    assert_eq!(members(&core, house.id), ids(&[KICK]));
    // A new Crate under the old name starts empty.
    let again = core.create_crate("Techno").unwrap();
    assert_eq!(members(&core, again.id), Vec::<String>::new());
}

#[test]
fn crate_membership_survives_rescans() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    core.add_to_crate(techno.id, &ids(&[KICK, HAT])).unwrap();

    core.rescan().unwrap();
    core.rescan().unwrap();

    assert_eq!(members(&core, techno.id), ids(&[HAT, KICK]));
    assert!(core
        .crate_samples(techno.id)
        .unwrap()
        .iter()
        .all(|s| s.sample.is_some()));
}

#[test]
fn a_crate_keeps_a_sample_that_leaves_the_library_and_flags_it_until_it_returns() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    core.add_to_crate(techno.id, &ids(&[KICK_2, HAT])).unwrap();
    let kick = library.root().join(KICK_2);
    let bytes = std::fs::read(&kick).unwrap();
    std::fs::remove_file(&kick).unwrap();

    core.rescan().unwrap();
    let listed = core.crate_samples(techno.id).unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|s| (s.id.as_str(), s.sample.is_some()))
            .collect::<Vec<_>>(),
        vec![(HAT, true), (KICK_2, false)]
    );

    std::fs::write(&kick, &bytes).unwrap();
    core.rescan().unwrap();
    assert_eq!(members(&core, techno.id), ids(&[HAT, KICK_2]));
    assert!(core
        .crate_samples(techno.id)
        .unwrap()
        .iter()
        .all(|s| s.sample.is_some()));
}

#[test]
fn a_missing_sample_can_be_removed_from_a_crate() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let techno = core.create_crate("Techno").unwrap();
    core.add_to_crate(techno.id, &ids(&[KICK_2])).unwrap();
    std::fs::remove_file(library.root().join(KICK_2)).unwrap();
    core.rescan().unwrap();

    core.remove_from_crate(techno.id, &ids(&[KICK_2])).unwrap();

    assert_eq!(members(&core, techno.id), Vec::<String>::new());
}
