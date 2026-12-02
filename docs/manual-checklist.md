# Manual checklist

Checks that can't be automated cheaply. Run them on the built installer, on a
PC you can afford to test on, with generated images rather than real
screenshots where a folder is needed. Fill in the Result column (pass, fail,
or a note) and the date.

Results below are for v0.1.0 on Windows 11, x64, from 2026-12-02, unless a row
says otherwise. "Ticket NN" means the check was run live when that ticket was
built. Where the hotkey matters, the tests used Win+Shift+Y, because another
app on the test PC holds Win+Shift+F.

| Check | How to check it | Result |
| --- | --- | --- |
| Install | Run `Lakta_<version>_x64-setup.exe`. No admin prompt. Lakta appears in Installed apps and the Start menu, and its tray icon shows. | Pass. A silent install (`/S`) for the current user put Lakta in `%LOCALAPPDATA%\Lakta`, with an uninstall entry and a Start menu shortcut. The installed app ran and indexed a test folder. The installer's pages were not clicked through. |
| Installer languages | Run the installer on an English and an Arabic Windows display language. Each shows its own language. | Untested. Only an English Windows was available. |
| SmartScreen | Download the installer in a browser. Windows shows "Windows protected your PC"; More info, then Run anyway, installs it. | Untested. It needs a downloaded release, and no release has been published yet. |
| Checksum | `Get-FileHash` of the installer equals the hash in the release's `.sha256` file. | Untested until the first release: the release workflow has not run yet. |
| Global hotkey | Press Win+Shift+F from another app, then from a full-screen app. The window opens each time. Change the hotkey in Settings; the new one works and the old one doesn't. | Pass. Tickets 08 and 14 covered it from another app and over a full-screen stand-in game. Ticket 15 covered changing it in Settings. |
| Hotkey taken | Start Lakta while another app holds Win+Shift+F. The window opens with the notice and the tray menu can pick another. | Pass. Covered in ticket 08. On the test PC Win+Shift+F really is taken, and Settings says so. |
| Paste into Discord | Search, select a screenshot, press Enter, paste into a Discord message. The image arrives. | Pass. The author checked it in ticket 09. |
| Paste into WhatsApp | The same, into WhatsApp (desktop or web). | Pass. The author checked it in ticket 09. |
| In-game hint | Take a screenshot (Win+Alt+Print Screen) in a borderless-window game. The hint shows over the game for about 3 seconds without taking focus. The hotkey then opens the quick tag; Esc returns to the game. | Pass. In ticket 14, with a stand-in borderless game, the game kept focus and a click on the hint reached the game. Quick tag opened within a minute of the screenshot, and Esc returned to the game. |
| Game review | After closing the game, the review window opens with that game's screenshots. Tag several at once; they are searchable by that tag. Tag recent game screenshots in the tray menu opens it again. | Pass. Ticket 13 checked it with stand-in games, plus the redesign check. The tray item itself was not clicked live. |
| Tray | Left click opens search. The menu has Search, Pause or Resume indexing, Shortcut, Settings, Tag recent game screenshots, Quit. Pause stops indexing; Quit ends the process. | Partly. The menu was seen in ticket 08. Pause and Quit were not rerun on the installed build. |
| Autostart | Turn on Start with Windows in Settings, sign out and in. Lakta starts in the tray. Turn it off; it doesn't. | Pass, without signing out. Turning it on in the installed app's Settings wrote `"%LOCALAPPDATA%\Lakta\lakta-app.exe"` to the Run key, and running that entry started the installed app. Turning it off removed the entry (ticket 15). |
| Uninstall, keep data | Uninstall with the data box unticked. The app, shortcuts and autostart entry are gone (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` has no `Lakta`). `%LOCALAPPDATA%\Lakta` still holds `lakta.db`. Reinstall: the index is still there. | Pass, with a silent uninstall (`/S`). |
| Uninstall, delete data | Uninstall with the data box ticked. `%LOCALAPPDATA%\Lakta` is gone, and nothing else is left under `%LOCALAPPDATA%` named Lakta or `dev.lakta.app`. | Pass, with a silent uninstall plus `/DELETEAPPDATA`. |
| Update over a running app | Run a newer installer while Lakta is running. It asks to close Lakta, installs, and autostart is still on. | Untested. |
| Data location | After a session using every window (search, review, quick tag, Settings), nothing new appears in `%LOCALAPPDATA%\dev.lakta.app` or `%APPDATA%\dev.lakta.app`. | Pass. The installed app's WebView2 profile was in `%LOCALAPPDATA%\Lakta\WebView2`, and nothing appeared under `dev.lakta.app`. A test checks that all four windows set it. |
| Network | During an hour of use, with the Resource Monitor Network tab or a firewall log filtered to `lakta-app.exe` and its WebView2 processes, no connection is opened. | Partly. Over an hour on the fixed build there was no DNS and no UDP, and Lakta's own process opened nothing. WebView2's main process connected to Microsoft twice: at the first open, then 33 minutes later. See the note below the table. |
| Memory, before first open | Start Lakta and don't open the window. Working set in Task Manager (with its WebView2 children, if any) is under 30 MB. | Pass: 9.8 to 15.5 MB, private working set, release build. WebView2 doesn't start until the first open. |
| Memory, after use | Open the window, search, open Settings, close them. Total working set is under 200 MB. | Pass: 109 to 111 MB after opening and searching, with lakta-app and its 6 WebView2 processes, and 122.9 MB after an hour of use (7 WebView2 processes). Settings was not open during those measurements. |
| Search speed, 10,000 screenshots | Index 10,000 generated images in a temporary data folder (`LAKTA_DATA_DIR`, `LAKTA_FOLDERS`). A search takes under 100 ms. | Pass: 15 to 40 ms per search, including starting the `lakta` process, over 10 queries. Indexing the 10,000 images took 11 minutes. |
| Windows 10 | On Windows 10 22H2: install, search, and the Win+Shift+S notice shows. Win+Print Screen screenshots are indexed. If no Windows 10 machine is available, write "untested". | Untested: no Windows 10 machine or VM was available. |

## Network

Lakta's own code opens no connections. Its windows are drawn by Microsoft Edge
WebView2, which went online by itself in the first measured hour:

- secure-DNS probes to `dns.google`
- Edge's configuration from `config.edge.skype.com`
- components from `edge.microsoft.com`
- network-error reports to `ecs.nel.measure.office.net`

Since then every window passes WebView2 switches that turn these off (see
`BROWSER_ARGS` in `crates/lakta-app/src/window.rs`). With them, one kind of
connection is left. WebView2's main process contacts Microsoft (an HTTPS
connection to Microsoft's servers) when Lakta's first window starts the
engine, and again about every half hour while it runs: twice in the hour
measured. It goes outside WebView2's network stack, so no switch found
reaches it.

With "Keep the search window ready" off, WebView2 shuts down whenever the
window is closed, so this happens only while a window is open.
