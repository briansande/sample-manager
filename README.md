# Sample Library

A Windows desktop app for browsing a large personal WAV collection, auditioning and tagging samples, and putting a small, flat selection of them onto a [Dirtywave M8](https://dirtywave.com/) tracker's SD card.

Your sample folders are only ever read. The app never moves, renames or deletes anything in them. On the Card it writes only inside its own `/LIB` folder.

![The Library view: every Sample in one list, with the selected Kick's waveform, Tags and Versions on the right](docs/images/library.png)

## What it does

- **One row per sound.** A Rescan walks your Library Root and lists every Sample once, even when a Pack ships it twice (say a 24-bit Pack and its "- 16bit" sibling). Those copies become **Versions** of one Sample. The best one is used unless you pick another.
- **Audition fast.** Click a row to play it and see its waveform. Up/Down move through the list and play as you go, and Space replays or stops. Recently played audio is cached locally, so a slow network drive stays quick.
- **Sound Types and Tags.** Each Sample gets a Sound Type (KICK, SNARE, HAT, PAD, LOOP…) and Auto Tags worked out from its path. You add your own User Tags, one at a time or in bulk. Search, filter by Sound Type, Pack or any combination of Tags, and click the Name, Pack or Size header to sort.
- **Multisamples.** Sets of the same sound at successive pitches, named by note or by MIDI number, collapse into one row that expands to its notes (Right/Left arrows). Checking the row, or dragging it onto a Crate, takes the whole sound as one item, which goes to the Card as one file holding every note from C0 to C5. On the M8, load it in a Sampler and set SLICE to FILE: each key then plays its own recording. Multisamples of drums, percussion and loops are not joined: they give their Cs from C1 to C5 as separate files, and any other note can be added on its own from the expanded row.
- **Series.** Numbered hits of a drum sound, such as `BD A 808 Decay A 01` to `06`, collapse into one row too. Checking the row, dragging it onto a Crate, tagging it or changing its Sound Type takes every hit in it that matches the search and filters.
- **Packs at a glance.** The Pack view shows every Pack as a card, with who made it and what it holds (Drums, Synths, Loops… and its commonest Sound Types). Show one kind at a time, or search by name or maker. **Add to Crate…** puts a whole Pack into a new or existing Crate, leaving out any Sound Types you don't want. You can also Check a whole Pack with one click, or double-click to open it. Each card also says how much of the Pack is on the Card.
- **Crates.** Gather Samples into named sets, such as "Techno Kit", to upload together. Drag a Sample or a whole Selection onto a Crate to add it.
- **Upload to the M8.** A Crate's Samples are copied into `/LIB/<Crate>/<SOUND TYPE>/` on the Card, under short names that start with a Pack prefix (e.g. `DustyD Kick 01.wav`). Once a Crate has files on the Card it keeps its folder there, even if you rename it. Each Crate's folder is complete by itself, so a Sample in two Crates is copied into both. Upload only ever adds. A file's place on the Card is fixed once it is there, so M8 songs that use it keep working. Upload one Crate, or all of them at once. A running Upload can be cancelled; Uploading again copies the rest.
- **See what is on the Card.** The Card view reads the Card fresh and shows one row for each Crate's folder, with its number of files and size. Expand a row to see its files and where each came from. It flags files that were deleted on the M8 (*missing*), put there by hand (*unrecognised*), or whose Sample you have since taken out of the Crate (*No longer in this Crate*).
- **Backups of your own work.** Your Tags, Crates, Checks and other choices are saved to a small file in `Documents\Sample Library Backups`, automatically at most once a day when you open the app and something has changed, or whenever you press **Back up now**. **Restore…** puts one back.
- **Import from a script or agent.** An Import file (JSON) can tag Samples and build Crates in bulk. See [docs/import-format.md](docs/import-format.md).

## A typical session

1. **Choose…** a Library Root and press **Rescan**. Later Rescans only read what changed.
2. Browse, search and filter. Click a row to hear it.
3. Build a Crate: drag rows onto it, Check the rows you want and press **Add** next to **Add checked to**, or press **Add to Crate…** on a Pack.
4. Under **M8 Card**, press **Choose…** and pick the SD card's drive. The app recognises it by its volume, so it is found again whatever drive letter Windows gives it next time.
5. Open the Crate and press **Upload this Crate to Card**. It shows how many Samples it would copy and the space they need before anything is written. **Upload all Crates…**, under the Crate list, does the same for every Crate at once.

### Working on many rows at once

Shift-click, Ctrl-click, Shift+Up/Down or Ctrl+A highlight several rows. Right-click them to Check, Uncheck, add a User Tag or remove one. The Sound Type dropdown in the panel on the right then changes all of them. Highlighting stops whatever is playing, and Escape clears it.

![Right-click menu on three highlighted loop rows: add a User Tag, Check, Uncheck, Remove Tag](docs/images/menu.png)

### Crates

![A Crate called Techno Kit with four Samples, each marked "on Card"](docs/images/crate.png)

### The Card view

![The M8 Card view: one row for each Crate's folder with its number of files and size. Techno Kit is expanded to its Sound Type folders and files, each file with its Library origin; an old folder no Crate has says it holds one missing and one unrecognised file](docs/images/card.png)

Remove from here is the only way the app takes anything off the Card. It asks first. Check single files, a whole Crate's folder, or every file no longer in its Crate; a copy of the same Sample in another Crate's folder stays.

### Keyboard and mouse

| Key or button | Does |
| --- | --- |
| Up / Down | Move through the list and play |
| Space | Replay or stop |
| C | Check or Uncheck the playing row (for a Multisample's row, the whole sound, or its Cs from C1 to C5 if it is of drums, percussion or loops; for a Series' row, its hits) |
| Right / Left | Expand or collapse a Multisample or Series, or the focused Crate folder in the Card view (Tab reaches it; Enter works too) |
| Shift+Up / Shift+Down | Extend the highlight |
| Enter | Open the highlighted Pack (in the Pack view) |
| Ctrl+A | Highlight every shown row |
| Escape | Close the menu, then clear the highlight |
| Mouse back button | Return to the view shown before (the Library, the Pack view, an opened Pack, a Crate or the Card view) |

### Settings worth knowing

- **Skipped folders**: folder names inside a Pack that a Rescan ignores because they only hold copies for other software (Maschine, MPC, Ableton…). You can edit the list.
- **Mark folder as Pack…**: for a Pack that does not sit at the usual `vendor / pack` depth.
- **Backups**: where Backups are written, **Back up now** and **Restore…**. A Restore replaces all your current choices, after backing them up and asking first. The newest 10 automatic Backups are kept; the others are never deleted.
- **Audio cache**: how much recently played audio to keep on this PC.

The words used throughout (Pack, Version, Check, Crate, Card name…) are defined in [GLOSSARY.md](GLOSSARY.md).

## Develop

Needs Rust (stable, MSVC), Node, and WebView2 (already on Windows 10/11).

```sh
npm install
git config core.hooksPath .githooks   # once per clone: checks run before every commit
cargo test -p sample_library_core     # core tests
npm run tauri dev                     # run the app
npm run tauri build                   # installer in target/release/bundle
```

The pre-commit hook runs formatting, clippy and the tests. There is no CI.

### Layout

- `core/`: the Rust core. All domain behaviour sits behind the `Core` command interface. Tests in `core/tests/` drive those commands against real temp dirs. `core/tests/support/` holds the fake Library Root builder and the `tree_hash` helper.
- `src-tauri/`: the thin desktop shell (Tauri 2). Each IPC command forwards to `Core`.
- `ui/`: the static web UI. It calls IPC commands and holds no domain logic.
- `scripts/`: `drive-app.mjs` launches the built app and runs JavaScript in its page; `make-library.mjs` writes a fake Library and a fake M8 Card for it. See [docs/agents/running-the-app.md](docs/agents/running-the-app.md).
- `docs/adr/`: decisions worth remembering, such as why Card paths never change after Upload.

The screenshots above come from a demo Library of synthesized sounds with invented Pack names.
