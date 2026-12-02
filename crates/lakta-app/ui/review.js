// The tag review: after a game closes, its screenshots in one window, to tag
// several at once. Nothing is written until Save; Skip changes nothing.

import { connect } from "./api.js";
import { applyTheme, el, icon, lockBrowserFeatures } from "./dom.js";
import { formatNumber, loadStrings, shortWhen, t, whenText } from "./i18n.js";

const $ = (id) => document.getElementById(id);
const ui = {
  title: $("title"),
  summary: $("summary"),
  count: $("selected-count"),
  toggleAll: $("toggle-all"),
  cards: $("cards"),
  tagLabel: $("tag-label"),
  offers: $("offers"),
  newTag: $("new-tag"),
  message: $("message"),
  skip: $("skip"),
  save: $("save"),
};

let api;
let review = null;
/** Each screenshot's tags as they will be saved: id -> tags in order. */
const staged = new Map();
const selected = new Set();
let focused = 0;
let saving = false;

const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();
const hasTag = (tags, tag) => tags.some((existing) => same(existing, tag));

// ---- Drawing ----

function renderHeader() {
  const { session, shots } = review;
  ui.title.textContent = session.app ? t("review.title", { app: session.app }) : t("review.titleNoApp");
  ui.summary.textContent = t("review.summary", { n: shots.length, when: whenText(session.startedAt) });
  ui.count.textContent = t("review.selected", { selected: formatNumber(selected.size), total: formatNumber(shots.length) });
  ui.toggleAll.textContent = selected.size === shots.length ? t("review.selectNone") : t("review.selectAll");
}

function card(shot, index) {
  const tags = staged.get(shot.id);
  const isSelected = selected.has(shot.id);
  const node = el("div", {
    class: "review-card",
    id: `shot-${shot.id}`,
    role: "option",
    "aria-selected": String(isSelected),
    "aria-label": t("tile.label", { name: shot.name, when: whenText(shot.capturedAt) }),
    tabIndex: index === focused ? 0 : -1,
  });
  const picture = el("div", { class: "review-picture" }, [
    el("img", { src: shot.thumb, alt: "", decoding: "async", draggable: false }),
    el("span", { class: "review-check", "aria-hidden": "true" }, [icon(0xe73e)]),
    el("span", { class: "tile-time", "aria-hidden": "true", text: shortWhen(shot.capturedAt) }),
  ]);
  const chips = tags.length
    ? tags.map((tag) => {
        const remove = el("button", { class: "tag-remove", type: "button", "aria-label": t("tags.remove", { tag }) }, [
          icon(0xe711),
        ]);
        remove.addEventListener("click", (event) => {
          event.stopPropagation();
          staged.set(shot.id, staged.get(shot.id).filter((existing) => !same(existing, tag)));
          render();
        });
        return el("span", { class: "tag" }, [el("bdi", { text: tag }), remove]);
      })
    : [];
  node.append(picture, el("div", { class: "review-card-tags" }, chips));
  node.addEventListener("click", () => {
    focused = index;
    toggle(shot.id);
  });
  return node;
}

function renderOffers() {
  const none = selected.size === 0;
  ui.tagLabel.textContent = none ? t("review.noneSelected") : t("review.tagSelected");
  ui.newTag.disabled = none;
  const offers = review.suggestions
    .filter((tag) => [...selected].some((id) => !hasTag(staged.get(id), tag)))
    .slice(0, 6);
  ui.offers.replaceChildren(
    ...(none
      ? []
      : offers.map((tag) => {
          const offer = el("button", { class: "tag-offer", type: "button", "aria-label": t("tags.addNamed", { tag }) }, [
            icon(0xe710),
            el("bdi", { text: tag }),
          ]);
          offer.addEventListener("click", () => addToSelected(tag));
          return offer;
        })),
  );
}

function render() {
  renderHeader();
  ui.cards.replaceChildren(...review.shots.map(card));
  renderOffers();
}

function showMessage(text) {
  ui.message.textContent = text;
}

// ---- Selecting and tagging ----

function toggle(id) {
  if (selected.has(id)) selected.delete(id);
  else selected.add(id);
  render();
  ui.cards.children[focused]?.focus();
}

function selectAll(all) {
  selected.clear();
  if (all) for (const shot of review.shots) selected.add(shot.id);
  render();
}

function addToSelected(text) {
  const tag = text.trim().replace(/\s+/g, " ");
  if (!tag) return;
  for (const id of selected) {
    const tags = staged.get(id);
    if (!hasTag(tags, tag)) tags.push(tag);
  }
  ui.newTag.value = "";
  // Offer it for the rest of this review too.
  if (!hasTag(review.suggestions, tag)) review.suggestions.unshift(tag);
  render();
}

/** The tags to add and remove, grouped by tag so each is one call. */
function changes() {
  const added = new Map();
  const removed = new Map();
  for (const shot of review.shots) {
    const now = staged.get(shot.id);
    for (const tag of now) {
      if (!hasTag(shot.tags, tag)) added.set(tag.toLowerCase(), { tag, ids: [...(added.get(tag.toLowerCase())?.ids ?? []), shot.id] });
    }
    for (const tag of shot.tags) {
      if (!hasTag(now, tag)) removed.set(tag.toLowerCase(), { tag, ids: [...(removed.get(tag.toLowerCase())?.ids ?? []), shot.id] });
    }
  }
  return { added: [...added.values()], removed: [...removed.values()] };
}

async function save() {
  if (saving) return;
  saving = true;
  showMessage("");
  try {
    const { added, removed } = changes();
    for (const { tag, ids } of removed) await api.removeTag(ids, tag);
    for (const { tag, ids } of added) await api.addTag(ids, tag);
    await api.finishReview(review.session.id, true);
  } catch {
    showMessage(t("review.saveFailed"));
  } finally {
    saving = false;
  }
}

async function skip() {
  await api.finishReview(review?.session.id ?? null, false);
}

// ---- Keyboard: arrows move, Space selects, Ctrl+A all, Ctrl+Enter saves, Esc skips ----

function columns() {
  const cards = [...ui.cards.children];
  const top = cards[0]?.offsetTop;
  return Math.max(1, cards.filter((node) => node.offsetTop === top).length);
}

function moveFocus(to) {
  const count = review.shots.length;
  focused = Math.min(count - 1, Math.max(0, to));
  for (const [index, node] of [...ui.cards.children].entries()) node.tabIndex = index === focused ? 0 : -1;
  ui.cards.children[focused].focus();
}

function onKeyDown(event) {
  if (!review) {
    if (event.key === "Escape") skip();
    return;
  }
  if (event.key === "Escape") {
    event.preventDefault();
    skip();
    return;
  }
  if (event.key === "Enter" && event.ctrlKey) {
    event.preventDefault();
    save();
    return;
  }
  if (event.target === ui.newTag) {
    if (event.key === "Enter") {
      event.preventDefault();
      addToSelected(ui.newTag.value);
    }
    return;
  }
  if (event.target instanceof HTMLButtonElement) return; // Enter and Space press it
  const rtl = document.documentElement.dir === "rtl";
  const step = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1, ArrowDown: columns(), ArrowUp: -columns() }[event.key];
  if (step) {
    event.preventDefault();
    moveFocus(focused + step);
  } else if (event.key === " ") {
    event.preventDefault();
    toggle(review.shots[focused].id);
  } else if (event.key.toLowerCase() === "a" && event.ctrlKey) {
    event.preventDefault();
    selectAll(selected.size !== review.shots.length);
  }
}

// ---- Start ----

function renderEmpty() {
  ui.title.textContent = t("review.empty.title");
  ui.summary.textContent = t("review.empty.body");
  ui.count.textContent = "";
  ui.toggleAll.hidden = true;
  document.querySelector(".review-tagging").hidden = true;
  ui.skip.hidden = true;
  ui.save.textContent = t("review.close");
  ui.save.addEventListener("click", skip);
}

async function main() {
  api = await connect();
  const info = await api.init();
  await loadStrings(info.language);
  applyTheme(info.theme);
  lockBrowserFeatures();
  document.title = t("review.windowTitle");
  ui.newTag.placeholder = t("tags.add");
  ui.newTag.setAttribute("aria-label", t("tags.add"));
  ui.cards.setAttribute("aria-label", t("results.label"));
  ui.skip.textContent = t("review.skip");
  ui.save.textContent = t("review.save");
  document.addEventListener("keydown", onKeyDown);

  const params = new URLSearchParams(location.search);
  review = await api.reviewSession(params.has("session") ? Number(params.get("session")) : null);
  if (!review || review.shots.length === 0) {
    review = null;
    renderEmpty();
    return;
  }
  // Every screenshot starts selected: tagging the whole session is the usual case.
  for (const shot of review.shots) {
    staged.set(shot.id, [...shot.tags]);
    selected.add(shot.id);
  }
  ui.toggleAll.addEventListener("click", () => selectAll(selected.size !== review.shots.length));
  ui.skip.addEventListener("click", skip);
  ui.save.addEventListener("click", save);
  render();
  ui.cards.children[0]?.focus();
}

main();
