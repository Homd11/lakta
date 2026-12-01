// The window's only door to the Rust side. Inside Tauri it calls the app's
// commands; opened in a plain browser (for design work) it uses mock.js.
//
// Contract (the Rust commands return exactly these shapes):
//
//   init()   -> { language: "en-US", keys: ["copy", "close", ...],
//                 notices: ["win10" | "noOcr" | "hotkey"], folders: ["C:\\...", ...] }
//   status() -> { state: "idle" | "reading" | "paused", done, total, error }
//   recent() -> Hit[]            newest first, at most 60, marks: []
//   search(query) -> Hit[]       best match first, at most 200
//   marks(query, ids) -> [{ id, marks }]   word boxes for hits that came back
//                                          with marks: null
//   text(id, query) -> { text, highlights } | null   a screenshot's whole OCR
//                                          text, every match as character ranges
//
//   Hit = { id, path, name, folder, width, height,
//           capturedAt,          Unix seconds
//           thumb,               URL of a small cached copy (the app's protocol)
//           image,               URL of the full image (the app's protocol)
//           app, title,          the app and window title in front when it
//                                was taken, or null (no clue, or private browsing)
//           titleHighlights,     [[start, end], ...] character ranges in title
//           tags,                ["Ace", ...] its tags, as first typed
//           snippet,             the matched line, or null
//           highlights,          [[start, end], ...] character ranges in snippet
//           marks }              [[x, y, w, h], ...] matched word boxes as
//                                fractions (0..1) of the image width and height;
//                                null when not sent yet (fetch with marks())
//
//   addTag(ids, tag), removeTag(ids, tag) -> [{ id, tags }]   each changed
//            screenshot with its tags afterwards. Tags match without regard to
//            case or Arabic spelling variants; the first spelling is kept.
//   tagSuggestions(id) -> ["Ace", ...]   the tags used most with this
//            screenshot's app (or overall, when it has no app), most used first
//
//   reviewSession(id | null) -> { session: { id, app, exe, startedAt, endedAt },
//            shots: Hit[] (with tags, newest last), suggestions: ["Ace", ...] }
//            | null   a game session's screenshots for the tag review window;
//            null asks for the latest session that has screenshots
//   finishReview(id | null, saved) -> marks the session reviewed (when id is
//            given) and closes the review window. The tags themselves are
//            saved with addTag/removeTag first.
//
//   quickTag() -> { shot: Hit (with tags), suggestions: ["Ace", ...] } | null
//            the screenshot the hotkey opened the quick-tag box for (taken in
//            a game in the last minute); null when it has been moved or deleted
//   closeQuickTag() -> hides the quick-tag box and gives the focus back to
//            the window that had it (the game)
//   searchInstead() -> hides the quick-tag box and shows the search window
//
//   copyImage(id), copyText(id), openFile(id), revealFile(id)
//            -> resolve when done; reject with "missing" (the file was moved
//               or deleted), "busy" (another app holds the clipboard) or
//               another message. They act on indexed screenshots only.
//
//   Events: "status" (payload: status()), "shown" (the window was shown again),
//           "quick-tag" (the quick-tag box was shown again: read quickTag()).

function tauriApi(tauri) {
  const { invoke } = tauri.core;
  const { listen } = tauri.event;

  return {
    init: () => invoke("init"),
    status: () => invoke("status"),
    recent: () => invoke("recent"),
    search: (query) => invoke("search", { query }),
    marks: (query, ids) => invoke("marks", { query, ids }),
    text: (id, query) => invoke("text", { id, query }),
    addTag: (ids, tag) => invoke("add_tag", { ids, tag }),
    removeTag: (ids, tag) => invoke("remove_tag", { ids, tag }),
    tagSuggestions: (id) => invoke("tag_suggestions", { id }),
    reviewSession: (id) => invoke("review_session", { id }),
    finishReview: (id, saved) => invoke("finish_review", { id, saved }),
    quickTag: () => invoke("quick_tag"),
    closeQuickTag: () => invoke("close_quick_tag"),
    searchInstead: () => invoke("search_instead"),
    copyImage: (id) => invoke("copy_image", { id }),
    copyText: (id) => invoke("copy_text", { id }),
    openFile: (id) => invoke("open_file", { id }),
    revealFile: (id) => invoke("reveal_file", { id }),
    resume: () => invoke("resume_indexing"),
    dismissNotice: (id) => invoke("dismiss_notice", { id }),
    openLanguageSettings: () => invoke("open_language_settings"),
    hide: () => invoke("hide_window"),
    onStatus: (callback) => listen("status", (event) => callback(event.payload)),
    onShown: (callback) => listen("shown", () => callback()),
    onQuickTag: (callback) => listen("quick-tag", () => callback()),
  };
}

export async function connect() {
  if (window.__TAURI__) return tauriApi(window.__TAURI__);
  const { createMock } = await import("./mock.js");
  return createMock(new URLSearchParams(location.search));
}
