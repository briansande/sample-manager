//! The desktop shell. It holds no domain logic: each IPC command forwards to
//! the core command interface in `sample_library_core`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sample_library_core::{Core, SampleRow, ScanSummary, Settings};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};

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

/// Runs off the main thread so the window stays responsive during a scan.
#[tauri::command]
async fn rescan(core: State<'_, SharedCore>) -> Result<ScanSummary, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || with_core(&core, |c| c.rescan()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_samples(core: State<'_, SharedCore>) -> Result<Vec<SampleRow>, String> {
    with_core(&core, |c| c.list_samples())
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
            list_samples
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sample Library");
}
