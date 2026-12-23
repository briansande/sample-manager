# Coding standards

Judgement rules for reviewing a change. Formatting, clippy, JavaScript syntax and the tests are already enforced by `.githooks/pre-commit`; this file covers what no check can see. Domain words are defined in `GLOSSARY.md`.

## Layers

- **The core owns every domain rule.** `core/` decides what a Sample, Pack, Tag or Sound Type is and what a command does. Other layers ask it.
- **The shell forwards.** Each command in `src-tauri/src/main.rs` calls one `Core` method and converts the error to a string. A command that reads files or walks the Library runs in `spawn_blocking`, as `rescan`, `get_waveform` and `preview_file` do. The shell's only other code is setup for `scripts/drive-app.mjs`, switched on by an environment variable (`SAMPLE_LIBRARY_DATA_DIR`, which also moves the default Backup folder out of the user's Documents, and `SAMPLE_LIBRARY_FAKE_CARD`), and the running flags of jobs that work without holding the core (`SCANNING`, `UPLOADING`): one of each runs at a time, and a command that would write what a running job writes (Remove during an Upload) or uses (Restore during a Rescan, which claims `SCANNING` itself) is refused. `CANCEL_UPLOAD` asks the running Upload to stop.
- **Core code reuses the core's lookups.** A Sample by id comes from `Core::known_sample`, which fails with `Error::UnknownSample`; a Library-relative path becomes a path on the PC through `Core::original_path`.
- **The UI calls commands and renders the answers.** `ui/main.js` holds layout, list paging and selection. Facts about the domain come from the core: a fixed list, a folder of a Sample, which Samples a bulk action reaches.

## The Catalog

- **User choices are kept by Sample identity.** User Tags, Crates, checks, chosen Versions and Sound Type overrides each live in a table keyed by Sample identity (marked Packs by folder path). A Rescan leaves those tables alone, so a choice comes back with its Sample. A new kind of choice or setting also goes into Backups (`backup.rs`), except a setting that only fits this PC (the Backup folder, column widths), which a Restore leaves alone. Scan results (`samples`, `versions`, `scan_headers`, Auto Tags, inferred Sound Types) are rebuilt by every Rescan.
- **A table and its SQL share a module.** The `CREATE TABLE` and every statement that reads or writes it sit in one file: `crates.rs`, `checks.rs`, `user_tags.rs`, `catalog/library_query.rs`.
- **The Library query stays fast at 150k Samples.** Filters run against the `samples` table and its indexes, and a row's details are fetched only for the page shown (see `core/tests/library_query_scale.rs`).
- **The Library is read-only.** The app reads files under the Library Root and writes only to its data folder, to the Backup folder (new Backups, and deleting automatic ones beyond the newest ten) and, through Upload, to the Managed Folder on the Card. The Backup folder may be neither inside the Library Root nor on the Card, which is checked before every write.

## Commands

- **Bulk commands are all-or-nothing.** A command given several Sample ids checks them all first and, if one is unknown, fails with `Error::UnknownSample` and changes nothing (`check_samples`, `add_to_crate`, `add_user_tag`, `set_sound_type`). A command that writes files checks every input the same way first; if a file then fails partway, it stops and reports the error, and the record of what it did matches the disk (`remove_from_card`, and Upload's per-file record).
- **User Tags and Auto Tags stay apart.** User code writes and removes only `source = 'user'` rows; the Auto Tagger writes only `source = 'auto'` rows.

## Words and tests

- **Names, comments and UI text use the GLOSSARY's terms**, capitalised as it writes them (Sample, Pack, User Tag, Rescan).
- **Tests go through `Core`.** Files in `core/tests/` call public `Core` methods on a `LibraryFixture` and assert literal expected values. A fixture's layout imitates the real Library Root.
- **Comments are few.** Names and types say what code does; a comment says only what they cannot: why it is so, a domain rule, a gotcha. A comment that restates its code is removed.
