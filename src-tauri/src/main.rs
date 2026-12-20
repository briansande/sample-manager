//! The desktop shell. It holds no domain logic: each IPC command forwards to
//! the core command interface in `sample_library_core`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sample_library_core::{Core, SampleDetail, SampleRow, ScanSummary, Settings, Waveform};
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

/// Whether a Rescan is running; only one runs at a time.
static SCANNING: AtomicBool = AtomicBool::new(false);

/// Clears [`SCANNING`] when the Rescan ends, however it ends.
struct ScanningGuard;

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
    if SCANNING.swap(true, Ordering::SeqCst) {
        return Err("a Rescan is already running".into());
    }
    let guard = ScanningGuard;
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

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // SAMPLE_LIBRARY_DATA_DIR lets scripts/drive-app.mjs run against a
            // throwaway Catalog instead of the user's real one.
            let data_dir = match std::env::var_os("SAMPLE_LIBRARY_DATA_DIR") {
                Some(dir) => PathBuf::from(dir),
                None => app.path().app_data_dir()?,
            };
            let core = Core::open(&data_dir)?;
            app.manage::<SharedCore>(Arc::new(Mutex::new(core)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            set_library_root,
            rescan,
            list_samples,
            get_sample_detail,
            get_waveform,
            choose_version,
            mark_pack,
            unmark_pack,
            preview_file,
            set_preview_volume,
            set_audio_cache_limit,
            set_skip_list
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sample Library");
}
