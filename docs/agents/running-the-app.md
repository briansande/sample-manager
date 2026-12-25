# Running and driving the app

Use this to check a change in the real running app, beyond what the core tests show.

## Steps

1. Build: `cargo build -p sample_library_app`. The UI in `ui/` is built into the app, so rebuild after every UI edit too.
2. Drive: `node scripts/drive-app.mjs "<expr>" ...`. The script starts the app with WebView2's debug port open, runs each expression in the page (promises are awaited), prints each result as JSON, then closes the app.
3. Done when every expression's printed result matches what the change should produce.

## Reference

- **Data**: by default the app gets a throwaway Catalog (via `SAMPLE_LIBRARY_DATA_DIR`), so the user's settings and scan results are untouched. Pass `--real-data` only to check the user's own setup: opening the app that way may also write an automatic Backup to their real Backup folder.
- **Reopening on the same data**: `--data <folder>` keeps the throwaway Catalog in a folder of your own, so a later run opens on what an earlier one left.
- **Backups**: with a throwaway Catalog the default Backup folder is `Documents/Sample Library Backups` inside the data folder, never the user's Documents. The page asks for the automatic Backup as it loads, before any expression runs. Restore without the file dialog by calling `restoreFrom(path)`, then click `#confirm-ok`; change the folder with `setBackupFolder(path)`.
- **Commands**: call the core the way the UI does: `invoke("<command>", {...})`. Commands are listed in `src-tauri/src/main.rs`.
- **Page names**: expressions run in the page, so `ui/main.js`'s top-level names (`invoke`, `refreshChecks`, `uploading`, `statusEl`…) are in scope. They are `const`/`let`: read and call them, never assign to them.
- **A Library to look at**: `--fake-library` sets the root to a fresh fake Library (from `scripts/make-library.mjs`: Packs with a "- 16bit" sibling, a "- Legacy" Pack, skipped DAW folders, a Multisample, one named by MIDI number, two Series) and waits for its Rescan before the first expression. `--library <folder>` does the same with a folder of your own; `node scripts/make-library.mjs <folder>` writes the fake Library somewhere to keep.

  ```sh
  node scripts/drive-app.mjs --fake-library "countEl.textContent"
  ```

- **A Card to Upload to**: `--fake-card` writes a fake M8 Card (songs, instruments, a hand-placed sample, and a `/LIB` with one missing and one unrecognised file for the Card view) to a temp folder, prints its path, and makes the app list it as the drive with volume identity `FAKE-CARD` (label `FAKE M8`, 1 GB free), alongside the PC's real drives. Choose it with `invoke("choose_card", { volumeId: "FAKE-CARD" })`. Upload runs in the background like a Rescan: `showCrate(id)`, click `#upload-crate`, wait until `#upload-ok` is enabled and click it, then poll until `uploading` is false and read `#upload-status`.
- **Folder picker**: the native dialog cannot be automated. Set the root with `invoke("set_library_root", { path })`, then call `showSettings(await invoke("get_settings"))` so the page reflects it (what `--library` does).
- **Waiting on a Rescan**: click `#rescan`, then await a promise that polls until `rescanBtn.disabled` is false again.
- **Rescan progress**: the walk runs in the background and sends `scan-progress` events (`stage`: `finding`, `reading`, `saving`), shown in `#scan-progress`; the status text stays `Scanning…` until it ends. Other commands answer during a scan.
- **Port**: each run picks a free debug port, so several copies can be driven at once.
- **Reloading**: `location.reload()` in an expression hangs the driver. Run the script again for a fresh page.
- **Playback**: driven windows block autoplay, so `player.paused` stays true. Check that a Sample was sent to the player with `player.src`.
