mod support;

use sample_library_core::{CardChoice, Core, Error};
use support::{CardFixture, FakeDrives, GB};
use tempfile::TempDir;

const M8: &str = "1A2B-3C4D";
const USB_STICK: &str = "9999-0000";

fn open(drives: &FakeDrives) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data_dir.path(), Box::new(drives.clone())).unwrap();
    (data_dir, core)
}

#[test]
fn the_user_picks_their_card_from_the_drives_plugged_in() {
    let card = CardFixture::used();
    let stick = tempfile::tempdir().unwrap();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    drives.mount(USB_STICK, "STICK", stick.path(), GB);
    let (_data, core) = open(&drives);

    let listed: Vec<String> = core
        .list_drives()
        .unwrap()
        .into_iter()
        .map(|d| d.volume_id)
        .collect();
    assert_eq!(listed, vec![M8.to_string(), USB_STICK.to_string()]);
    assert_eq!(core.get_settings().unwrap().card, None);
    assert_eq!(core.card().unwrap(), None);

    core.choose_card(M8).unwrap();

    assert_eq!(
        core.get_settings().unwrap().card,
        Some(CardChoice {
            volume_id: M8.to_string(),
            label: "M8".to_string()
        })
    );
    assert_eq!(core.card().unwrap().unwrap().root, card.root());
}

#[test]
fn the_card_is_recognised_under_a_different_drive_letter_after_a_restart() {
    let card = CardFixture::used();
    let elsewhere = tempfile::tempdir().unwrap();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let data_dir = tempfile::tempdir().unwrap();
    {
        let core = Core::open_with_drives(data_dir.path(), Box::new(drives.clone())).unwrap();
        core.choose_card(M8).unwrap();
    }

    drives.unmount(M8);
    drives.mount(M8, "M8", elsewhere.path(), GB);
    let core = Core::open_with_drives(data_dir.path(), Box::new(drives.clone())).unwrap();

    assert_eq!(core.card().unwrap().unwrap().root, elsewhere.path());
}

#[test]
fn an_unplugged_card_is_remembered_but_not_found() {
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount(M8, "M8", card.root(), GB);
    let (_data, core) = open(&drives);
    core.choose_card(M8).unwrap();

    drives.unmount(M8);

    assert_eq!(core.card().unwrap(), None);
    assert_eq!(
        core.get_settings().unwrap().card.map(|c| c.volume_id),
        Some(M8.to_string())
    );
}

#[test]
fn a_drive_that_is_not_plugged_in_cannot_be_chosen() {
    let drives = FakeDrives::default();
    let (_data, core) = open(&drives);

    let result = core.choose_card(M8);

    assert!(matches!(result, Err(Error::UnknownDrive(id)) if id == M8));
    assert_eq!(core.get_settings().unwrap().card, None);
}
