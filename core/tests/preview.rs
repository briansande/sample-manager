mod support;

use sample_library_core::{AudioFacts, Core};
use support::{wav_bytes_with_chunks, LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

#[test]
fn sample_detail_reports_the_facts_in_the_wav_header() {
    let library = LibraryFixture::empty().wav_frames(
        "Vendor/Pack/WAV/Kicks/Kick 01.wav",
        WavFormat::MONO_16,
        44_100,
    );
    let (_data, core) = scanned(&library);

    let detail = core
        .get_sample_detail("Vendor/Pack/WAV/Kicks/Kick 01.wav")
        .unwrap();

    assert_eq!(detail.name, "Kick 01");
    assert_eq!(detail.path, "Vendor/Pack/WAV/Kicks/Kick 01.wav");
    assert_eq!(
        detail.original_path,
        library.root().join("Vendor/Pack/WAV/Kicks/Kick 01.wav")
    );
    // 44-byte header + 44,100 frames of 2 bytes.
    assert_eq!(detail.file_size, 88_244);
    assert_eq!(
        detail.audio,
        Some(AudioFacts {
            channels: 1,
            bits_per_sample: 16,
            sample_rate: 44_100,
            frames: 44_100,
            length_seconds: 1.0,
        })
    );
}

#[test]
fn sample_detail_reads_past_extra_chunks_before_the_audio() {
    // Real Packs put `smpl` and an odd-sized, padded `inst` chunk between the
    // format and the audio.
    let bytes = wav_bytes_with_chunks(
        WavFormat::STEREO_24,
        24_000,
        &[(b"smpl", &[0; 60]), (b"inst", &[0; 7])],
    );
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Pad.wav", &bytes);
    let (_data, core) = scanned(&library);

    let detail = core.get_sample_detail("Vendor/Pack/WAV/Pad.wav").unwrap();

    assert_eq!(detail.file_size, bytes.len() as u64);
    assert_eq!(
        detail.audio,
        Some(AudioFacts {
            channels: 2,
            bits_per_sample: 24,
            sample_rate: 48_000,
            frames: 24_000,
            length_seconds: 0.5,
        })
    );
}

#[test]
fn sample_detail_of_a_wav_with_an_unreadable_header_still_reports_size_and_path() {
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Broken.wav", b"not a wav at all");
    let (_data, core) = scanned(&library);

    let detail = core
        .get_sample_detail("Vendor/Pack/WAV/Broken.wav")
        .unwrap();

    assert_eq!(detail.file_size, 16);
    assert_eq!(
        detail.original_path,
        library.root().join("Vendor/Pack/WAV/Broken.wav")
    );
    assert_eq!(detail.audio, None);
}

#[test]
fn sample_detail_of_a_truncated_wav_counts_only_the_audio_present() {
    let mut bytes = support::wav_bytes(WavFormat::MONO_16, 1_000);
    bytes.truncate(44 + 200); // 100 of the 1,000 frames survive
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Cut.wav", &bytes);
    let (_data, core) = scanned(&library);

    let audio = core
        .get_sample_detail("Vendor/Pack/WAV/Cut.wav")
        .unwrap()
        .audio
        .unwrap();

    assert_eq!(audio.frames, 100);
}

#[test]
fn sample_detail_of_a_path_not_in_the_catalog_is_refused() {
    let library = LibraryFixture::empty().wav("Vendor/Pack/WAV/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert!(matches!(
        core.get_sample_detail("Vendor/Pack/WAV/Snare.wav"),
        Err(sample_library_core::Error::UnknownSample(p)) if p == "Vendor/Pack/WAV/Snare.wav"
    ));
}

#[test]
fn reading_sample_detail_leaves_the_library_root_byte_identical() {
    let library = LibraryFixture::typical();
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);

    for row in core.list_samples().unwrap() {
        core.get_sample_detail(&row.path).unwrap();
    }

    assert_eq!(support::tree_hash(library.root()), before);
}

#[test]
fn preview_file_is_a_local_copy_of_the_samples_wav_outside_the_library() {
    let library =
        LibraryFixture::empty().wav("Vendor/Pack/WAV/Kicks/Kick 01.wav", WavFormat::MONO_16);
    let (data, core) = scanned(&library);

    let file = core
        .preview_file("Vendor/Pack/WAV/Kicks/Kick 01.wav")
        .unwrap();

    assert!(
        file.starts_with(data.path()),
        "{file:?} is not in the data dir"
    );
    assert_eq!(
        std::fs::read(file).unwrap(),
        std::fs::read(library.root().join("Vendor/Pack/WAV/Kicks/Kick 01.wav")).unwrap()
    );
}

#[test]
fn preview_file_of_a_path_not_in_the_catalog_is_refused() {
    let library = LibraryFixture::empty().wav("Vendor/Pack/WAV/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    // Only Samples the Catalog knows are ever handed to the player.
    assert!(matches!(
        core.preview_file("../../outside.wav"),
        Err(sample_library_core::Error::UnknownSample(_))
    ));
}

/// A WAV of 1,000 mono 16-bit frames: 2,044 bytes.
const WAV_SIZE: u64 = 2_044;

fn four_kicks() -> LibraryFixture {
    ["A", "B", "C", "D"]
        .iter()
        .fold(LibraryFixture::empty(), |lib, name| {
            lib.wav_frames(
                &format!("Vendor/Pack/WAV/{name}.wav"),
                WavFormat::MONO_16,
                1_000,
            )
        })
}

fn kick(name: &str) -> String {
    format!("Vendor/Pack/WAV/{name}.wav")
}

#[test]
fn replaying_a_sample_serves_the_cached_copy_without_reading_the_wav() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    let original = std::fs::read(library.root().join(kick("A"))).unwrap();
    let first = core.preview_file(&kick("A")).unwrap();

    // Same size and time, different audio: only a re-read would notice.
    support::overwrite_keeping_modified_time(
        &library.root().join(kick("A")),
        &vec![0; original.len()],
    );

    let second = core.preview_file(&kick("A")).unwrap();
    assert_eq!(second, first);
    assert_eq!(std::fs::read(second).unwrap(), original);
}

#[test]
fn cached_audio_is_still_played_when_the_wav_cannot_be_reached() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    let original = std::fs::read(library.root().join(kick("A"))).unwrap();
    core.preview_file(&kick("A")).unwrap();

    std::fs::remove_file(library.root().join(kick("A"))).unwrap();

    let file = core.preview_file(&kick("A")).unwrap();
    assert_eq!(std::fs::read(file).unwrap(), original);
}

#[test]
fn cached_audio_survives_a_restart() {
    let library = four_kicks();
    let (data, core) = scanned(&library);
    let first = core.preview_file(&kick("A")).unwrap();
    drop(core);
    std::fs::remove_file(library.root().join(kick("A"))).unwrap();

    let reopened = Core::open(data.path()).unwrap();

    assert_eq!(reopened.preview_file(&kick("A")).unwrap(), first);
}

#[test]
fn a_changed_wav_is_copied_again() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    core.preview_file(&kick("A")).unwrap();

    let changed = support::wav_bytes(WavFormat::STEREO_24, 300);
    std::fs::write(library.root().join(kick("A")), &changed).unwrap();

    let file = core.preview_file(&kick("A")).unwrap();
    assert_eq!(std::fs::read(file).unwrap(), changed);
}

#[test]
fn audio_cache_evicts_the_least_recently_played_copy_when_over_its_limit() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    core.set_audio_cache_limit(3 * WAV_SIZE).unwrap();

    let a = core.preview_file(&kick("A")).unwrap();
    let b = core.preview_file(&kick("B")).unwrap();
    let c = core.preview_file(&kick("C")).unwrap();
    core.preview_file(&kick("A")).unwrap(); // A is now more recent than B
    let d = core.preview_file(&kick("D")).unwrap();

    assert!(!b.exists(), "B was least recently played");
    for kept in [&a, &c, &d] {
        assert_eq!(std::fs::metadata(kept).unwrap().len(), WAV_SIZE);
    }
}

#[test]
fn lowering_the_audio_cache_limit_evicts_at_once() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    let a = core.preview_file(&kick("A")).unwrap();
    let b = core.preview_file(&kick("B")).unwrap();
    let c = core.preview_file(&kick("C")).unwrap();

    core.set_audio_cache_limit(WAV_SIZE).unwrap();

    assert!(!a.exists());
    assert!(!b.exists());
    assert!(c.exists(), "the most recently played copy fits");
}

#[test]
fn a_sample_larger_than_the_whole_audio_cache_is_played_from_the_library() {
    let library = four_kicks();
    let (_data, core) = scanned(&library);
    core.set_audio_cache_limit(WAV_SIZE).unwrap();
    let a = core.preview_file(&kick("A")).unwrap();
    std::fs::write(
        library.root().join(kick("B")),
        support::wav_bytes(WavFormat::MONO_16, 2_000),
    )
    .unwrap();

    let b = core.preview_file(&kick("B")).unwrap();

    assert_eq!(b, library.root().join(kick("B")));
    assert!(a.exists(), "nothing was evicted to make room for it");
}

#[test]
fn previewing_leaves_the_library_root_byte_identical() {
    let library = LibraryFixture::typical();
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);
    core.set_audio_cache_limit(100).unwrap();

    for row in core.list_samples().unwrap() {
        core.preview_file(&row.path).unwrap();
        core.preview_file(&row.path).unwrap();
    }

    assert_eq!(support::tree_hash(library.root()), before);
}
