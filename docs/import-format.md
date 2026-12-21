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

- **Tags become Auto Tags.** Each Tag goes on the Sample as an Auto Tag. A name that differs only by case from an existing Tag takes that Tag's spelling. Imported Tags are kept across Rescans. Importing again adds Tags and never removes any.
- **User Tags are never touched.** An import never changes or removes a User Tag. If the Sample already has a User Tag of the same name, it gets the Auto Tag as well.
- **Crates are created or added to.** A Crate whose name matches an existing one (ignoring case) gets the Samples added. Otherwise a new Crate is created, but only if at least one of its entries matches a Sample. Samples already in a Crate stay as they are, and nothing is removed from a Crate.
- **Unmatched entries are reported.** An entry that matches no Sample is left out, and so is one that matches several (for example two vendors' Packs with the same name and path). Each one is listed back to the user, and the rest of the file is still applied.
- **A broken file changes nothing.** If the file is not valid JSON, has an unknown key, or has a blank Tag or Crate name, nothing is imported.
