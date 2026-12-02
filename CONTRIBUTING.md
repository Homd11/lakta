# Contributing to Lakta

Thanks for helping. Lakta is a Windows app in Rust that finds screenshots by
the text inside them. Please read the privacy rule below before sending
anything.

## Set up

You need Windows 11 (or Windows 10 22H2), x64, and
[Rust](https://rustup.rs) stable 1.85 or newer. Some tests need Windows OCR
languages (English and Arabic); they skip with a message when a language is
missing, so a PC without them can still run the suite.

```
git clone <your fork>
cd lakta
cargo build
```

The workspace has four crates:

- `lakta-core`: the platform-independent engine (search, normalization, OCR
  merge, SQLite index).
- `lakta-windows`: thin adapters over Windows APIs (OCR, known folders,
  hotkeys, the file-system probe and the folder watcher).
- `lakta-cli`: the `lakta` command-line tool.
- `lakta-app`: the Tauri tray app and search window (`ui/` is plain HTML, CSS
  and JavaScript; no npm).

## Checks every change must pass

Run these from the repo root. CI runs the same three.

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The global-hotkey tests in `crates/lakta-windows/tests/system.rs` register real
hotkeys, so they skip themselves when the `CI` environment variable is set.
They run normally on your PC. If only those fail, another test run may be
holding the same hotkeys; run again.

## Running the tray app

```
cargo run -p lakta-app
```

To try it without touching your real screenshots, point it at a temporary
data folder and a folder of generated images (these variables are for
development; they are read in every build):

- `LAKTA_DATA_DIR`: where the index, thumbnails, `settings.json` and the
  WebView2 profile go (default `%LOCALAPPDATA%\Lakta`).
- `LAKTA_FOLDERS`: the folders to watch, separated by `;` (default: your
  Screenshots folder, plus Game Bar's captures folder if it exists).
- `LAKTA_FAKE_WINDOWS_BUILD`: pretend to be this Windows build, e.g. `19045`
  to see the Windows 10 notice.
- `LAKTA_LOG_TIMING`: print how long showing the window took, until it is
  visible and focused.

Icons are generated from `crates/lakta-app/icons/*.svg` with
`cargo install tauri-cli --locked` and `cargo tauri icon <svg> -o <folder>`;
the results are committed.

## How we write code

- **Test first.** Write the failing test, watch it fail for the reason you
  expect, then make it pass.
- **One test seam.** The behavior lives in `lakta-core` behind the `Engine`
  API (`crates/lakta-core/src/engine.rs`) and is tested with fake ports (a fake
  OCR, a fake clock, and a fake file system behind the `FileProbe` port: see
  `FakeDisk` in the engine tests) and an in-memory database. Windows adapters stay thin and
  are tested against the real Windows APIs. Test what a user can observe, not
  internal tables or calls.
- No `unwrap` or `expect` outside tests. Use `thiserror` for library errors and
  `anyhow` only in the CLI binary.
- Public items get doc comments. Comments explain why, not what.
- Nothing machine-specific: no hard-coded user paths, languages or hotkeys.
  Folders come from Windows known-folder lookups, and OCR languages come from
  what Windows reports as installed.

## Privacy rule

**Never commit real screenshots or text read from them.** That includes
fixtures, test expectations, benchmark output with recognized text, bug-report
logs and README images. Tests make their own images: see
`crates/lakta-windows/tests/common/mod.rs`, which renders text to pixels with
GDI. `.gitignore` blocks `*.png`, `*.jpg`, `*.jpeg` and `*.bmp` everywhere
except `docs/images/`, which is for README pictures that contain no personal
data. Paths printed by `lakta doctor` and the folder paths printed by
`lakta run` include your Windows user name; remove it before sharing.

## Adding language support

Today these three places take contributions:

- **Normalization rules** (how spelling variants match): `normalize` in
  `crates/lakta-core/src/normalize.rs`. Add a test in the same file first.
- **Date words** (words like "yesterday" in your language): the `DATE_WORDS`
  table in `crates/lakta-core/src/query.rs`.
- **OCR language to script**: the `language_script` function in
  `crates/lakta-core/src/script.rs`, which maps an OCR language tag to the
  script it reads.

- **UI translations:** copy `crates/lakta-app/ui/i18n/en.json` to a file named
  after the language (`fr.json`) and translate the values. Then add the
  language to `SUPPORTED` in `crates/lakta-app/ui/i18n.js`, and to the tray
  menu's strings in `crates/lakta-app/src/strings.rs`.
- **Private-browsing markers**, the localized window titles such as "Incognito"
  or "InPrivate" that Lakta must not record: the `PRIVATE_MARKERS` table in
  `crates/lakta-core/src/engine/clue.rs`.

## License

By contributing you agree that your work is licensed under the project's
licenses: MIT OR Apache-2.0 (see `LICENSE-MIT` and `LICENSE-APACHE`).
