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

#[test]
fn audio_cache_limit_defaults_to_500_mb_and_persists_across_restarts() {
    let data_dir = tempfile::tempdir().unwrap();

    {
        let core = Core::open(data_dir.path()).unwrap();
        assert_eq!(
            core.get_settings().unwrap().audio_cache_limit,
            500 * 1024 * 1024
        );
        core.set_audio_cache_limit(64 * 1024 * 1024).unwrap();
    }

    let reopened = Core::open(data_dir.path()).unwrap();
    assert_eq!(
        reopened.get_settings().unwrap().audio_cache_limit,
        64 * 1024 * 1024
    );
}

#[test]
fn a_catalog_from_before_versions_opens_keeping_its_settings() {
    // The first release kept one row per WAV, keyed by path.
    let data_dir = tempfile::tempdir().unwrap();
    let library = LibraryFixture::empty().wav("V/P/Kick.wav", support::WavFormat::MONO_16);
    {
        let conn = rusqlite::Connection::open(data_dir.path().join("catalog.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE samples (path TEXT PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO samples VALUES ('V/P/Old.wav', 'Old');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings VALUES ('library_root', ?1)",
            [library.root().to_string_lossy()],
        )
        .unwrap();
    }

    let core = Core::open(data_dir.path()).unwrap();
    assert_eq!(
        core.get_settings().unwrap().library_root.as_deref(),
        Some(library.root())
    );
    core.rescan().unwrap();
    assert_eq!(
        core.list_samples()
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec!["V/P/Kick.wav"]
    );
}
