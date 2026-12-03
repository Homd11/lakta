# Lakta (لقطة)

[العربية](README.ar.md) | English

Lakta finds your screenshots by the text inside them. It reads each screenshot
with the OCR built into Windows, keeps the text in a small local database, and
searches it in English and Arabic. It lives in the tray and opens with a
hotkey.

![Typing "invoice" in Lakta's search window: every screenshot that contains the word appears, with the word marked in yellow on the screenshot itself](docs/images/demo-search.gif)

[Watch the 26-second video](docs/images/lakta-demo.mp4). The screenshots in
these demos are made-up sample data.

## Download

**[Download Lakta for Windows](https://github.com/Homd11/lakta/releases/latest/download/Lakta-setup.exe)**
(3 MB, for Windows 11 and Windows 10 22H2, 64-bit)

1. Open the file you downloaded, `Lakta-setup.exe`.
2. Windows may say **"Windows protected your PC"**, because Lakta is new and
   not signed yet. Click **More info**, then **Run anyway**.
3. It installs in a few seconds, with no administrator password.
4. Lakta starts next to the clock. Press **Win+Shift+F**, type a word you
   remember from a screenshot, and press **Enter** to copy it. If another app
   already uses Win+Shift+F, Lakta says so and lets you pick another.

The first time, Lakta reads the screenshots you already have in the
background; with thousands, that takes a few minutes. New screenshots are read
first. Older versions are on the [Releases page](https://github.com/Homd11/lakta/releases).

## See it

In Arabic, right to left: a search for «الفاتورة» (the invoice) finds it in a
chat and on a receipt.

![The search window in Arabic, finding the word الفاتورة in screenshots of a chat and a receipt](docs/images/demo-arabic.gif)

After a game, its screenshots open together. Leave some out and tag the rest
in one go.

![The tag review after a game: two screenshots are left out, and the tag Ranked is added to the other five at once](docs/images/demo-review.gif)

![The Settings window](docs/images/settings.png)

## Installing, in detail

The installer is `Lakta-setup.exe`, from the
[Releases page](https://github.com/Homd11/lakta/releases), where each release
also has it under a name with its version. It installs for your
user only and needs no administrator rights. English and Arabic installers are
the same file; it picks the language of your Windows.

**SmartScreen.** The installer isn't code-signed, because signing costs money
and Lakta is a free project; free signing for open-source projects is a later
step. So Windows shows "Windows protected your PC". Choose **More info**, then
**Run anyway**. Before you do, check that the file is the one that was
published, as below.

**Check the checksum.** Each release has a `.sha256` file next to the
installer. In PowerShell:

```
Get-FileHash .\Lakta-setup.exe -Algorithm SHA256
```

or in Command Prompt:

```
certutil -hashfile Lakta-setup.exe SHA256
```

The hash must equal the one in the `.sha256` file (case doesn't matter). If it
doesn't, don't run the file.

## Use

- Press **Win+Shift+F** to open the search window from anywhere. You can change
  the hotkey in Settings.
- Type a word or a date. `invoice`, `yesterday` and `invoice march` all work.
  Dates narrow the results.
- Keys in the results:
  - Arrow keys: move between screenshots.
  - Enter: copy the image, ready to paste into a chat.
  - Ctrl+Enter: open it.
  - Alt+Enter: show it in its folder.
  - Ctrl+Shift+C: copy its text.
  - Ctrl+T: add a tag to it.
  - Esc: close the window.
- **Tags.** Add your own words to a screenshot, such as a level or a boss, and
  search for them like any other text.
- **After a game.** Screenshots taken while a game is on screen are read once
  you stop playing. When the game closes, a window opens with the screenshots
  you took in it, all selected, so you can tag them together. Tag recent game
  screenshots in the tray menu opens it again for the latest game.
- **In the game.** After a screenshot in a game, a small hint appears for three
  seconds. For a minute after the screenshot, the hotkey opens a small box to
  tag it instead of search; Esc takes you back to the game. You can turn the
  hint off in Settings.
- **The tray icon** has Search, Pause or Resume indexing, Shortcut, Settings,
  Tag recent game screenshots and Quit.

Lakta watches your Screenshots folder (and Game Bar's captures folder if you
have one). Add or remove folders in Settings. It reads the files right in each
folder, not the folders inside it.

## Windows 10

Win+Shift+S copies the snip to the clipboard without saving a file, so Lakta
can't see it. Use something that saves a file instead: Win+Print Screen, Game
Bar (Win+Alt+Print Screen), or the save button in Snip & Sketch.

## Privacy

- Lakta itself never goes online: no telemetry, no update checks, no
  accounts. Your screenshots, their text and your tags stay on your PC.
- Its windows are drawn by Microsoft Edge WebView2, part of Windows. Lakta
  switches off what WebView2 would do online by itself (secure-DNS lookups,
  background downloads, error reports, SmartScreen). One thing it can't
  switch off: while a Lakta window is open or kept ready, WebView2 contacts
  Microsoft for its own settings, about every half hour.
- Everything stays on your PC, in `%LOCALAPPDATA%\Lakta`: the index, your tags,
  settings and thumbnails.
- The OCR is Windows' own, running on your PC.
- Lakta only reads folders you choose.
- It never downloads cloud-only files (OneDrive and similar); it skips them.
- To know which app is in front (for its name next to your screenshots, and to
  tell when you're playing), Lakta asks Windows for that app's name, with the
  least access Windows offers. It never reads another program's memory or
  puts anything into it.

## Uninstall

Open Windows Settings, then Apps, then Installed apps, and uninstall Lakta. This
always turns off "Start with Windows". The uninstaller has a checkbox, "Also
delete Lakta's data: the index, tags and settings". Leave it unticked to keep
them for a later install; tick it to delete `%LOCALAPPDATA%\Lakta`, tags
included. Your screenshots are never touched.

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

This builds the command-line tool, `target\release\lakta.exe`, and the tray
app, `target\release\lakta-app.exe`. To make the installer, install the Tauri
CLI (`cargo install tauri-cli --version 2.13.0 --locked`) and run
`cargo tauri build` in `crates/lakta-app`. See [CONTRIBUTING.md](CONTRIBUTING.md).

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
  free. Its paths include your Windows user name, so remove it before posting
  the output publicly.
- `lakta index <folder>` reads every image in the folder, newest first, and
  stores the text it finds.
- `lakta run` watches your folders and indexes each new screenshot within a few
  seconds, until you press Ctrl+C.
- `lakta search <words>` finds the indexed screenshots that contain every word.
- `lakta bench` measures OCR speed on a sample of your screenshots.

## Known limitations

- **Arabic-Indic digits:** Windows OCR can't read `٤٥١٢`. Typing them in a
  search still finds screenshots that show the Western digits `4512`, but a
  screenshot that shows Arabic-Indic digits can't be found by its numbers.
- **`ال` attached to an English word** (such as `الـPolicy`) is read as
  `PolicyJl`. Searching for `Policy` still finds it.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Lakta is licensed under either of

- [Apache License 2.0](LICENSE-APACHE)
- [MIT license](LICENSE-MIT)

at your option. Copyright Lakta contributors.
