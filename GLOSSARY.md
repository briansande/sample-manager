# Sample Library

A browser for a large personal WAV collection that lets you audition, tag and pick samples, then puts a small, flat selection of them onto an M8 tracker's SD card.

## Language

### The PC side

**Library**:
The user's WAV collection as it sits on the PC, under the Library Root. It is never modified by the app.
_Avoid_: Collection, source, database

**Library Root**:
The folder the Library is read from (currently `Z:\media\samples`).
_Avoid_: Source folder, base path

**Rescan**:
Reading the Library Root again so the Catalog matches what is there now; the only time the app looks at the Library's folders. New Samples appear, Samples whose files are gone drop out, and everything kept by Sample identity comes back with its Sample.
_Avoid_: Scan, refresh, sync, import

**Skip list**:
Folder names a Rescan ignores inside a Pack because they only hold copies for other software (e.g. Maschine, MPC). The user can edit it.
_Avoid_: Ignore list, exclusions, blacklist

**Catalog**:
The app's own record of what it knows about the Library: the Samples it has found, their Tags, the Crates, and the user's settings. It describes the Library but holds none of its files, and it is not the record of what is on the Card.
_Avoid_: Database, index, library

**Pack**:
A released product of Samples, such as "808 From Mars"; by default the folder two levels below the Library Root (root / vendor / pack), unless marked otherwise. Sibling Packs that differ only by a format suffix (e.g. "- 16bit") hold Versions of the same Samples; a "- Legacy" Pack is a different Pack.
_Avoid_: Library, kit, bank

**Pack-group**:
A Pack together with its format-suffix siblings (e.g. "Essential WAV From Mars" and "Essential WAV From Mars - 16bit"), shown in the app as one Pack under the name without the suffix.
_Avoid_: Pack family, product

**Pack view**:
Every Pack-group in the Library as a card showing its maker (its vendor folder), its kinds and its commonest Sound Types, to Check whole, add whole to a new or existing Crate, or open. An opened Pack is the Library list narrowed to that Pack-group, and can be added whole too, whatever its search and filters show. Adding a whole Pack can leave out Sound Types, takes each Joined Multisample whole, only the C1 to C5 notes of any other Multisample (see Multisample) but every hit of each Series, and neither uses nor changes the Checks.
_Avoid_: Pack browser, Pack grid, and "Card view" (that is the M8's)

**Pack kind**:
What a Pack-group mostly holds: Drums, Synths, Loops, FX, Vocals or Other, worked out from its Samples' Sound Types with each Multisample counted once. Each kind making up at least a quarter of it is shown, so a Pack can have several; with none it is Mixed.
_Avoid_: Genre, category, style

**Sound Type**:
The one kind of sound a Sample is, from a fixed list: KICK, SNARE, CLAP, HAT, CYMBAL, TOM, PERC, BASS, SYNTH, PAD, KEYS, LOOP, FX, VOX, OTHER. It decides which subfolder of a Crate's folder the Sample lands in on the Card.
_Avoid_: Category, instrument, class

**Sample**:
One distinct sound in the Library, shown as a single row however many copies of it exist, or within the row of its Multisample or Series.
_Avoid_: Sound, file, clip

**BPM**:
The speed of a LOOP, as its name or else a folder says it: a number written with "bpm" (`105bpm`, `120 BPM`), or else the last separate whole number from 60 to 200. A number inside a word (`CR78`) or a time signature (`6-8`) is not one, and `75-5` is 75.5. When the name says none, the nearest folder inside the Pack with a number written with "bpm" (`Drum Loops 120 BPM`) gives it, and the app shows it at the end of the Sample's name (`Enka_B_CR78 120`) while the Sample is a LOOP and not a note of a Multisample. The file, its Sample identity and its grouping in a Series keep the original name. The app never works it out from the audio.
_Avoid_: Tempo, speed

**Sample identity**:
What names a Sample across Rescans: its Pack-group (the Pack's path with any format suffix like "- 16bit" removed) plus its relative path inside the Pack, e.g. `Samples From Mars/808 From Mars/Kicks/BD 01.wav`. Tags, Crates, checks, chosen Versions and Card records are all kept by it, so they survive Rescans.
_Avoid_: Sample path, file path, key

**Version**:
One WAV file that holds a Sample; a Sample has one or more Versions (e.g. a 24-bit and a 16-bit release of the same hit). Only one Version of a Sample, the Chosen Version, is put in a Crate's folder on the Card.
_Avoid_: Copy, duplicate, variant

**Chosen Version**:
The Version of a Sample that is previewed and Uploaded: the best one (highest bit depth, then sample rate, then largest file) unless the user picked another. Choosing a different Version does not change a Sample already on the Card.
_Avoid_: Default version, active version, selected version

**Multisample**:
A group of Samples that are the same sound recorded at successive pitches, shown as one row that expands to its individual notes. Its notes are named in their file names by note name (`Pluck C3`) or by MIDI note number (`SFM-MicroMoog1-60`), and are shown with their note names either way. A numbered set is taken for a Multisample only when its numbers are 12 to 127, at least 20 different ones, and nothing else in its folder is numbered like a Series; in doubt it is a Series. The row stands for every note that matches the search and filters when it is tagged, Unchecked or given a Sound Type, but Checking it or adding it to a Crate takes a Joined Multisample whole; of any other it takes only the Cs from C1 to C5 among them, or if there are none the one note closest to C3 (named as the Packs do: C-2 is MIDI note 0, C3 is 60). In a Crate view it takes all the notes that Crate holds, as they were already chosen. Its notes share one Sound Type choice: changing it on any of them changes them all, shown or not.
_Avoid_: Instrument, sample set, chromatic set

**Joined Multisample**:
A Multisample of any Sound Type but the drums (KICK, SNARE, CLAP, HAT, CYMBAL, TOM), PERC and LOOP. It is one item among the Checks and in a Crate, whichever of its notes was picked, and one file on the Card: every note from C0 to C5 one after another at full length, each starting at a marker, for the M8 to slice with SLICE set to FILE. A note it lacks is repitched from the nearest it has. Upload builds the file; the Library holds none. Its single notes can be played and tagged but never go in a Crate or on the Card. A Sound Type choice that makes a Multisample joined, or no longer so, changes what the Checks and Crates hold to match (ADR 0003).
_Avoid_: Sample chain, sliced sample, instrument

**Stand-in note**:
The note of a Joined Multisample nearest C3, the lower on a tie, whose Sample identity stands for the whole in the Checks, in Crates and in the Record file.
_Avoid_: Root note, representative

**Series**:
Three or more Samples in the same folder whose names are the same apart from a number at the end (e.g. `BD A 808 Decay A 01` to `06`), shown as one row that expands to its hits in number order. Names that are only a number are not grouped. The numbers are not pitches (a set numbered by MIDI note is a Multisample), and the hits may be quite different sounds, so the row stands for every hit that matches the search and filters (in a Crate view, those that Crate holds), whatever is done with it: Checking, Unchecking, adding to a Crate, tagging or changing the Sound Type. Clicking it plays the lowest-numbered of them. A hit changed by itself changes alone. A note of a Multisample is never in a Series.
_Avoid_: Group, variations, round robin, set

**Tag**:
A descriptive label attached to a Sample, saying what it is or what it suits (e.g. `kick`, `techno`, `8-bit`). Tags are either Auto Tags or User Tags.
_Avoid_: Category, genre, label

**Auto Tag**:
A Tag the app works out from the Sample's path and name, thrown away and worked out again on every Rescan. It cannot be removed, and it looks slightly different from a User Tag.
_Avoid_: Generated tag, suggested tag

**User Tag**:
A Tag the user applied, or that an Import file added on the user's behalf. The user can remove it; nothing automatic ever changes or removes it.
_Avoid_: Manual tag, custom tag

**Crate**:
A named, user-curated set of Samples chosen to take onto the M8 together (e.g. "Techno Kit"). A Sample can be in many Crates. Its folder on the Card is fixed by the first Upload that leaves any of its Samples there: renaming the Crate after that changes only its name in the app, and later Uploads go to the same folder. An Upload that is cancelled or fails before then fixes nothing.
_Avoid_: Playlist, kit, collection, folder

**Check**:
To mark a Sample in the Library as one to add to a Crate. Checking a Multisample's row, a whole Pack or every shown row takes each Joined Multisample whole, only the C1 to C5 notes of any other Multisample (see Multisample) but every matching hit of each Series, and its box shows as checked once all it takes are; Unchecking reaches every note or hit. A single hit, or a single note of a Multisample that is not joined, can be Checked on its own; Checking one of a Joined Multisample Checks it whole. Checks stay until the user clears them, across restarts and Rescans. Checking is not selecting: a plain click on a row plays it, and a Selection leaves the checks alone.
_Avoid_: Tick, mark, select

**Selection**:
Rows of the list highlighted together (Shift-click, Ctrl-click, Shift+Up/Down, or Ctrl+A for every shown row) to Check, Uncheck, add or remove User Tags at once with the right-click menu, to change their Sound Type in the detail panel, or to add them to a Crate by dragging them onto it. Building one never plays anything, and stops whatever is playing. It is temporary: never saved, and cleared by a plain click, Escape or any change to the list. A Multisample's row in it stands for all its shown notes when Unchecking, tagging or changing the Sound Type, and when Checking or dragging for the whole of a Joined Multisample or the C1 to C5 notes of any other (all of them in a Crate view). A Series' row stands for all its shown hits, whatever is done. A note or hit highlighted by itself is always taken.
_Avoid_: Highlight, multi-select, and "selection" for checked Samples

**Import file**:
A JSON file, written by an agent or script, that puts User Tags on Samples and adds Samples to Crates; its format is in `docs/import-format.md`. Entries that name no Sample are reported back.
_Avoid_: Tag file, batch file

**Backup**:
A small file holding the user's choices (User Tags, Crates, Checks, Chosen Versions, Sound Type overrides, Pack marks and settings), kept by Sample identity in the Backup folder on the PC. It holds no Auto Tags or scan results, which a Rescan rebuilds, nor the Backup folder setting and the Sample list's column widths, which belong to this PC. Made by hand, automatically when the app opens (at most once a day; the newest ten are kept), or just before a Restore.
_Avoid_: Export, snapshot, Import file, copy of the Catalog

**Restore**:
Replacing all the user's current choices with those in a Backup, never merging the two. The current ones are backed up first. The Backup folder setting and the column widths stay as they are.
_Avoid_: Import, merge, undo

### The M8 side

**Card**:
The M8's SD card, as seen when it is plugged into the PC. The user chooses which Drive it is once; after that it is found by its Volume identity.
_Avoid_: Device, SD, and "drive" as a name for the Card itself (a Drive is any disk the PC sees)

**Drive**:
Any disk the PC sees, such as the system disk, a USB stick or the Card. The user picks the Card from the Drives plugged in.
_Avoid_: Volume, disk, device

**Volume identity**:
What tells one Drive from another whatever drive letter Windows gives it, so the Card is recognised as E: today and F: tomorrow.
_Avoid_: Drive letter, serial, drive ID

**Managed Folder**:
The single folder on the Card that the app owns: `/LIB`, with one folder per Uploaded Crate and in it one subfolder per Sound Type (e.g. `/LIB/Techno Kit/KICK`). A Crate's folder has the name the Crate had when it was fixed (see Crate), changed where the Card can't hold it or another Crate's folder has it, and holds every Sample Uploaded in that Crate, so a Sample in two Crates is on the Card twice. Uploads put files there, Remove takes them out, and nothing outside it is ever touched. The Card view flags any file in it that disagrees with the Record file.
_Avoid_: Sync folder, output folder

**Card name**:
The short file name a Sample gets on the Card: its Pack prefix, then its own name, within about 24 characters. A Joined Multisample ends in the notes it holds (`SH5 Fisherman C0-C5`), any other Multisample's note in its note (e.g. `808 Tom C3`), and a loop's in its BPM, if its name or folder says one (e.g. `LinL HH Stop 105`), before any number that avoids a clash. A name ending in a BPM leaves out "loop", and when cut keeps the loop's own number (`STO_Loops_A_07_G#` → `ModularC STO A07 120`). Decided once for each Crate's folder, at Upload.
_Avoid_: Short name, M8 name

**Pack prefix**:
The few characters at the start of a Card name that say which Pack-group it came from, worked out from that Pack-group's own name alone; no two Pack-groups in the real Library share one (ADR 0002).
_Avoid_: Pack tag, abbreviation

**Record file**:
The app's list, kept inside the Managed Folder, of every file an Upload put there and the Sample each one holds. A Sample is listed once for each Crate's folder that holds it. It, not the Catalog, says what is on the Card and where. While an Upload runs, each file it copies is first listed in a small file of additions beside the Record file, which are moved into it when the Upload ends; additions left by an interrupted Upload count as part of the Record file.
_Avoid_: Manifest, index, sync state

**Upload**:
Copying a Crate's Samples into that Crate's folder in the Managed Folder, building the file of each Joined Multisample as it goes. A Sample already in that folder is skipped, wherever else on the Card it is. Only Crates can be Uploaded: one, or all of them at once, each into its own folder. Upload only ever adds. It can be cancelled between files: what was copied stays, and Uploading again copies the rest.
_Avoid_: Sync, send, push, export

**Remove**:
Erasing files from the Managed Folder, done explicitly from the Card view: Samples, or Unrecognised files. A Missing file is only dropped from the Record file. The only way anything leaves the Card.
_Avoid_: Delete, unsync

**Card view**:
What is actually on the Card, read fresh each time: one row for each Crate's folder in the Managed Folder, named with its Crate where the two names differ, with its number of files, their size on the Card, and how many are Missing, Unrecognised or no longer in the Crate. An expanded row lists its Sound Type folders and in them the files, each with its Library origin. Below the rows is everything outside `/LIB`, shown read-only. A Sample in two Crates' folders is listed in both, and each file is Removed by itself. A file whose Sample was taken out of the Crate, or is there now as a Joined Multisample where the file is a single note (or the other way round), is labelled "No longer in this Crate" but stays until it is Removed; a Sample the last Rescan did not find is still in its Crate. A folder no Crate has any more is still shown, as no Crate's even if a new Crate has the old one's name, until an Upload of that Crate carries on in it.
_Avoid_: Card browser, device view

**Missing**:
A file the Record file lists that is not on the Card (e.g. deleted on the M8). Upload puts it back at its recorded path.

**Unrecognised**:
A file in the Managed Folder that the Record file does not list, so no Upload put it there (e.g. placed by hand).
_Avoid_: Unknown, orphan, stray
