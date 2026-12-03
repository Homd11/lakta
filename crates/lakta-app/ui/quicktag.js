// Quick tag: the hotkey, pressed in a game within a minute of a screenshot,
// opens this small box for that screenshot instead of search. Each tag is
// saved as it is added; Esc goes back to the game.

import { connect } from "./api.js";
import { applyTheme, el, icon, lockBrowserFeatures } from "./dom.js";
import { loadStrings, t, whenText } from "./i18n.js";

const $ = (id) => document.getElementById(id);
const ui = {
  thumb: $("thumb"),
  title: $("title"),
  from: $("from"),
  tags: $("tags"),
  adding: document.querySelector(".quick-adding"),
  newTag: $("new-tag"),
  offers: $("offers"),
  message: $("message"),
  keys: $("keys"),
  searchInstead: $("search-instead"),
};

let api;
let shot = null;
let suggestions = [];
let busy = false;

const same = (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase();
const hasTag = (tags, tag) => tags.some((existing) => same(existing, tag));

// ---- Drawing ----

function render() {
  ui.title.textContent = t("quick.title");
  if (ui.keys.firstChild) ui.keys.firstChild.hidden = !shot; // nothing to add to
  if (!shot) {
    ui.thumb.removeAttribute("src");
    ui.from.textContent = "";
    ui.tags.replaceChildren();
    ui.offers.replaceChildren();
    ui.adding.hidden = true;
    showMessage(t("quick.gone"));
    return;
  }
  ui.thumb.src = shot.thumb;
  ui.from.textContent = shot.app ? t("quick.from", { app: shot.app, when: whenText(shot.capturedAt) }) : whenText(shot.capturedAt);
  ui.adding.hidden = false;
  ui.tags.replaceChildren(
    ...shot.tags.map((tag) => {
      const remove = el("button", { class: "tag-remove", type: "button", "aria-label": t("tags.remove", { tag }) }, [
        icon(0xe711),
      ]);
      remove.addEventListener("click", () => change(() => api.removeTag([shot.id], tag)));
      return el("span", { class: "tag" }, [el("bdi", { text: tag }), remove]);
    }),
  );
  ui.offers.replaceChildren(
    ...suggestions
      .filter((tag) => !hasTag(shot.tags, tag))
      .slice(0, 5)
      .map((tag) => {
        const offer = el("button", { class: "tag-offer", type: "button", "aria-label": t("tags.addNamed", { tag }) }, [
          icon(0xe710),
          el("bdi", { text: tag }),
        ]);
        offer.addEventListener("click", () => add(tag));
        return offer;
      }),
  );
}

function renderKeys() {
  ui.keys.replaceChildren(
    ...[
      ["Enter", "quick.keys.add"],
      ["Esc", "quick.keys.back"],
    ].map(([key, label]) => el("li", {}, [el("kbd", { text: key }), el("span", { text: t(label) })])),
  );
  ui.searchInstead.replaceChildren(el("kbd", { text: "Ctrl+F" }), el("span", { text: t("quick.keys.search") }));
}

function showMessage(text) {
  ui.message.textContent = text;
}

// ---- Tagging: each change is saved at once ----

async function change(call) {
  if (busy || !shot) return;
  busy = true;
  showMessage("");
  try {
    const changed = await call();
    const mine = changed.find((item) => item.id === shot.id);
    if (mine) shot.tags = mine.tags;
  } catch {
    showMessage(t("quick.saveFailed"));
  } finally {
    busy = false;
  }
  render();
  ui.newTag.focus();
}

function add(text) {
  const tag = text.trim().replace(/\s+/g, " ");
  // While the last change is saving, the tag stays in the field for Enter again.
  if (!tag || busy) return;
  ui.newTag.value = "";
  if (!hasTag(suggestions, tag)) suggestions.unshift(tag);
  if (hasTag(shot.tags, tag)) {
    render();
    return;
  }
  change(() => api.addTag([shot.id], tag));
}

// ---- Keys: Enter adds (or, with nothing typed, closes), Esc closes, Ctrl+F searches ----

function onKeyDown(event) {
  if (event.key === "Escape") {
    event.preventDefault();
    api.closeQuickTag();
  } else if (event.key.toLowerCase() === "f" && event.ctrlKey) {
    event.preventDefault();
    api.searchInstead();
  } else if (event.key === "Enter" && event.target === ui.newTag) {
    event.preventDefault();
    if (ui.newTag.value.trim()) add(ui.newTag.value);
    else api.closeQuickTag();
  }
}

// ---- Start ----

async function load() {
  showMessage("");
  ui.newTag.value = "";
  const found = await api.quickTag();
  shot = found?.shot ?? null;
  suggestions = found?.suggestions ?? [];
  render();
  ui.newTag.focus();
}

async function main() {
  api = await connect();
  const info = await api.init();
  await loadStrings(info.language);
  applyTheme(info.theme);
  if (info.backdrop) document.documentElement.classList.add("acrylic");
  lockBrowserFeatures();
  document.title = t("quick.windowTitle");
  ui.newTag.placeholder = t("tags.add");
  ui.newTag.setAttribute("aria-label", t("tags.add"));
  renderKeys();
  ui.searchInstead.addEventListener("click", () => api.searchInstead());
  document.addEventListener("keydown", onKeyDown);
  // The window is kept and hidden between uses; each hotkey press reloads it.
  api.onQuickTag(load);
  await load();
}

main();
