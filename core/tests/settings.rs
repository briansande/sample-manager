mod support;

use sample_library_core::Core;
use support::LibraryFixture;

#[test]
fn library_root_persists_across_restarts() {
    let data_dir = tempfile::tempdir().unwrap();
    let library = LibraryFixture::empty();

    {
        let core = Core::open(data_dir.path()).unwrap();
        assert_eq!(core.get_settings().unwrap().library_root, None);
        core.set_library_root(library.root()).unwrap();
    }

    let reopened = Core::open(data_dir.path()).unwrap();
    assert_eq!(
        reopened.get_settings().unwrap().library_root.as_deref(),
        Some(library.root())
    );
}

#[test]
fn preview_volume_defaults_below_full_and_persists_across_restarts() {
    let data_dir = tempfile::tempdir().unwrap();

    {
        let core = Core::open(data_dir.path()).unwrap();
        assert_eq!(core.get_settings().unwrap().preview_volume, 0.8);
        core.set_preview_volume(0.25).unwrap();
    }

    let reopened = Core::open(data_dir.path()).unwrap();
    assert_eq!(reopened.get_settings().unwrap().preview_volume, 0.25);
}

#[test]
fn preview_volume_is_kept_between_silent_and_full() {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();

    core.set_preview_volume(1.7).unwrap();
    assert_eq!(core.get_settings().unwrap().preview_volume, 1.0);

    core.set_preview_volume(-0.5).unwrap();
    assert_eq!(core.get_settings().unwrap().preview_volume, 0.0);

    core.set_preview_volume(f64::NAN).unwrap();
    assert_eq!(core.get_settings().unwrap().preview_volume, 0.0);
}
