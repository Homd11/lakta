# 04: Repo basics and CI

**What to build:** Everything the public repo needs around the code:

- `LICENSE-MIT` and `LICENSE-APACHE`.
- A README skeleton in English and Arabic: what Lakta is, a privacy statement (no network, no telemetry), and placeholders for the SmartScreen and Windows 10 notes.
- `CONTRIBUTING.md`, explaining how to add a UI translation, normalization rules, date words or private-browsing markers.
- A GitHub Actions workflow on `windows-latest` that runs a format check, clippy with warnings treated as errors, and `cargo test`.
- OCR integration tests using fixture images that the tests generate themselves. They skip with a clear message when an OCR language isn't installed.
- `.gitignore` guards for databases and benchmark output.

**Blocked by:** 02

**Status:** ready-for-agent

- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` all pass locally.
- [ ] The workflow passes on GitHub once the author pushes. That run is the author's to check.
- [ ] No personal screenshots or OCR text are anywhere in the repo.
