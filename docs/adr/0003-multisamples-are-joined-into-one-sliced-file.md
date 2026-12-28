# A Multisample goes to the Card as one file the M8 slices

An M8 Sampler instrument holds one file, so a Multisample's notes as separate files can't be played from one instrument. We used to Upload only its Cs from C1 to C5, which the M8 then repitched. The M8 can also cut a file into up to 128 slices and play each on its own key, so Upload now builds one file of all the notes and leaves the single notes off the Card.

- **Markers, not even spacing.** Each note starts at a cue marker stored in the file (SLICE set to FILE). Equal slices would pad every note to the length of the longest, or cut long ones off.
- **C0 to C5, always 61 slices.** The M8 plays the first slice on its lowest note, which it calls C-1 and sounds as the Packs' C0. Starting there keeps every slice at its true pitch. A slice plays on one key only, so a missing note is filled by repitching the nearest one rather than left silent.
- **Not drums, percussion or loops.** Those are wanted one at a time, where the note played should set the pitch. A Series is never joined for the same reason.

Tried on a real M8 before it was built (latest firmware, December 2026).

## Consequences

- A joined Multisample is one member of the Checks and of a Crate, kept as the identity of its stand-in note (the one nearest C3). The Record file marks its file `"joined": true`, so a single note Uploaded under the same identity is never taken for it.
- The file is as fixed as any other (ADR 0001): choosing another Version of a note, or a Rescan finding more notes, does not change it. Remove it and Upload again for a new one.
- A Rescan that finds a note nearer C3 changes the stand-in, so the next Upload adds the Multisample again beside the old file.
- The files are large, often tens of megabytes. Their size before an Upload is an estimate, made from the notes' file sizes.
- The user has to set SLICE to FILE on the M8. The app can only remind them.
