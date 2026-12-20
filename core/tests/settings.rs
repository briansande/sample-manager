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
