//! Uploading a Crate the size of the real Library's biggest Pack costs the same per
//! Sample from start to end. Slow, so it runs only when asked:
//! `cargo test --release -p sample_library_core --test upload_scale -- --ignored --nocapture`

mod support;

use sample_library_core::{Core, LibraryQuery};
use std::time::{Duration, Instant};
use support::{wav_bytes, CardFixture, FakeDrives, WavFormat, GB};

const SAMPLES: usize = 9_000;
/// The slowest that planning or counting may be.
const BUDGET: Duration = Duration::from_secs(1);
const TENTH: usize = SAMPLES / 10;

#[test]
#[ignore = "copies 9k files; run on demand"]
fn a_large_upload_does_not_slow_down_as_it_goes() {
    let library = tempfile::tempdir().unwrap();
    let bytes = wav_bytes(WavFormat::MONO_16, 8);
    let kicks = library.path().join("Vendor/Large Pack From Mars/WAV/Kicks");
    std::fs::create_dir_all(&kicks).unwrap();
    for n in 0..SAMPLES {
        // Half have names that all shorten to the same Card name.
        let name = match n % 2 {
            0 => format!("Kick {n:05}.wav"),
            _ => format!("A Very Long Kick Drum Name Take {n:05}.wav"),
        };
        std::fs::write(kicks.join(name), &bytes).unwrap();
    }
    let card = CardFixture::used();
    let drives = FakeDrives::default();
    drives.mount("M8", "M8", card.root(), GB);
    let data = tempfile::tempdir().unwrap();
    let core = Core::open_with_drives(data.path(), Box::new(drives)).unwrap();
    core.set_library_root(library.path()).unwrap();
    core.rescan().unwrap();
    core.choose_card("M8").unwrap();
    core.check_matching(&LibraryQuery::default()).unwrap();
    let kit = core.create_crate("Kit").unwrap().id;
    core.add_checked_to_crate(kit).unwrap();

    let started = Instant::now();
    let job = core.start_upload(kit).unwrap();
    let planning = started.elapsed();
    println!("plan: {planning:?}");

    let mut tenths: Vec<Duration> = Vec::new();
    let mut since = Instant::now();
    let ended = job.run(|p| {
        if p.files_done % TENTH == 0 {
            tenths.push(since.elapsed());
            since = Instant::now();
        }
    });
    let summary = core.finish_upload(ended).unwrap();
    println!("each {TENTH} files: {tenths:?}");
    assert_eq!(summary.added.len(), SAMPLES);
    assert!(planning < BUDGET, "planning took {planning:?}");
    assert!(
        tenths[9] < tenths[0] * 3,
        "the last tenth took {:?}, the first {:?}",
        tenths[9],
        tenths[0]
    );

    let started = Instant::now();
    assert_eq!(core.preview_upload(kit).unwrap().skipped, SAMPLES);
    let again = started.elapsed();
    let started = Instant::now();
    let on_card = core.packs_on_card().unwrap();
    let counting = started.elapsed();
    println!("preview once on the Card: {again:?}; Packs on the Card: {counting:?}");
    assert_eq!(on_card["Vendor/Large Pack From Mars"], SAMPLES);
    assert!(again < BUDGET, "the second preview took {again:?}");
    assert!(counting < BUDGET, "counting took {counting:?}");
}
