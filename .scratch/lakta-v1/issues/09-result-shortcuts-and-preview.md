# 09: Result shortcuts and preview

**What to build:** Keyboard actions on search results, plus a preview that highlights where the search word appears in the image (using the OCR word boxes).

**Blocked by:** 08

**Status:** done except the manual paste check (2026-11-30)

- [ ] `Enter` copies the image to the clipboard (as a bitmap and as PNG) and hides the window. Pasting works in Discord and WhatsApp Desktop (manual check).
  - Checked live: the window hides, and both formats read back at full size. Still open: pasting into Discord and WhatsApp, left to the author so nothing lands in a real chat.
- [x] `Ctrl+Shift+C` copies the screenshot's OCR text. Checked live in English and Arabic. It goes by key position, so it works on an Arabic keyboard layout too.
- [x] `Ctrl+Enter` opens the image in the default viewer. Checked live: Photos opened it. A double-click does the same.
- [x] `Alt+Enter` opens Explorer with the file selected. Checked live with a file named `a, b & c.png`.
- [x] The arrow keys move between results, and `Esc` hides the window. Done in ticket 08.
- [x] The preview highlights the boxes of the matched words. Done in ticket 08.
