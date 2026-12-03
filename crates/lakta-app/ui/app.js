// The search window: type a word, see the screenshots that contain it.

import { connect } from "./api.js";
import { applyTheme, clamp, el, icon, lockBrowserFeatures } from "./dom.js";
import { loadStrings, t, formatNumber, dayHeading, daysAgo, whenText, shortWhen } from "./i18n.js";

const ROW_HEIGHT = 100;
const GAP = 10; // matches .row gap in styles.css
// Tiles keep the screenshot's shape between these aspect ratios. A wider
// image sits whole on the card; a taller one (a scrolling screenshot) is
// cropped around the matched word.
const MIN_ASPECT = 0.6;
const MAX_ASPECT = 2.0;
const MAX_RESULTS = 200;
const PREVIEW_MAX_HEIGHT = 260;
const FIRST_BATCH = 30; // tiles drawn before the first paint
const TYPING_PAUSE_MS = 60;

const $ = (id) => document.getElementById(id);
const ui = {
  query: $("query"),
  status: $("status"),
  progress: $("progress"),
  body: $("body"),
  well: $("well"),
  notices: $("notices"),
  results: $("results"),
  empty: $("empty"),
  preview: $("preview"),
  count: $("count"),
  keys: $("keys"),
  announce: $("announce"),
};

let api;
let info;
let status = { state: "idle", done: 0, total: 0, error: null };
let hits = [];
let mode = "recent";
let shownQuery = "";
let selected = -1;
let inResults = false;
let tiles = [];
let searchSeq = 0;
let renderSeq = 0;
let typingTimer;
let searchFailed = false;
let announceTimer;
let layoutWidth = 0;


// ---- Layout ----

const tileAspect = (hit) => clamp(hit.width / hit.height, MIN_ASPECT, MAX_ASPECT);

/** The height that makes `row` exactly fill `width`. */
function fillHeight(row, width) {
  const aspects = row.reduce((sum, item) => sum + item.aspect, 0);
  return (width - GAP * (row.length - 1)) / aspects;
}

/**
 * Splits `items` into justified rows that each fill `width`, choosing the
 * row breaks that keep every row closest to the target height overall. The
 * last row may stay short instead of growing to fill the width.
 */
function justify(items, width) {
  const list = items.map((item) => ({ ...item, aspect: tileAspect(item.hit) }));
  const count = list.length;
  const cost = new Array(count + 1).fill(Infinity);
  const start = new Array(count + 1).fill(0);
  cost[0] = 0;
  for (let end = 1; end <= count; end += 1) {
    let aspects = 0;
    for (let first = end - 1; first >= 0; first -= 1) {
      aspects += list[first].aspect;
      const height = (width - GAP * (end - first - 1)) / aspects;
      if (height < ROW_HEIGHT / 2 && end - first > 1) break; // more only shrinks it
      const last = end === count && height > ROW_HEIGHT;
      const total = cost[first] + (last ? 0 : (height - ROW_HEIGHT) ** 2);
      if (total < cost[end]) {
        cost[end] = total;
        start[end] = first;
      }
    }
  }
  const rows = [];
  for (let end = count; end > 0; end = start[end]) {
    const row = list.slice(start[end], end);
    const height = fillHeight(row, width);
    rows.unshift({ height: end === count ? Math.min(ROW_HEIGHT, height) : height, items: row });
  }
  return rows;
}

/** Where a cropped image centres: the first matched word, else its top (tall) or middle. */
function focusPoint(hit) {
  const first = hit.marks?.[0];
  if (first) {
    const [x, y, w, h] = first;
    return { x: x + w / 2, y: y + h / 2 };
  }
  return { x: 0.5, y: hit.height > hit.width ? 0 : 0.5 };
}

/**
 * The image in a `boxWidth` x `boxHeight` box with every matched word
 * marked. Ordinary screenshots show whole (never cut at the sides); only
 * tall scrolling ones fill the box, cropped around the matched word or their
 * top. Marks use the same scale and offset as the image, so they stay on
 * target.
 */
function shot(hit, boxWidth, boxHeight, source, loading = "lazy") {
  const tall = hit.width / hit.height < MIN_ASPECT;
  const fill = tall ? Math.max : Math.min;
  const scale = fill(boxWidth / hit.width, boxHeight / hit.height);
  const width = hit.width * scale;
  const height = hit.height * scale;
  const focus = focusPoint(hit);
  // Centred when the image is smaller than the box; around the focus when larger.
  const left = width <= boxWidth ? (boxWidth - width) / 2 : clamp(boxWidth / 2 - focus.x * width, boxWidth - width, 0);
  const top = height <= boxHeight ? (boxHeight - height) / 2 : clamp(boxHeight / 2 - focus.y * height, boxHeight - height, 0);

  const node = el("div", { class: "shot" });
  const img = el("img", { alt: "", decoding: "async", loading, draggable: false, src: source });
  Object.assign(img.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
  node.append(img);
  for (const [x, y, w, h] of hit.marks ?? []) {
    // A highlighter stroke runs a little past the word on every side.
    const wordHeight = h * height;
    const markHeight = Math.max(3, wordHeight * 1.3);
    const reach = wordHeight * 0.2;
    const mark = el("span", { class: "mark" });
    Object.assign(mark.style, {
      left: `${left + x * width - reach}px`,
      top: `${top + (y + h / 2) * height - markHeight / 2}px`,
      width: `${w * width + reach * 2}px`,
      height: `${markHeight}px`,
    });
    node.append(mark);
  }
  return { node, img };
}

function tile(hit, index, width, height, row) {
  const node = el("div", {
    class: "tile",
    id: `hit-${index}`,
    role: "option",
    "aria-selected": "false",
    "aria-label": hit.app
      ? t("tile.labelApp", { name: hit.name, app: hit.app, when: whenText(hit.capturedAt) })
      : t("tile.label", { name: hit.name, when: whenText(hit.capturedAt) }),
  });
  node.dataset.index = index;
  node.style.width = `${width}px`;
  node.style.height = `${height}px`;
  const { node: image, img } = shot(hit, width, height, hit.thumb);
  img.addEventListener("error", () => {
    node.classList.add("missing");
    node.append(el("span", { class: "missing-name", dir: "auto", text: hit.name }));
  });
  // The time shows on hover; the end of the tile stays free for the app badge.
  node.append(image, el("span", { class: "tile-time", "aria-hidden": "true", text: shortWhen(hit.capturedAt) }));
  // The app that was in front when it was taken, in the corner kept for it.
  if (hit.app) node.append(el("span", { class: "tile-app", "aria-hidden": "true", dir: "auto", text: hit.app }));
  node.addEventListener("mousedown", (event) => {
    event.preventDefault(); // keep the caret in the search box
    inResults = true;
    select(index);
  });
  node.addEventListener("dblclick", () => perform("open"));
  tiles[index] = { node, row, width, height };
  if (hit.marks === null) marksObserver.observe(node);
  return node;
}

function groups() {
  if (mode !== "recent") return [{ heading: null, items: hits.map((hit, index) => ({ hit, index })) }];
  const result = [];
  hits.forEach((hit, index) => {
    const day = daysAgo(hit.capturedAt);
    const last = result.at(-1);
    if (last?.day === day) last.items.push({ hit, index });
    else result.push({ day, heading: dayHeading(hit.capturedAt), items: [{ hit, index }] });
  });
  return result;
}

function renderResults() {
  const seq = ++renderSeq;
  tiles = [];
  marksObserver.disconnect();
  ui.results.replaceChildren();
  ui.results.setAttribute("aria-label", t("results.label"));
  const width = ui.results.clientWidth;
  layoutWidth = width;
  if (!hits.length || width === 0) return;

  // Build every row, but attach only the first batch before the first paint.
  const pieces = [];
  let row = 0;
  groups().forEach((group, number) => {
    const container = group.heading
      ? el("div", { class: "group", role: "group", "aria-labelledby": `day-${number}` })
      : null;
    if (container) container.append(el("h2", { class: "day", id: `day-${number}`, text: group.heading }));
    for (const line of justify(group.items, width)) {
      const rowNode = el("div", { class: "row", role: "presentation" });
      for (const item of line.items) {
        rowNode.append(tile(item.hit, item.index, item.aspect * line.height, line.height, row));
      }
      pieces.push({ parent: container ?? ui.results, node: rowNode, count: line.items.length });
      row += 1;
    }
    if (container) ui.results.append(container); // headings first; rows follow
  });
  let drawn = 0;
  let next = 0;
  while (next < pieces.length && drawn < FIRST_BATCH) {
    pieces[next].parent.append(pieces[next].node);
    drawn += pieces[next].count;
    next += 1;
  }
  requestAnimationFrame(() => {
    if (seq !== renderSeq) return;
    for (const piece of pieces.slice(next)) piece.parent.append(piece.node);
  });
  markSelected();
}

// ---- Matched words for results further down ----

// Search returns word boxes for the top results only; the rest are fetched
// as their tiles come near the visible area.
const wanted = new Set();
let wantedTimer;
const marksObserver = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      wanted.add(Number(entry.target.dataset.index));
      marksObserver.unobserve(entry.target);
    }
    clearTimeout(wantedTimer);
    wantedTimer = setTimeout(fetchMarks, 30);
  },
  { root: ui.well, rootMargin: "400px 0px" },
);

async function fetchMarks() {
  const seq = searchSeq;
  const indexes = [...wanted];
  wanted.clear();
  if (!indexes.length) return;
  const found = await api.marks(shownQuery, indexes.map((index) => hits[index].id));
  if (seq !== searchSeq) return;
  const byId = new Map(found.map((item) => [item.id, item.marks]));
  for (const index of indexes) {
    const hit = hits[index];
    hit.marks = byId.get(hit.id) ?? [];
    const placed = tiles[index];
    if (!placed) continue;
    placed.node.querySelector(".shot").replaceWith(shot(hit, placed.width, placed.height, hit.thumb).node);
    if (index === selected) renderPreview();
  }
}

// ---- Selection and keyboard ----

function markSelected() {
  for (const [index, placed] of tiles.entries()) {
    placed?.node.setAttribute("aria-selected", String(index === selected));
  }
  if (selected >= 0 && tiles[selected]) {
    ui.query.setAttribute("aria-activedescendant", tiles[selected].node.id);
  } else {
    ui.query.removeAttribute("aria-activedescendant");
  }
}

function select(index) {
  if (index < 0 || index >= hits.length) return;
  selected = index;
  markSelected();
  tiles[index]?.node.scrollIntoView({ block: "nearest" });
  renderPreview();
}

function centerX(node) {
  const box = node.getBoundingClientRect();
  return box.left + box.width / 2;
}

/** Moves to the tile in the next row up or down nearest the same spot. */
function moveRows(direction) {
  const current = tiles[selected];
  if (!current) return;
  const target = current.row + direction;
  const candidates = tiles
    .map((placed, index) => ({ ...placed, index }))
    .filter((placed) => placed.row === target);
  if (!candidates.length) {
    if (direction < 0) inResults = false; // back to the text
    return;
  }
  const x = centerX(current.node);
  const nearest = candidates.reduce((best, placed) =>
    Math.abs(centerX(placed.node) - x) < Math.abs(centerX(best.node) - x) ? placed : best,
  );
  select(nearest.index);
}

// ---- Actions on the selected result ----

/** The action a key press asks for, or null. `code` keeps Ctrl+Shift+C
 * working whatever the keyboard layout (an Arabic layout types ؤ there). */
function actionFor(event) {
  if (event.isComposing) return null;
  const mods = `${event.ctrlKey ? "c" : ""}${event.shiftKey ? "s" : ""}${event.altKey ? "a" : ""}`;
  if (event.key === "Enter") return { "": "copy", c: "open", a: "reveal" }[mods] ?? null;
  // Some input tools send no key position; fall back to the letter then.
  const isC = event.code === "KeyC" || (!event.code && event.key.toLowerCase() === "c");
  if (isC && mods === "cs") return "copyText";
  return null;
}

const ACTIONS = {
  copy: (id) => api.copyImage(id),
  copyText: (id) => api.copyText(id),
  open: (id) => api.openFile(id),
  reveal: (id) => api.revealFile(id),
};

let busy = false;
let messageTimer;

/** Runs `action` on the selected result. The window hides once it worked,
 * since the next step happens elsewhere; if it failed, it stays and the
 * footer says why. */
async function perform(action) {
  const hit = hits[selected];
  if (!hit || busy) return;
  busy = true;
  try {
    await ACTIONS[action](hit.id);
    api.hide();
  } catch (error) {
    showMessage(failureText(action, String(error)));
  } finally {
    busy = false;
  }
}

/** `reason` is the command's error code: "missing", "busy", "notRead" (a
 * screenshot taken in a game, read after it) or anything else. */
function failureText(action, reason) {
  if (reason === "busy") return t("failed.busy");
  if (reason === "notRead") return t("failed.copyText.notRead");
  if (reason === "missing" && action !== "copyText") {
    return t(`failed.${action === "copy" ? "copy" : action}.missing`);
  }
  return t("failed.other");
}

/** Shows `text` where the result count is, for 4 seconds. */
function showMessage(text) {
  clearTimeout(messageTimer);
  ui.count.textContent = text;
  ui.count.classList.add("message");
  ui.announce.textContent = text;
  messageTimer = setTimeout(() => {
    ui.count.classList.remove("message");
    renderCount();
  }, 4000);
}

function onKeyDown(event) {
  // Keys typed into the tag field are its own (see tagKeyDown), and Enter or
  // Space on a focused button (a tag's remove button) presses that button.
  if (event.target instanceof Element && event.target.closest(".tag-field")) return;
  if (event.target instanceof HTMLButtonElement && (event.key === "Enter" || event.key === " ")) return;
  // Ctrl+T: tag the selected screenshot.
  if (event.ctrlKey && !event.shiftKey && !event.altKey && event.code === "KeyT") {
    event.preventDefault();
    ui.preview.querySelector(".tag-field")?.focus();
    return;
  }
  // A click on a button or on the preview's text moves focus off the box;
  // typing brings it back, so the character lands in the query.
  const typing = event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey;
  if (typing && document.activeElement !== ui.query) ui.query.focus();
  if (event.key === "Escape") {
    event.preventDefault();
    api.hide();
    return;
  }
  const action = actionFor(event);
  if (action) {
    event.preventDefault();
    perform(action);
    return;
  }
  if (!hits.length || event.altKey || event.ctrlKey || event.metaKey) return;
  const rtl = document.documentElement.dir === "rtl";
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  const back = rtl ? "ArrowRight" : "ArrowLeft";
  switch (event.key) {
    case "ArrowDown":
      event.preventDefault();
      if (inResults) moveRows(1);
      inResults = true;
      break;
    case "ArrowUp":
      event.preventDefault();
      if (inResults) moveRows(-1);
      break;
    case forward:
    case back:
      if (!inResults) return; // the arrows move the text cursor
      event.preventDefault();
      select(selected + (event.key === forward ? 1 : -1));
      break;
    default:
  }
}

// ---- Preview ----

/** Fills `node` with `text`, the character ranges in `highlights` marked. */
function fillHighlighted(node, text, highlights) {
  const chars = Array.from(text);
  let at = 0;
  for (const [start, end] of highlights ?? []) {
    if (start > at) node.append(chars.slice(at, start).join(""));
    node.append(el("mark", { text: chars.slice(start, end).join("") }));
    at = end;
  }
  if (at < chars.length) node.append(chars.slice(at).join(""));
}

/** The last folder of a path: "Screenshots" for C:\Users\…\Screenshots. */
function shortFolder(path) {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

let textSeq = 0;

/** Loads the selected screenshot's whole OCR text into `node`, opened at the first match. */
async function loadText(hit, node) {
  const seq = ++textSeq;
  const found = await api.text(hit.id, shownQuery);
  if (seq !== textSeq) return; // another screenshot was selected meanwhile
  const text = found?.text.trim() ? found.text : "";
  if (!text) {
    node.classList.add("empty-text");
    node.textContent = t("preview.noText");
    return;
  }
  fillHighlighted(node, text, found.highlights);
  const first = node.querySelector("mark");
  if (first) node.scrollTop = Math.max(0, first.offsetTop - node.offsetTop - node.clientHeight / 3);
}

function renderPreview() {
  const hit = hits[selected];
  ui.body.classList.toggle("no-preview", !hit);
  if (!hit) {
    ui.preview.replaceChildren();
    return;
  }
  const available = ui.preview.clientWidth - 32;
  if (available <= 0) return; // folded away in a narrow window
  // Wide images show whole; tall ones are cropped around the match.
  const aspect = Math.max(hit.width / hit.height, MIN_ASPECT);
  let width = available;
  let height = width / aspect;
  if (height > PREVIEW_MAX_HEIGHT) {
    height = PREVIEW_MAX_HEIGHT;
    width = height * aspect;
  }
  const frame = el("div", { class: "preview-frame" });
  frame.style.width = `${width}px`;
  frame.style.height = `${height}px`;
  const { node: image, img } = shot(hit, width, height, hit.image, "eager");
  img.addEventListener("error", () => {
    frame.replaceChildren(el("p", { class: "missing-name", text: t("preview.missing") }));
  });
  frame.append(image);

  // The app and window title in front when it was taken: the title is
  // marked like the text when the search matched it.
  // What tells screenshots apart leads: the window's title (marked where the
  // search matched it), then the app and when. The file name, mostly a
  // timestamp, comes last. A title that only repeats the app shows once.
  // <bdi> keeps each piece's own direction while the line aligns with the window.
  const title = hit.title && hit.title !== hit.app ? hit.title : null;
  const heading = el("bdi");
  if (title) fillHighlighted(heading, title, hit.titleHighlights);
  else heading.textContent = hit.app ?? hit.name;
  const when = whenText(hit.capturedAt);
  const meta = el("div", { class: "meta" }, [
    el("p", { class: "lead", title: title ?? hit.app ?? hit.name }, [heading]),
    el("p", { class: "when" }, [el("bdi", { text: title && hit.app ? t("preview.source", { app: hit.app, when }) : when })]),
    // The full path is in the tooltip.
    el("p", { class: "folder", title: hit.path }, [
      el("bdi", { text: title || hit.app ? t("preview.fileIn", { name: hit.name, folder: shortFolder(hit.folder) }) : shortFolder(hit.folder) }),
    ]),
  ]);
  const text = el("p", { class: "ocr-text", dir: "auto" });
  ui.preview.replaceChildren(frame, meta, tagsNode(hit), text, removeNode(hit));
  loadText(hit, text);
}

// ---- Removing one screenshot from search (the file stays) ----

let removeArmed = null;
let removeTimer;

/** "Remove from search": the first click asks, a second within 4 s removes. */
function removeNode(hit) {
  const node = el("button", {
    class: "text-button remove-shot",
    type: "button",
    text: t(removeArmed === hit.id ? "preview.removeConfirm" : "preview.remove"),
  });
  node.addEventListener("click", () => removeShot(hit, node));
  return node;
}

async function removeShot(hit, node) {
  clearTimeout(removeTimer);
  if (removeArmed !== hit.id) {
    removeArmed = hit.id;
    node.textContent = t("preview.removeConfirm");
    removeTimer = setTimeout(() => {
      removeArmed = null;
      node.textContent = t("preview.remove");
    }, 4000);
    return;
  }
  removeArmed = null;
  try {
    await api.removeFromSearch(hit.id);
  } catch {
    showMessage(t("failed.remove"));
    node.textContent = t("preview.remove");
    return;
  }
  const index = hits.indexOf(hit);
  if (index >= 0) hits.splice(index, 1);
  selected = Math.min(selected, hits.length - 1);
  renderResults();
  renderEmpty();
  renderPreview();
  renderCount();
  showMessage(t("preview.removed"));
}

// ---- Tags ----

/** Whether the current search matched `tag` (a rough check, for marking it). */
function tagMatches(tag) {
  const terms = shownQuery.toLowerCase().split(/\s+/).filter((term) => term.length > 1);
  return mode === "search" && terms.some((term) => tag.toLowerCase().includes(term));
}

/** The selected screenshot's tags: each removable, then a field to add one. */
function tagsNode(hit) {
  const box = el("div", { class: "tags", role: "group", "aria-label": t("tags.label") });
  for (const tag of hit.tags ?? []) {
    const remove = el("button", { class: "tag-remove", type: "button", "aria-label": t("tags.remove", { tag }) }, [
      icon(0xe711),
    ]);
    remove.addEventListener("click", () => changeTag(hit, tag, "remove"));
    box.append(el("span", { class: tagMatches(tag) ? "tag matched" : "tag" }, [el("bdi", { text: tag }), remove]));
  }
  const field = el("input", {
    class: "tag-field",
    type: "text",
    dir: "auto",
    maxLength: 40,
    spellcheck: false,
    autocomplete: "off",
    placeholder: t("tags.add"),
    "aria-label": t("tags.add"),
  });
  const suggestions = el("div", { class: "tag-suggestions", role: "group", "aria-label": t("tags.suggested") });
  suggestions.hidden = true;
  field.addEventListener("keydown", (event) => tagKeyDown(event, hit, field));
  field.addEventListener("focus", () => showSuggestions(hit, field, suggestions));
  field.addEventListener("input", () => showSuggestions(hit, field, suggestions));
  field.addEventListener("blur", () => {
    suggestions.hidden = true;
  });
  box.append(field, suggestions);
  return box;
}

function tagKeyDown(event, hit, field) {
  if (event.key === "Enter") {
    event.preventDefault();
    changeTag(hit, field.value, "add");
  } else if (event.key === "Escape") {
    event.preventDefault();
    ui.query.focus();
  }
}

let suggestionCache = new Map();

/** Tags used most with this screenshot's app, not on it yet, matching what's typed. */
async function showSuggestions(hit, field, box) {
  if (!suggestionCache.has(hit.id)) suggestionCache.set(hit.id, await api.tagSuggestions(hit.id));
  if (document.activeElement !== field) return;
  const typed = field.value.trim().toLowerCase();
  const have = new Set((hit.tags ?? []).map((tag) => tag.toLowerCase()));
  const offers = suggestionCache
    .get(hit.id)
    .filter((tag) => !have.has(tag.toLowerCase()) && tag.toLowerCase().startsWith(typed))
    .slice(0, 6);
  box.replaceChildren(
    ...offers.map((tag) => {
      const offer = el("button", { class: "tag-offer", type: "button", "aria-label": t("tags.addNamed", { tag }) }, [
        icon(0xe710),
        el("bdi", { text: tag }),
      ]);
      // mousedown, so the field keeps focus and the list stays open.
      offer.addEventListener("mousedown", (event) => {
        event.preventDefault();
        changeTag(hit, tag, "add");
      });
      return offer;
    }),
  );
  box.hidden = offers.length === 0;
}

/** Adds or removes `tag` on `hit`, then redraws its tags with the field focused again. */
async function changeTag(hit, tag, how) {
  const name = tag.trim().replace(/\s+/g, " ");
  if (!name) return;
  const had = (hit.tags ?? []).some((existing) => existing.toLowerCase() === name.toLowerCase());
  if (how === "add" && had) {
    ui.preview.querySelector(".tag-field").value = "";
    return;
  }
  try {
    const changed = how === "add" ? await api.addTag([hit.id], name) : await api.removeTag([hit.id], name);
    for (const { id, tags } of changed) {
      for (const each of hits) if (each.id === id) each.tags = tags;
    }
    suggestionCache.clear();
  } catch {
    showMessage(t("failed.other"));
    return;
  }
  if (hits[selected] !== hit) return;
  const fresh = tagsNode(hit);
  ui.preview.querySelector(".tags").replaceWith(fresh);
  fresh.querySelector(".tag-field").focus();
}

// ---- Status, count, notices, empty states ----

function renderStatus() {
  const { state, done, total } = status;
  ui.status.replaceChildren();
  ui.progress.hidden = state === "idle";
  ui.progress.classList.toggle("paused", state === "paused" || state === "game");
  if (state === "idle") return;
  const values = { done: formatNumber(done), total: formatNumber(total) };
  const text = { paused: "status.paused", game: "status.game" }[state] ?? "status.reading";
  ui.status.append(el("span", { text: t(text, values) }));
  if (state === "paused") {
    const resume = el("button", { class: "text-button", type: "button", text: t("status.resume") });
    resume.addEventListener("click", () => {
      api.resume();
      ui.query.focus();
    });
    ui.status.append(resume);
  }
  ui.progress.firstElementChild.style.width = `${total ? (done / total) * 100 : 0}%`;
}

function countText() {
  if (mode === "recent") return t("count.recent");
  if (hits.length >= MAX_RESULTS) return t("count.capped", { n: hits.length });
  return t("count.matches", { n: hits.length });
}

function renderCount() {
  if (ui.count.classList.contains("message")) return; // a failure message is showing
  ui.count.textContent = hits.length ? countText() : "";
  clearTimeout(announceTimer);
  announceTimer = setTimeout(() => {
    ui.announce.textContent = hits.length ? countText() : ui.empty.textContent;
  }, 500);
}

function renderEmpty() {
  const empty = !hits.length;
  ui.empty.hidden = !empty;
  if (!empty) return;
  const parts = [];
  if (searchFailed) {
    parts.push(el("p", { class: "empty-title", text: t("empty.failed.title") }));
    parts.push(el("p", { class: "empty-body", text: t("empty.failed.body") }));
  } else if (mode === "search") {
    parts.push(el("p", { class: "empty-title", dir: "auto", text: t("empty.noMatch.title", { query: shownQuery }) }));
    parts.push(el("p", { class: "empty-body", text: t("empty.noMatch.body") }));
    if (status.state !== "idle") parts.push(el("p", { class: "empty-body", text: t("empty.noMatch.reading") }));
  } else if (status.state !== "idle") {
    parts.push(el("p", { class: "empty-title", text: t("empty.first.title") }));
    parts.push(el("p", { class: "empty-body", text: t("empty.first.body") }));
  } else {
    parts.push(el("p", { class: "empty-title", text: t("empty.none.title") }));
    parts.push(el("p", { class: "empty-body", text: t("empty.none.body") }));
    parts.push(el("ul", { class: "folders" }, info.folders.map((folder) => el("li", {}, [el("bdi", { text: folder })]))));
  }
  ui.empty.replaceChildren(...parts);
}

const NOTICES = {
  win10: { icon: 0xe946, action: "notice.win10.action", run: () => api.dismissNotice("win10"), dismiss: true },
  noOcr: { icon: 0xe7ba, action: "notice.noOcr.action", run: () => api.openLanguageSettings() },
  hotkey: { icon: 0xe7ba },
  error: { icon: 0xe783 },
  settings: { icon: 0xe7ba },
};

function notice(id) {
  const spec = NOTICES[id];
  const node = el("div", { class: "notice", role: "status" }, [
    icon(spec.icon),
    el("p", { class: "notice-title", text: t(`notice.${id}.title`) }),
    el("p", { class: "notice-body", text: t(`notice.${id}.body`) }),
  ]);
  if (spec.action) {
    const button = el("button", { class: "button", type: "button", text: t(spec.action) });
    button.addEventListener("click", () => {
      spec.run();
      if (spec.dismiss) node.remove();
      ui.query.focus();
    });
    node.append(button);
  }
  return node;
}

function renderNotices() {
  const ids = [...info.notices];
  if (status.error) ids.push("error");
  ui.notices.replaceChildren(...ids.map(notice));
}

/** The footer's keys. `info.keys` lists the ones that work; the rest arrive
 * with the next update, so they show faded, with a tooltip saying so. */
function renderKeys() {
  const footer = [
    ["copy", "Enter"],
    ["copyText", "Ctrl+Shift+C"],
    ["open", "Ctrl+Enter"],
    ["reveal", "Alt+Enter"],
    ["close", "Esc"],
  ];
  ui.keys.replaceChildren(
    ...footer.map(([key, keys]) => {
      const works = info.keys.includes(key);
      const item = el("li", { "data-key": key, class: works ? "" : "soon" }, [
        el("kbd", { text: keys }),
        el("span", { text: t(`keys.${key}`) }),
      ]);
      if (!works) item.title = t("keys.soon");
      return item;
    }),
  );
}

// ---- Searching ----

async function fetchHits(text) {
  const ask = () => (text ? api.search(text) : api.recent());
  try {
    return await ask();
  } catch {
    // Usually the index was busy for a moment; one retry is enough.
    await new Promise((resolve) => setTimeout(resolve, 150));
    return ask();
  }
}

async function run() {
  const seq = ++searchSeq;
  const text = ui.query.value.trim();
  let result;
  let failed = false;
  try {
    result = await fetchHits(text);
  } catch {
    result = [];
    failed = true;
  }
  if (seq !== searchSeq) return; // a newer search already started
  searchFailed = failed;
  hits = result;
  mode = text ? "search" : "recent";
  shownQuery = text;
  selected = hits.length ? 0 : -1;
  inResults = false;
  ui.well.scrollTop = 0;
  renderResults();
  renderEmpty();
  renderPreview();
  renderCount();
}

function onInput() {
  clearTimeout(typingTimer);
  typingTimer = setTimeout(run, TYPING_PAUSE_MS);
}


async function main() {
  api = await connect();
  info = await api.init();
  await loadStrings(info.language);
  applyTheme(info.theme);
  if (info.backdrop) document.documentElement.classList.add("acrylic");
  lockBrowserFeatures();

  ui.query.placeholder = t("search.placeholder");
  ui.query.setAttribute("aria-label", t("search.label"));
  renderKeys();

  status = await api.status();
  renderStatus();
  renderNotices();
  api.onStatus((next) => {
    const errorChanged = Boolean(next.error) !== Boolean(status.error);
    status = next;
    renderStatus();
    if (errorChanged) renderNotices();
    if (!hits.length) renderEmpty();
  });
  api.onShown(() => {
    ui.query.focus();
    ui.query.select();
    run(); // recent screenshots may have changed while hidden
  });

  ui.query.addEventListener("input", onInput);
  document.addEventListener("keydown", onKeyDown);
  new ResizeObserver(() => {
    if (ui.results.clientWidth !== layoutWidth) {
      renderResults();
      renderPreview();
    }
  }).observe(ui.results);

  if (info.query) ui.query.value = info.query;
  await run();
  ui.query.focus();
}

main();
