mod support;

use sample_library_core::{CheckSummary, Core, Error, LibraryQuery, TagTarget};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

const KICK: &str = "Vendor/808 From Mars/WAV/Kicks/Kick 01.wav";
const HAT: &str = "Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV";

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

// Generated WAVs are 8 frames: 44 header bytes plus 48 bytes of 24-bit stereo
// audio, or 16 bytes of 16-bit mono.
const STEREO_24_SIZE: u64 = 92;
const MONO_16_SIZE: u64 = 60;

#[test]
fn checking_samples_counts_them_and_totals_their_chosen_versions() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    core.check_samples(&ids(&[KICK, HAT])).unwrap();

    assert_eq!(
        core.check_summary().unwrap(),
        CheckSummary {
            count: 2,
            total_size: STEREO_24_SIZE + MONO_16_SIZE
        }
    );
    assert_eq!(core.checked_samples().unwrap(), ids(&[HAT, KICK]));
}

#[test]
fn the_total_size_follows_the_chosen_version() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    core.check_samples(&ids(&[KICK])).unwrap();

    core.choose_version(KICK, "Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav")
        .unwrap();

    assert_eq!(core.check_summary().unwrap().total_size, MONO_16_SIZE);
}

#[test]
fn unchecking_and_clearing_checks() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    core.check_samples(&ids(&[KICK, HAT])).unwrap();

    core.uncheck_samples(&ids(&[KICK])).unwrap();
    assert_eq!(core.checked_samples().unwrap(), ids(&[HAT]));

    core.clear_checks().unwrap();
    assert_eq!(core.checked_samples().unwrap(), Vec::<String>::new());
    assert_eq!(
        core.check_summary().unwrap(),
        CheckSummary {
            count: 0,
            total_size: 0
        }
    );
}

#[test]
fn checking_an_unknown_sample_fails_and_checks_nothing() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    let result = core.check_samples(&ids(&[KICK, "Vendor/Nowhere/Gone.wav"]));

    assert!(matches!(result, Err(Error::UnknownSample(id)) if id == "Vendor/Nowhere/Gone.wav"));
    assert_eq!(core.checked_samples().unwrap(), Vec::<String>::new());
}

#[test]
fn a_check_on_a_sample_that_leaves_the_library_returns_with_it() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    core.check_samples(&ids(&[KICK, HAT])).unwrap();
    let kick = library.root().join(KICK);
    let kick_bytes = std::fs::read(&kick).unwrap();
    let kick_16 = library
        .root()
        .join("Vendor/808 From Mars - 16bit/WAV/Kicks/Kick 01.wav");
    let kick_16_bytes = std::fs::read(&kick_16).unwrap();
    std::fs::remove_file(&kick).unwrap();
    std::fs::remove_file(&kick_16).unwrap();

    core.rescan().unwrap();
    assert_eq!(core.checked_samples().unwrap(), ids(&[HAT]));
    assert_eq!(core.check_summary().unwrap().count, 1);

    std::fs::write(&kick, kick_bytes).unwrap();
    std::fs::write(&kick_16, kick_16_bytes).unwrap();
    core.rescan().unwrap();
    assert_eq!(core.checked_samples().unwrap(), ids(&[HAT, KICK]));
}

#[test]
fn checking_all_shown_checks_every_sample_matching_the_search_and_filters() {
    // 2,500 kicks the list would page through, plus Samples the filters leave out.
    let library = (0..2_500)
        .fold(LibraryFixture::empty(), |lib, n| {
            lib.wav(
                &format!("V/Drums/Kicks/Kick {n:04}.wav"),
                WavFormat::MONO_16,
            )
        })
        .wav("V/Drums/Snares/Snare 0001.wav", WavFormat::MONO_16)
        .wav("V/Other/Kicks/Kick 0001.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);
    core.add_user_tag(
        "chiptune",
        &TagTarget::Samples {
            ids: ids(&[
                "V/Drums/Kicks/Kick 0001.wav",
                "V/Drums/Kicks/Kick 1001.wav",
                "V/Drums/Kicks/Kick 2499.wav",
                "V/Drums/Snares/Snare 0001.wav",
                "V/Other/Kicks/Kick 0001.wav",
            ]),
        },
    )
    .unwrap();
    core.check_samples(&ids(&["V/Drums/Kicks/Kick 0001.wav"]))
        .unwrap();

    let newly = core
        .check_matching(&LibraryQuery {
            search: "kick".into(),
            tags: vec!["chiptune".into()],
            pack: Some("Drums".into()),
            limit: 100,
            ..LibraryQuery::default()
        })
        .unwrap();
    assert_eq!(newly, 2);
    assert_eq!(
        core.checked_samples().unwrap(),
        ids(&[
            "V/Drums/Kicks/Kick 0001.wav",
            "V/Drums/Kicks/Kick 1001.wav",
            "V/Drums/Kicks/Kick 2499.wav",
        ])
    );

    core.check_matching(&LibraryQuery {
        pack: Some("Drums".into()),
        limit: 100,
        ..LibraryQuery::default()
    })
    .unwrap();
    assert_eq!(core.check_summary().unwrap().count, 2_501);
}
