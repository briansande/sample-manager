# Import file format

An Import file lets an agent or a script tag the Library and build Crates without being part of the app. The user applies it with **Import…** in the app's settings bar. In code, call `Core::import_file(path)`, or `Core::import(json)` with the file's text.

## Example

```json
{
  "tags": [
    { "path": "Samples From Mars/808 From Mars/WAV/Kicks/Kick 01.wav", "tags": ["boomy", "techno"] },
    { "pack": "808 From Mars", "path": "WAV/Hats/Closed/CH 01.wav", "tags": ["tight"] }
  ],
  "crates": [
    {
      "name": "Techno Kit",
      "samples": [
        { "path": "Samples From Mars/808 From Mars/WAV/Kicks/Kick 01.wav" },
        { "pack": "808 From Mars", "path": "WAV/Hats/Closed/CH 01.wav" }
      ]
    }
  ]
}
```

## Fields

The file is one JSON object, UTF-8. Both keys are optional.

- `tags`: a list of tag assignments, each `{ <Sample>, "tags": [names] }`.
- `crates`: a list of `{ "name": "Crate name", "samples": [<Sample>, ...] }`.

Any other key, anywhere, makes the app refuse the file. That catches typos like `"tag"` before they silently do nothing.

### Naming a Sample

A `<Sample>` is one of these two forms:

- `{ "path": "<Library-relative path>" }`: the path of one of the Sample's WAV files under the Library Root, `/`-separated (a `\` also works). Any Version of the Sample works, including one in a "- 16bit" sibling Pack.
- `{ "pack": "<Pack name>", "path": "<path inside the Pack>" }`: the Pack's name as the app shows it, so without a format suffix like "- 16bit", plus the file's path inside that Pack's own folder. A file that exists only in a "- 16bit" sibling is not found this way; name it by its Library-relative path instead.

Paths match exactly, including case and the extension as it is on disk (`.WAV` and `.wav` differ).

## What an import does

- **Tags become User Tags.** Each Tag goes on the Sample as a User Tag, exactly as if the user had added it. A name that differs only by case from an existing Tag takes that Tag's spelling. If the Sample already has that User Tag, nothing changes. Rescans keep them, like every User Tag.
- **Importing only ever adds.** An import never removes or changes a Tag. To undo a bad import, the user removes its Tags in the app like any User Tag: filter by the Tag, press Ctrl+A, right-click a highlighted row and pick it under **Remove Tag**. A removed Tag stays removed after a Rescan; importing a file that names it again adds it back.
- **Crates are created or added to.** A Crate whose name matches an existing one (ignoring case) gets the Samples added. Otherwise a new Crate is created, but only if at least one of its entries matches a Sample. Naming any note of a Joined Multisample adds it whole, once. Samples already in a Crate stay as they are, and nothing is removed from a Crate.
- **Unmatched entries are reported.** An entry that matches no Sample is left out, and so is one that matches several (for example two vendors' Packs with the same name and path). Each one is listed back to the user, and the rest of the file is still applied.
- **A broken file changes nothing.** If the file is not valid JSON, has an unknown key, or has a blank Tag or Crate name, nothing is imported.
