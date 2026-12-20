# Sample Library

A Windows desktop app (Tauri) for browsing a large WAV library and putting a small selection onto an M8's SD card. See `GLOSSARY.md` and `docs/adr/`.

## Layout

- `core/`: the Rust core. All domain behaviour sits behind the `Core` command interface. Tests in `core/tests/` drive those commands against real temp dirs; `core/tests/support/` holds the fake Library Root builder and the `tree_hash` helper.
- `src-tauri/`: the thin desktop shell. Each IPC command forwards to `Core`.
- `ui/`: the static web UI. It calls IPC commands and holds no domain logic.

## Develop

Needs Rust (stable, MSVC), Node, and WebView2.

```sh
npm install
git config core.hooksPath .githooks   # once per clone: checks run before every push
cargo test -p sample_library_core   # core tests
npm run tauri dev                   # run the app
npm run tauri build                 # installer in target/release/bundle
```
