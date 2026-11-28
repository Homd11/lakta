# 14: In-game hint and quick tag

**What to build:** Two in-game helpers:

- **The hint:** a native window that never activates, lets clicks pass through and has no taskbar entry. It says "📸 Saved · Win+Shift+F to tag" (translated) for 3 seconds after a screenshot taken in game. It can be turned off.
- **Quick tag:** while in game, within 60 seconds of a screenshot, the Lakta hotkey opens a small quick-tag box for that screenshot instead of search, with a "search instead" option.

**Blocked by:** 13

**Status:** ready-for-agent

- [ ] The hint never takes focus or blocks clicks, tested in a borderless game. It doesn't show when turned off.
- [ ] The hotkey within 60 seconds of a game screenshot opens quick tag; otherwise it opens search.
- [ ] Nothing ever takes focus unless the user pressed the hotkey.
