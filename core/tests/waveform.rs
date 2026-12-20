mod support;

use sample_library_core::{Core, Peak};
use support::{wav_from_samples, wav_from_samples_with_chunks, LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn peak(min: f32, max: f32) -> Peak {
    Peak { min, max }
}

#[test]
fn waveform_of_a_long_sample_is_512_peaks_spread_evenly_over_its_length() {
    // 1,024 frames: the first half at +0.5, the second half at -1.0.
    let mut samples = vec![0.5; 512];
    samples.extend(vec![-1.0; 512]);
    let library = LibraryFixture::empty().file(
        "Vendor/Pack/WAV/Kick.wav",
        &wav_from_samples(WavFormat::MONO_16, &samples),
    );
    let (_data, core) = scanned(&library);

    let waveform = core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();

    assert_eq!(waveform.peaks.len(), 512);
    assert!(waveform.peaks[..256].iter().all(|p| *p == peak(0.5, 0.5)));
    assert!(waveform.peaks[256..].iter().all(|p| *p == peak(-1.0, -1.0)));
}

#[test]
fn waveform_peaks_hold_the_lowest_and_highest_sample_in_their_stretch() {
    // Each peak covers 2 frames here; the second frame of each pair swings.
    let samples: Vec<f64> = (0..1024)
        .map(|i| if i % 2 == 0 { 0.0 } else { 0.25 })
        .collect();
    let library = LibraryFixture::empty().file(
        "Vendor/Pack/WAV/Hat.wav",
        &wav_from_samples(WavFormat::MONO_16, &samples),
    );
    let (_data, core) = scanned(&library);

    let waveform = core.get_waveform("Vendor/Pack/WAV/Hat.wav").unwrap();

    assert!(waveform.peaks.iter().all(|p| *p == peak(0.0, 0.25)));
}

#[test]
fn waveform_of_a_stereo_24_bit_sample_spans_both_channels() {
    // Left at +0.5, right at -0.25, behind the extra chunks real Packs carry.
    let samples: Vec<f64> = (0..8).flat_map(|_| [0.5, -0.25]).collect();
    let bytes = wav_from_samples_with_chunks(
        WavFormat::STEREO_24,
        &samples,
        &[(b"smpl", &[0; 60]), (b"inst", &[0; 7])],
    );
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Pad.wav", &bytes);
    let (_data, core) = scanned(&library);

    let waveform = core.get_waveform("Vendor/Pack/WAV/Pad.wav").unwrap();

    // Fewer frames than 512: one peak per frame.
    assert_eq!(waveform.peaks, vec![peak(-0.25, 0.5); 8]);
}

#[test]
fn waveform_of_an_unreadable_wav_has_no_peaks() {
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Broken.wav", b"not a wav at all");
    let (_data, core) = scanned(&library);

    let waveform = core.get_waveform("Vendor/Pack/WAV/Broken.wav").unwrap();

    assert!(waveform.peaks.is_empty());
}

#[test]
fn waveform_of_a_path_not_in_the_catalog_is_refused() {
    let library = LibraryFixture::empty().wav("Vendor/Pack/WAV/Kick.wav", WavFormat::MONO_16);
    let (_data, core) = scanned(&library);

    assert!(matches!(
        core.get_waveform("Vendor/Pack/WAV/Snare.wav"),
        Err(sample_library_core::Error::UnknownSample(_))
    ));
}

fn loud_then_quiet() -> Vec<u8> {
    let mut samples = vec![0.5; 512];
    samples.extend(vec![-1.0; 512]);
    wav_from_samples(WavFormat::MONO_16, &samples)
}

fn silence() -> Vec<u8> {
    wav_from_samples(WavFormat::MONO_16, &[0.0; 1024])
}

#[test]
fn second_waveform_request_is_answered_from_the_cache_without_reading_the_wav() {
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Kick.wav", &loud_then_quiet());
    let (_data, core) = scanned(&library);
    let first = core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();

    // Same size and time, different audio: only a re-read would notice.
    support::overwrite_keeping_modified_time(
        &library.root().join("Vendor/Pack/WAV/Kick.wav"),
        &silence(),
    );

    assert_eq!(
        core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap(),
        first
    );
}

#[test]
fn cached_waveform_survives_a_restart() {
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Kick.wav", &loud_then_quiet());
    let (data, core) = scanned(&library);
    let first = core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();
    drop(core);
    support::overwrite_keeping_modified_time(
        &library.root().join("Vendor/Pack/WAV/Kick.wav"),
        &silence(),
    );

    let reopened = Core::open(data.path()).unwrap();

    assert_eq!(
        reopened.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap(),
        first
    );
}

#[test]
fn cached_waveform_is_still_shown_when_the_wav_cannot_be_reached() {
    // A network share that has gone away.
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Kick.wav", &loud_then_quiet());
    let (_data, core) = scanned(&library);
    let first = core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();

    std::fs::remove_file(library.root().join("Vendor/Pack/WAV/Kick.wav")).unwrap();

    assert_eq!(
        core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap(),
        first
    );
}

#[test]
fn waveform_is_read_again_when_the_wav_has_changed() {
    let library = LibraryFixture::empty().file("Vendor/Pack/WAV/Kick.wav", &loud_then_quiet());
    let (_data, core) = scanned(&library);
    core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();

    std::fs::write(
        library.root().join("Vendor/Pack/WAV/Kick.wav"),
        wav_from_samples(WavFormat::MONO_16, &[0.25; 2048]),
    )
    .unwrap();

    let waveform = core.get_waveform("Vendor/Pack/WAV/Kick.wav").unwrap();
    assert!(waveform.peaks.iter().all(|p| *p == peak(0.25, 0.25)));
}

#[test]
fn caching_waveforms_writes_nothing_under_the_library_root() {
    let library = LibraryFixture::typical();
    let before = support::tree_hash(library.root());
    let (_data, core) = scanned(&library);

    for row in core.list_samples().unwrap() {
        core.get_waveform(&row.path).unwrap();
        core.get_waveform(&row.path).unwrap();
    }

    assert_eq!(support::tree_hash(library.root()), before);
}
