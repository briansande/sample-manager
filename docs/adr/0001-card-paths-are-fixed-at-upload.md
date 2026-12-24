# A Sample's path on the Card is fixed at Upload

M8 songs refer to samples by their path on the Card, so moving or renaming a file in the Managed Folder breaks any song that uses it. We therefore decide a Sample's path in a Crate's folder (`/LIB/<Crate>/<SOUND TYPE>/<Card name>`) once, when that Crate is Uploaded, record it in the Card's Record file, and never change it afterwards — even if its Auto Tags or Sound Type are later regenerated, or the naming rules change. Only an explicit Remove can break a song.

Each Crate's folder is complete by itself: a Sample in two Crates is copied into both. Keeping one copy and leaving it out of the second folder would save space, but the M8 browses by folder, so the Crate the user put together would no longer be there to browse. Samples are small and Cards are large, so we accept the duplicates.

## Consequences

- A Sample can sit in a Sound Type folder that no longer matches its current Sound Type in the Library. This is deliberate; don't "fix" it by re-filing. The same Sample can even sit in different Sound Type folders of two Crates.
- The Record file on the Card, not the Catalog, is the source of truth for what is on the Card and where. It lists one file per Sample and Crate folder.
- "Already on the Card" is asked of one Crate's folder for Upload and in a Crate view, and of the whole Card in the Library and Pack views.
- A Crate's folder is fixed by the first Upload that leaves any of its Samples there. The folder is saved before the first file is copied and taken back when the Upload ends with nothing in it, so if the app dies in between it stays fixed: a Crate may keep an old name it never used, but can never forget a folder that has its files. Renaming the Crate later changes only its name in the app: following the new name would break songs or copy everything twice. The app shows the folder where the two differ, and a new Crate given the old name gets another folder.
- A Crate must get the same folder at every Upload, so the folder is kept with the Crate in the Catalog and in Backups. When a Crate is deleted its folder and files stay, and a later Crate whose name gives the same folder carries on in it. The folder becomes that Crate's at its first Upload, not before: until then the Card view shows it as no Crate's.
