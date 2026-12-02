# Manual checklist

Checks that can't be automated cheaply. Run them on the built installer, on a
PC you can afford to test on, with generated images rather than real
screenshots where a folder is needed. Fill in the Result column (pass, fail,
or a note) and the date.

| Check | How to check it | Result |
| --- | --- | --- |
| Install | Run `Lakta_<version>_x64-setup.exe`. No admin prompt. Lakta appears in Installed apps and the Start menu, and its tray icon shows. | |
| Installer languages | Run the installer on an English and an Arabic Windows display language. Each shows its own language. | |
| SmartScreen | Download the installer in a browser. Windows shows "Windows protected your PC"; More info, then Run anyway, installs it. | |
| Checksum | `Get-FileHash` of the installer equals the hash in the release's `.sha256` file. | |
| Global hotkey | Press Win+Shift+F from another app, then from a full-screen app. The window opens each time. Change the hotkey in Settings; the new one works and the old one doesn't. | |
| Hotkey taken | Start Lakta while another app holds Win+Shift+F. The window opens with the notice and the tray menu can pick another. | |
| Paste into Discord | Search, select a screenshot, press Enter, paste into a Discord message. The image arrives. | |
| Paste into WhatsApp | The same, into WhatsApp (desktop or web). | |
| In-game hint | Take a screenshot (Win+Alt+Print Screen) in a borderless-window game. The hint shows over the game for about 3 seconds without taking focus. The hotkey then opens the quick tag; Esc returns to the game. | |
| Game review | After closing the game, choose Tag recent game screenshots in the tray menu. Tag several at once; they are searchable by that tag. | |
| Tray | Left click opens search. The menu has Search, Pause or Resume indexing, Shortcut, Settings, Tag recent game screenshots, Quit. Pause stops indexing; Quit ends the process. | |
| Autostart | Turn on Start with Windows in Settings, sign out and in. Lakta starts in the tray. Turn it off; it doesn't. | |
| Uninstall, keep data | Uninstall with the data box unticked. The app, shortcuts and autostart entry are gone (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` has no `Lakta`). `%LOCALAPPDATA%\Lakta` still holds `lakta.db`. Reinstall: the index is still there. | |
| Uninstall, delete data | Uninstall with the data box ticked. `%LOCALAPPDATA%\Lakta` is gone, and nothing else is left under `%LOCALAPPDATA%` named Lakta or `dev.lakta.app`. | |
| Update over a running app | Run a newer installer while Lakta is running. It asks to close Lakta, installs, and autostart is still on. | |
| Data location | After a session using every window (search, review, quick tag, Settings), nothing new appears in `%LOCALAPPDATA%\dev.lakta.app` or `%APPDATA%\dev.lakta.app`. | |
| Network | During an hour of use, with the Resource Monitor Network tab or a firewall log filtered to `lakta-app.exe`, no connection is opened. | |
| Memory, before first open | Start Lakta and don't open the window. Working set in Task Manager (with its WebView2 children, if any) is under 30 MB. | |
| Memory, after use | Open the window, search, open Settings, close them. Total working set is under 200 MB. | |
| Search speed, 10,000 screenshots | Index 10,000 generated images in a temporary data folder (`LAKTA_DATA_DIR`, `LAKTA_FOLDERS`). A search takes under 100 ms. | |
| Windows 10 | On Windows 10 22H2: install, search, and the Win+Shift+S notice shows. Win+Print Screen screenshots are indexed. If no Windows 10 machine is available, write "untested". | |
