# 16: Final checks and release

**What to build:** The first public release:

- **Installer:** an NSIS build through Tauri, with all data confirmed to land in `%LOCALAPPDATA%\Lakta` (including WebView2's data).
- **Release workflow:** a GitHub Actions workflow that, on a version tag, builds the installer and its SHA-256 checksum and attaches them to a draft GitHub Release.
- **Final README (English and Arabic):**
  - screenshots that contain no personal data
  - the SmartScreen explanation and how to verify the checksum
  - the Windows 10 note and the privacy statement
- **Final checks:**
  - zero outbound network connections during a session
  - the memory targets measured
  - the full manual checklist run through
  - a Windows 10 smoke test if a Windows 10 machine or VM is available, otherwise documented as untested

**Blocked by:** 01–15

**Status:** built and checked (2026-12-03), except what's noted. The release workflow is untested: no GitHub remote yet.

- [x] The installer installs, autostart works, and uninstalling removes the app. Whether to keep user data on uninstall is asked during uninstall. (Silent install and uninstall on Windows 11. Autostart was checked by running the Run entry, not by signing out.)
- [ ] No network connections are observed during an hour of use. **Not met; the author accepted it and the README states it:**
  - Lakta's own code opens none.
  - WebView2's main process contacted Microsoft twice in the hour (its own settings), with no switch found to stop it.
  - WebView2's other traffic (secure DNS, config, components, error reports) is switched off in every window.
- [x] Memory is under 30 MB before the first open and under 200 MB after. Search takes under 100 ms with 10,000 screenshots. (9.8 to 15.5 MB before the first open; 109 to 123 MB after; 15 to 40 ms per search.)
- [ ] The release workflow produces a draft release with the installer and checksum. Publishing it is the author's call. (Written, but never run: the repo isn't on GitHub yet.)
