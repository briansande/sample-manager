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
fn preview_file_is_the_samples_wav_on_the_pc() {
    let library =
        LibraryFixture::empty().wav("Vendor/Pack/WAV/Kicks/Kick 01.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    let file = core
        .preview_file("Vendor/Pack/WAV/Kicks/Kick 01.wav")
        .unwrap();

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
