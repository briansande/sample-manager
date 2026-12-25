//! The desktop shell. It holds no domain logic: each IPC command forwards to
//! the core command interface in `sample_library_core`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sample_library_core::{
    BackupDescription, CardContents, CheckSummary, Core, Crate, CrateAddition, CrateSample, Drive,
    Drives, ImportSummary, LibraryFilters, LibraryPage, LibraryQuery, LibraryRow, LocalTime,
    Multisample, PackChangeImpact, PackGroup, PackSoundType, RestoreSummary, RowSelection,
    SampleDetail, SampleRow, ScanSummary, Settings, SoundType, SoundTypeSummary, SystemDrives,
    TagTarget, UploadJob, UploadPreview, UploadSummary, UserTagCount, Waveform,
};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

type SharedCore = Arc<Mutex<Core>>;

fn with_core<T>(
    core: &SharedCore,
    f: impl FnOnce(&Core) -> sample_library_core::Result<T>,
) -> Result<T, String> {
    let core = core
        .lock()
        .map_err(|_| "the core is unavailable".to_string())?;
    f(&core).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_settings(core: State<'_, SharedCore>) -> Result<Settings, String> {
    with_core(&core, |c| c.get_settings())
}

#[tauri::command]
fn set_library_root(core: State<'_, SharedCore>, path: PathBuf) -> Result<(), String> {
    with_core(&core, |c| c.set_library_root(&path))
}

#[tauri::command]
fn library_root_change_hides_choices(
    core: State<'_, SharedCore>,
    path: PathBuf,
) -> Result<bool, String> {
    with_core(&core, |c| c.library_root_change_hides_choices(&path))
}

/// Whether a Rescan or a Restore is running. They exclude each other: a Rescan
/// works from the Library Root, Pack marks and skip list it started with, which
/// a Restore replaces.
static SCANNING: AtomicBool = AtomicBool::new(false);

/// Clears [`SCANNING`] when the Rescan or Restore ends, however it ends.
struct ScanningGuard;

impl ScanningGuard {
    fn claim(refusal: &str) -> Result<Self, String> {
        if SCANNING.swap(true, Ordering::SeqCst) {
            return Err(refusal.into());
        }
        Ok(ScanningGuard)
    }
}

impl Drop for ScanningGuard {
    fn drop(&mut self) {
        SCANNING.store(false, Ordering::SeqCst);
    }
}

/// Runs off the main thread, and walks the Library Root without holding the
/// core, so the window and every other command stay usable during a scan.
/// Progress is sent to the page as `scan-progress` events.
#[tauri::command]
async fn rescan(app: AppHandle, core: State<'_, SharedCore>) -> Result<ScanSummary, String> {
    let guard = ScanningGuard::claim("a Rescan or Restore is already running")?;
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let job = with_core(&core, |c| c.start_rescan())?;
        let finished = job
            .run(|progress| {
                let _ = app.emit("scan-progress", progress);
            })
            .map_err(|e| e.to_string())?;
        with_core(&core, |c| c.finish_rescan(finished))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Replace the skip list; it applies from the next Rescan.
#[tauri::command]
fn set_skip_list(core: State<'_, SharedCore>, entries: Vec<String>) -> Result<(), String> {
    with_core(&core, |c| c.set_skip_list(&entries))
}

#[tauri::command]
fn list_samples(core: State<'_, SharedCore>) -> Result<Vec<SampleRow>, String> {
    with_core(&core, |c| c.list_samples())
}

/// Every Multisample with its notes in pitch order; each note is also a Sample
/// in `list_samples`.
#[tauri::command]
fn list_multisamples(core: State<'_, SharedCore>) -> Result<Vec<Multisample>, String> {
    with_core(&core, |c| c.list_multisamples())
}

/// One page of the Library view: the rows matching its search and filters,
/// each Multisample and each Series as one row.
#[tauri::command]
fn query_library(core: State<'_, SharedCore>, query: LibraryQuery) -> Result<LibraryPage, String> {
    with_core(&core, |c| c.query_library(&query))
}

/// The notes of a Multisample matching the Library view's query: what its row
/// expands to.
#[tauri::command]
fn multisample_notes(
    core: State<'_, SharedCore>,
    multisample_id: String,
    query: LibraryQuery,
) -> Result<Vec<LibraryRow>, String> {
    with_core(&core, |c| c.multisample_notes(&multisample_id, &query))
}

/// The hits of a Series matching the Library view's query: what its row
/// expands to.
#[tauri::command]
fn series_hits(
    core: State<'_, SharedCore>,
    series_id: String,
    query: LibraryQuery,
) -> Result<Vec<LibraryRow>, String> {
    with_core(&core, |c| c.series_hits(&series_id, &query))
}

#[tauri::command]
fn count_selected(core: State<'_, SharedCore>, selection: RowSelection) -> Result<usize, String> {
    with_core(&core, |c| c.count_selected(&selection))
}

#[tauri::command]
fn count_taken(core: State<'_, SharedCore>, selection: RowSelection) -> Result<usize, String> {
    with_core(&core, |c| c.count_taken(&selection))
}

#[tauri::command]
fn check_selected(core: State<'_, SharedCore>, selection: RowSelection) -> Result<usize, String> {
    with_core(&core, |c| c.check_selected(&selection))
}

#[tauri::command]
fn uncheck_selected(core: State<'_, SharedCore>, selection: RowSelection) -> Result<usize, String> {
    with_core(&core, |c| c.uncheck_selected(&selection))
}

/// The Pack view's cards.
#[tauri::command]
fn pack_groups(core: State<'_, SharedCore>) -> Result<Vec<PackGroup>, String> {
    with_core(&core, |c| c.pack_groups())
}

/// The Tags, Packs and Sound Types offered by the Library view's filters.
#[tauri::command]
fn library_filters(core: State<'_, SharedCore>) -> Result<LibraryFilters, String> {
    with_core(&core, |c| c.library_filters())
}

/// `id` is a Sample's identity, as listed by `list_samples`.
#[tauri::command]
fn get_sample_detail(core: State<'_, SharedCore>, id: String) -> Result<SampleDetail, String> {
    with_core(&core, |c| c.get_sample_detail(&id))
}

#[tauri::command]
fn choose_version(core: State<'_, SharedCore>, id: String, path: String) -> Result<(), String> {
    with_core(&core, |c| c.choose_version(&id, &path))
}

#[tauri::command]
fn mark_pack(core: State<'_, SharedCore>, path: PathBuf) -> Result<(), String> {
    with_core(&core, |c| c.mark_pack(&path))
}

#[tauri::command]
fn unmark_pack(core: State<'_, SharedCore>, path: PathBuf) -> Result<(), String> {
    with_core(&core, |c| c.unmark_pack(&path))
}

/// Off the main thread, as it reads the Record file.
#[tauri::command]
async fn mark_pack_impact(
    core: State<'_, SharedCore>,
    path: PathBuf,
) -> Result<PackChangeImpact, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.mark_pack_impact(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Off the main thread, as it reads the Record file.
#[tauri::command]
async fn unmark_pack_impact(
    core: State<'_, SharedCore>,
    path: PathBuf,
) -> Result<PackChangeImpact, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.unmark_pack_impact(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Off the main thread: an uncached waveform reads the whole WAV, which can be
/// slow on a network share.
#[tauri::command]
async fn get_waveform(core: State<'_, SharedCore>, id: String) -> Result<Waveform, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.get_waveform(&id)))
        .await
        .map_err(|e| e.to_string())?
}

/// The file to play for a Sample. Off the main thread: the first play of a
/// Sample copies it into the local audio cache.
///
/// The page may load the file through the asset protocol, whose scope starts
/// empty and grows by exactly the files handed out here, so the page can read
/// nothing else from disk.
#[tauri::command]
async fn preview_file(
    app: AppHandle,
    core: State<'_, SharedCore>,
    id: String,
) -> Result<PathBuf, String> {
    let core = core.inner().clone();
    let file =
        tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.preview_file(&id)))
            .await
            .map_err(|e| e.to_string())??;
    app.asset_protocol_scope()
        .allow_file(&file)
        .map_err(|e| e.to_string())?;
    Ok(file)
}

#[tauri::command]
fn set_preview_volume(core: State<'_, SharedCore>, volume: f64) -> Result<(), String> {
    with_core(&core, |c| c.set_preview_volume(volume))
}

#[tauri::command]
fn set_audio_cache_limit(core: State<'_, SharedCore>, bytes: u64) -> Result<(), String> {
    with_core(&core, |c| c.set_audio_cache_limit(bytes))
}

#[tauri::command]
fn set_column_widths(
    core: State<'_, SharedCore>,
    widths: BTreeMap<String, u32>,
) -> Result<(), String> {
    with_core(&core, |c| c.set_column_widths(&widths))
}

#[tauri::command]
fn library_position(
    core: State<'_, SharedCore>,
    query: LibraryQuery,
    id: String,
) -> Result<Option<usize>, String> {
    with_core(&core, |c| c.library_position(&query, &id))
}

#[tauri::command]
fn check_matching(core: State<'_, SharedCore>, query: LibraryQuery) -> Result<usize, String> {
    with_core(&core, |c| c.check_matching(&query))
}

#[tauri::command]
fn uncheck_matching(core: State<'_, SharedCore>, query: LibraryQuery) -> Result<usize, String> {
    with_core(&core, |c| c.uncheck_matching(&query))
}

#[tauri::command]
fn clear_checks(core: State<'_, SharedCore>) -> Result<(), String> {
    with_core(&core, |c| c.clear_checks())
}

#[tauri::command]
fn checked_samples(core: State<'_, SharedCore>) -> Result<Vec<String>, String> {
    with_core(&core, |c| c.checked_samples())
}

#[tauri::command]
fn check_summary(core: State<'_, SharedCore>) -> Result<CheckSummary, String> {
    with_core(&core, |c| c.check_summary())
}

#[tauri::command]
fn list_crates(core: State<'_, SharedCore>) -> Result<Vec<Crate>, String> {
    with_core(&core, |c| c.list_crates())
}

#[tauri::command]
fn create_crate(core: State<'_, SharedCore>, name: String) -> Result<Crate, String> {
    with_core(&core, |c| c.create_crate(&name))
}

#[tauri::command]
fn rename_crate(core: State<'_, SharedCore>, crate_id: i64, name: String) -> Result<(), String> {
    with_core(&core, |c| c.rename_crate(crate_id, &name))
}

#[tauri::command]
fn delete_crate(core: State<'_, SharedCore>, crate_id: i64) -> Result<(), String> {
    with_core(&core, |c| c.delete_crate(crate_id))
}

#[tauri::command]
fn add_to_crate(
    core: State<'_, SharedCore>,
    crate_id: i64,
    ids: Vec<String>,
) -> Result<(), String> {
    with_core(&core, |c| c.add_to_crate(crate_id, &ids))
}

#[tauri::command]
fn add_selected_to_crate(
    core: State<'_, SharedCore>,
    crate_id: i64,
    selection: RowSelection,
) -> Result<CrateAddition, String> {
    with_core(&core, |c| c.add_selected_to_crate(crate_id, &selection))
}

#[tauri::command]
fn add_checked_to_crate(core: State<'_, SharedCore>, crate_id: i64) -> Result<(), String> {
    with_core(&core, |c| c.add_checked_to_crate(crate_id))
}

/// What adding a whole Pack to a Crate, or to a new one, would take by Sound Type.
#[tauri::command]
fn pack_sound_types(
    core: State<'_, SharedCore>,
    pack_group: String,
    into: Option<i64>,
) -> Result<Vec<PackSoundType>, String> {
    with_core(&core, |c| c.pack_sound_types(&pack_group, into))
}

#[tauri::command]
fn create_crate_from_pack(
    core: State<'_, SharedCore>,
    name: String,
    pack_group: String,
    leave_out: Vec<SoundType>,
) -> Result<Crate, String> {
    with_core(&core, |c| {
        c.create_crate_from_pack(&name, &pack_group, &leave_out)
    })
}

#[tauri::command]
fn add_pack_to_crate(
    core: State<'_, SharedCore>,
    crate_id: i64,
    pack_group: String,
    leave_out: Vec<SoundType>,
) -> Result<CrateAddition, String> {
    with_core(&core, |c| {
        c.add_pack_to_crate(crate_id, &pack_group, &leave_out)
    })
}

#[tauri::command]
fn remove_from_crate(
    core: State<'_, SharedCore>,
    crate_id: i64,
    ids: Vec<String>,
) -> Result<(), String> {
    with_core(&core, |c| c.remove_from_crate(crate_id, &ids))
}

#[tauri::command]
fn crate_samples(core: State<'_, SharedCore>, crate_id: i64) -> Result<Vec<CrateSample>, String> {
    with_core(&core, |c| c.crate_samples(crate_id))
}

/// Add a User Tag to one Sample, the checked ones, a folder or a Pack; answers
/// how many Samples newly got it.
#[tauri::command]
fn add_user_tag(
    core: State<'_, SharedCore>,
    tag: String,
    target: TagTarget,
) -> Result<usize, String> {
    with_core(&core, |c| c.add_user_tag(&tag, &target))
}

/// Every User Tag name, to suggest when adding one.
#[tauri::command]
fn user_tag_names(core: State<'_, SharedCore>) -> Result<Vec<String>, String> {
    with_core(&core, |c| c.user_tag_names())
}

#[tauri::command]
fn user_tags_on(
    core: State<'_, SharedCore>,
    target: TagTarget,
) -> Result<Vec<UserTagCount>, String> {
    with_core(&core, |c| c.user_tags_on(&target))
}

/// Remove a User Tag; answers how many Samples had it.
#[tauri::command]
fn remove_user_tag(
    core: State<'_, SharedCore>,
    tag: String,
    target: TagTarget,
) -> Result<usize, String> {
    with_core(&core, |c| c.remove_user_tag(&tag, &target))
}

#[tauri::command]
async fn import_file(core: State<'_, SharedCore>, path: PathBuf) -> Result<ImportSummary, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.import_file(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_backup_folder(core: State<'_, SharedCore>, path: PathBuf) -> Result<(), String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.set_backup_folder(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Writes without holding the core, so a slow Backup folder holds up nothing.
#[tauri::command]
async fn back_up_now(core: State<'_, SharedCore>) -> Result<PathBuf, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let job = with_core(&core, |c| c.start_backup(&LocalTime::now()?))?;
        job.run().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The page calls this when the app opens, so that it can show a failure.
#[tauri::command]
async fn back_up_if_due(core: State<'_, SharedCore>) -> Result<Option<PathBuf>, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let job = with_core(&core, |c| c.start_automatic_backup(&LocalTime::now()?))?;
        job.run_if_due().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn describe_backup(path: PathBuf) -> Result<BackupDescription, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Core::describe_backup(&path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Refused during a Rescan, and refuses one while it runs; see [`SCANNING`].
#[tauri::command]
async fn restore(core: State<'_, SharedCore>, path: PathBuf) -> Result<RestoreSummary, String> {
    let guard =
        ScanningGuard::claim("a Rescan or Restore is already running; Restore when it is done")?;
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        with_core(&core, |c| c.restore(&path, &LocalTime::now()?))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The fixed list of Sound Types, in order, for the Sound Type picker.
#[tauri::command]
fn sound_types() -> Vec<SoundType> {
    SoundType::ALL.to_vec()
}

/// What the Sound Type picker shows for a Selection, which may be the whole Library.
#[tauri::command]
async fn sound_type_summary(
    core: State<'_, SharedCore>,
    selection: RowSelection,
) -> Result<SoundTypeSummary, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        with_core(&core, |c| c.sound_type_summary(&selection))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Override the Sound Type of a Selection's Samples; `null` goes back to the
/// inferred ones. Answers how many Samples that covers.
#[tauri::command]
async fn set_sound_type(
    core: State<'_, SharedCore>,
    selection: RowSelection,
    sound_type: Option<SoundType>,
) -> Result<usize, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        with_core(&core, |c| c.set_sound_type(&selection, sound_type))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The drives plugged into the PC, for choosing the M8 Card.
#[tauri::command]
fn list_drives(core: State<'_, SharedCore>) -> Result<Vec<Drive>, String> {
    with_core(&core, |c| c.list_drives())
}

/// Remember a drive, by volume identity, as the user's M8 Card.
#[tauri::command]
fn choose_card(core: State<'_, SharedCore>, volume_id: String) -> Result<(), String> {
    with_core(&core, |c| c.choose_card(&volume_id))
}

/// The chosen Card where it is mounted now, or `null` if it is not plugged in.
#[tauri::command]
fn card(core: State<'_, SharedCore>) -> Result<Option<Drive>, String> {
    with_core(&core, |c| c.card())
}

/// What Uploading a Crate would do, without writing anything.
#[tauri::command]
async fn preview_upload(
    core: State<'_, SharedCore>,
    crate_id: i64,
) -> Result<UploadPreview, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.preview_upload(crate_id)))
        .await
        .map_err(|e| e.to_string())?
}

/// What Uploading every Crate would do, without writing anything.
#[tauri::command]
async fn preview_upload_all(core: State<'_, SharedCore>) -> Result<UploadPreview, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, Core::preview_upload_all))
        .await
        .map_err(|e| e.to_string())?
}

/// Whether an Upload is running; only one runs at a time.
static UPLOADING: AtomicBool = AtomicBool::new(false);

/// Whether the running Upload has been asked to stop.
static CANCEL_UPLOAD: AtomicBool = AtomicBool::new(false);

/// Clears [`UPLOADING`] when the Upload ends, however it ends.
struct UploadingGuard;

impl Drop for UploadingGuard {
    fn drop(&mut self) {
        UPLOADING.store(false, Ordering::SeqCst);
    }
}

/// Upload a Crate. Progress is sent to the page as `upload-progress` events.
#[tauri::command]
async fn upload(
    app: AppHandle,
    core: State<'_, SharedCore>,
    crate_id: i64,
) -> Result<UploadSummary, String> {
    run_upload(app, core, move |c| c.start_upload(crate_id)).await
}

/// Upload every Crate, reporting as [`upload`] does.
#[tauri::command]
async fn upload_all(app: AppHandle, core: State<'_, SharedCore>) -> Result<UploadSummary, String> {
    run_upload(app, core, Core::start_upload_all).await
}

/// Copies without holding the core, so previews keep working during an Upload.
async fn run_upload(
    app: AppHandle,
    core: State<'_, SharedCore>,
    start: impl FnOnce(&Core) -> sample_library_core::Result<UploadJob> + Send + 'static,
) -> Result<UploadSummary, String> {
    if UPLOADING.swap(true, Ordering::SeqCst) {
        return Err("an Upload is already running".into());
    }
    let guard = UploadingGuard;
    CANCEL_UPLOAD.store(false, Ordering::SeqCst);
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let job = with_core(&core, start)?;
        let ended = job.run_until(
            |progress| {
                let _ = app.emit("upload-progress", progress);
            },
            || CANCEL_UPLOAD.load(Ordering::SeqCst),
        );
        with_core(&core, |c| c.finish_upload(ended))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stop the running Upload after the file it is copying.
#[tauri::command]
fn cancel_upload() {
    CANCEL_UPLOAD.store(true, Ordering::SeqCst);
}

/// What is on the Card now, read fresh and reconciled with its record file.
#[tauri::command]
async fn card_contents(core: State<'_, SharedCore>) -> Result<CardContents, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.card_contents()))
        .await
        .map_err(|e| e.to_string())?
}

/// Identities of the Samples on the Card now, for the Library view's marker.
#[tauri::command]
async fn samples_on_card(core: State<'_, SharedCore>) -> Result<Vec<String>, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.samples_on_card()))
        .await
        .map_err(|e| e.to_string())?
}

/// Identities of the Samples in a Crate's own folder on the Card now, for that
/// Crate view's marker.
#[tauri::command]
async fn crate_samples_on_card(
    core: State<'_, SharedCore>,
    crate_id: i64,
) -> Result<Vec<String>, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        with_core(&core, |c| c.crate_samples_on_card(crate_id))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// How many Samples of each Pack-group are on the Card now, for the Pack view.
#[tauri::command]
async fn packs_on_card(core: State<'_, SharedCore>) -> Result<HashMap<String, usize>, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.packs_on_card()))
        .await
        .map_err(|e| e.to_string())?
}

/// The Card file to play to audition it; added to the asset protocol's scope
/// as `preview_file` does.
#[tauri::command]
async fn card_preview_file(
    app: AppHandle,
    core: State<'_, SharedCore>,
    card_path: String,
) -> Result<PathBuf, String> {
    let core = core.inner().clone();
    let file = tauri::async_runtime::spawn_blocking(move || {
        with_core(&core, |c| c.card_preview_file(&card_path))
    })
    .await
    .map_err(|e| e.to_string())??;
    app.asset_protocol_scope()
        .allow_file(&file)
        .map_err(|e| e.to_string())?;
    Ok(file)
}

/// Remove files from the Managed Folder. Refused during an Upload, which
/// writes the same record file.
#[tauri::command]
async fn remove_from_card(
    core: State<'_, SharedCore>,
    card_paths: Vec<String>,
) -> Result<(), String> {
    if UPLOADING.load(Ordering::SeqCst) {
        return Err("an Upload is running; Remove when it is done".into());
    }
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        with_core(&core, |c| c.remove_from_card(&card_paths))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The PC's drives plus, for scripts/drive-app.mjs, a folder standing in for
/// an M8 Card (`SAMPLE_LIBRARY_FAKE_CARD`), with 1 GB free.
struct DrivesWithFakeCard(PathBuf);

impl Drives for DrivesWithFakeCard {
    fn list(&self) -> std::io::Result<Vec<Drive>> {
        let mut drives = SystemDrives.list()?;
        drives.insert(
            0,
            Drive {
                root: self.0.clone(),
                volume_id: "FAKE-CARD".into(),
                label: "FAKE M8".into(),
                removable: true,
                free_bytes: 1 << 30,
                total_bytes: 2 << 30,
                cluster_size: 4096,
            },
        );
        Ok(drives)
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // SAMPLE_LIBRARY_DATA_DIR lets scripts/drive-app.mjs run against a
            // throwaway Catalog instead of the user's real one. Its Backups
            // must not reach the user's Documents either, so it has its own.
            let (data_dir, documents) = match std::env::var_os("SAMPLE_LIBRARY_DATA_DIR") {
                Some(dir) => {
                    let dir = PathBuf::from(dir);
                    let documents = dir.join("Documents");
                    (dir, Some(documents))
                }
                None => (app.path().app_data_dir()?, app.path().document_dir().ok()),
            };
            let core = match std::env::var_os("SAMPLE_LIBRARY_FAKE_CARD") {
                Some(card) => Core::open_with_drives(
                    &data_dir,
                    Box::new(DrivesWithFakeCard(PathBuf::from(card))),
                )?,
                None => Core::open(&data_dir)?,
            };
            let core = match documents {
                Some(documents) => core.with_documents(&documents),
                None => core,
            };
            app.manage::<SharedCore>(Arc::new(Mutex::new(core)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            set_library_root,
            library_root_change_hides_choices,
            rescan,
            list_samples,
            get_sample_detail,
            get_waveform,
            choose_version,
            mark_pack,
            unmark_pack,
            mark_pack_impact,
            unmark_pack_impact,
            preview_file,
            set_preview_volume,
            set_audio_cache_limit,
            set_column_widths,
            check_matching,
            uncheck_matching,
            clear_checks,
            checked_samples,
            check_summary,
            list_crates,
            create_crate,
            rename_crate,
            delete_crate,
            add_to_crate,
            add_selected_to_crate,
            add_checked_to_crate,
            pack_sound_types,
            create_crate_from_pack,
            add_pack_to_crate,
            remove_from_crate,
            crate_samples,
            set_skip_list,
            list_multisamples,
            query_library,
            library_position,
            multisample_notes,
            series_hits,
            count_selected,
            count_taken,
            check_selected,
            uncheck_selected,
            library_filters,
            pack_groups,
            add_user_tag,
            user_tag_names,
            user_tags_on,
            remove_user_tag,
            import_file,
            set_backup_folder,
            back_up_now,
            back_up_if_due,
            describe_backup,
            restore,
            set_sound_type,
            sound_type_summary,
            sound_types,
            list_drives,
            choose_card,
            card,
            preview_upload,
            preview_upload_all,
            upload,
            upload_all,
            cancel_upload,
            card_contents,
            samples_on_card,
            crate_samples_on_card,
            packs_on_card,
            card_preview_file,
            remove_from_card
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sample Library");
}
