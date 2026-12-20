# A Sample's path on the Card is fixed at Upload

M8 songs refer to samples by their path on the Card, so moving or renaming a file in the Managed Folder breaks any song that uses it. We therefore decide a Sample's Card path (Sound Type folder + short name) once, at Upload, record it in the Card's record file, and never change it afterwards — even if its Auto Tags or Sound Type are later regenerated, or the naming rules change. Only an explicit Remove can break a song.

## Consequences

- A Sample can sit in a Sound Type folder that no longer matches its current Sound Type in the Library. This is deliberate; don't "fix" it by re-filing.
- The record file on the Card, not the Library database, is the source of truth for what is on the Card and where.
