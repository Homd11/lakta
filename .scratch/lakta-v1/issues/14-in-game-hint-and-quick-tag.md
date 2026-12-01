# 14: In-game hint and quick tag

**What to build:** Two in-game helpers:

- **The hint:** a native window that never activates, lets clicks pass through and has no taskbar entry. It says "📸 Saved · Win+Shift+F to tag" (translated) for 3 seconds after a screenshot taken in game. It can be turned off.
- **Quick tag:** while in game, within 60 seconds of a screenshot, the Lakta hotkey opens a small quick-tag box for that screenshot instead of search, with a "search instead" option.

**Blocked by:** 13

**Status:** done (2026-12-01)

- [x] The hint never takes focus or blocks clicks, tested in a borderless game. It doesn't show when turned off.
- [x] The hotkey within 60 seconds of a game screenshot opens quick tag; otherwise it opens search.
- [x] Nothing ever takes focus unless the user pressed the hotkey.

Checked live with a stand-in game (a borderless fullscreen window from another process) on generated images:
- **The hint:** it showed at once in the bottom-right corner, 24px in, with the shortcut as set (Win+Shift+Y in the test). The game kept the focus, a click on the hint reached the game, and the hint was gone about 3 seconds later. With `"gameHint": false` it didn't show.
- **Quick tag:** the hotkey 4 s after the screenshot opened quick tag, in front. "Clutch" + Enter tagged the (not yet OCR'd) screenshot, and Esc gave the focus back to the game.
- **After 60 s:** the hotkey 64 s after the screenshot opened search.
- **Not checked live:** the Arabic, mirrored hint (bottom-left). Lakta follows the Windows display language.
