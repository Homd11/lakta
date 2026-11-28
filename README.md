# Lakta (لقطة)

[العربية](README.ar.md) | English

Lakta finds your screenshots by the text inside them. It reads each screenshot
with the OCR built into Windows, keeps the text in a small local database, and
searches it in English and Arabic.

> **Early version.** Only the command-line tool (`lakta`) works so far,
> including live folder watching (`lakta run`). The tray app and search window
> are still being built.

## Privacy

- Everything stays on your PC. Lakta's data lives in `%LOCALAPPDATA%\Lakta`.
- Lakta never uses the network, and it has no telemetry.
- Lakta never downloads cloud-only files (OneDrive and similar). It skips
  them instead of pulling them down.
- Lakta only reads folders you choose.
- The OCR is Windows' own, running on your PC.

## Requirements

- Windows 11, or Windows 10 22H2.
- x64 (ARM64 is not supported yet).
- At least one Windows OCR language installed. To add one, open Windows
  Settings, then Time & language, then Language & region, and add the language
  with its optional features. `lakta doctor` lists what is installed.

## Build from source

You need [Rust](https://rustup.rs) (stable, 1.85 or newer).

```
cargo build --release
```

The program is `target\release\lakta.exe`.

## Use the command line

```
lakta doctor
lakta index <folder> [--limit N] [--db FILE]
lakta run [--folder DIR]... [--db FILE]
lakta search <words> [--db FILE]
lakta bench [folder] [--sample N] [--workers 1,2,4]
```

- `lakta doctor` prints what Lakta sees on your PC: Windows version, installed
  OCR languages, your Screenshots folder and whether the default hotkey is
  free. Paths in its output include your Windows user name, so remove it before
  posting the output publicly.
- `lakta index <folder>` reads every image in the folder, newest first, and
  stores the text it finds. With no folder it uses your Screenshots folder.
- `lakta run` watches your Screenshots folder (and Game Bar's captures folder
  if you have one), or only the folders you pass with `--folder` (repeatable),
  and indexes each new screenshot within a few seconds. It also catches up on
  changes made while it wasn't running. It runs until you press Ctrl+C. It
  prints the full path of each folder it watches, which includes your Windows
  user name, so remove it before posting the output publicly; for each file it
  prints only the file name.
- `lakta search <words>` finds the indexed screenshots that contain every word.
  Dates in the query, such as `yesterday`, narrow the results.
- `lakta bench` measures OCR speed on a sample of your screenshots and prints
  numbers only.

A quick check with an image of the text `Invoice 4512 Policy`:

```
> lakta index C:\temp\demo --db C:\temp\demo\test.db
Indexing 1 images from C:\temp\demo (en-US, ar-SA) into C:\temp\demo\test.db
Done: 1 indexed, 0 failed, in 0 s

> lakta search invoice --db C:\temp\demo\test.db
2026-11-28 20:18  C:\temp\demo\sample.png
    Invoice 4512 Policy
```

## Known limitations

- **Windows 10:** Win+Shift+S copies the snip to the clipboard without saving a
  file, so Lakta can't see it. Screenshots saved as files (Win+PrtScn, Game
  Bar, other tools) are indexed.
- **Arabic-Indic digits:** Windows OCR can't read `٤٥١٢`. Typing them in a
  search still finds screenshots that show the Western digits `4512`, but a
  screenshot that shows Arabic-Indic digits can't be found by its numbers.
- **`ال` attached to an English word** (such as `الـPolicy`) is read as
  `PolicyJl`. Searching for `Policy` still finds it.

## Download

Installers will be attached to the first release on the GitHub Releases page.
They are not code-signed yet, so Windows shows a SmartScreen warning ("Windows
protected your PC") when you run one. Check the checksum published with the
release before you choose Run anyway.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Lakta is licensed under either of

- [Apache License 2.0](LICENSE-APACHE)
- [MIT license](LICENSE-MIT)

at your option. Copyright Lakta contributors.
