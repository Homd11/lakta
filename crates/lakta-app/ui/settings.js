// Settings: how Lakta opens, what it reads, games, and the index. Each change
// is saved at once; the few that need a restart say so in a bar on top.

import { connect } from "./api.js";
import { applyTheme, el, icon, lockBrowserFeatures } from "./dom.js";
import { loadStrings, t } from "./i18n.js";

const SECTIONS = [
  ["general", 0xe713],
  ["folders", 0xe8b7],
  ["ocr", 0xf2b7],
  ["games", 0xe7fc],
  ["index", 0xe8f1],
];
const MODIFIERS = ["Win", "Ctrl", "Alt", "Shift"];
const KEYS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`)];

const $ = (id) => document.getElementById(id);
const ui = { nav: $("nav"), restart: $("restart"), pane: $("pane"), main: $("main") };

let api;
let settings;
let section = "general";
/** Messages under a row, by row key, kept across redraws: { text, warn }. */
const notes = {};
/** The shortcut being picked: { mods: Set, key }. */
let draft;
let confirmingClear = false;
/** The folder whose removal is being confirmed, by path. */
let confirmingRemove = null;
let busy = false;

// ---- Saving ----

/** Runs `call` (which resolves to the new settings) and redraws. A failure
 * leaves `failure(error)` under the row `key`. */
async function save(key, call, failure = () => t("settings.failed")) {
  if (busy) return;
  busy = true;
  delete notes[key];
  try {
    settings = await call();
  } catch (error) {
    notes[key] = { text: failure(String(error)), warn: true };
  } finally {
    busy = false;
  }
  render();
}

const set = (key, value) => save(key, () => api.setSetting(key, value));

// ---- Pieces ----

function row(key, label, desc, control, { stacked = false } = {}) {
  const note = notes[key];
  const text = el("div", {}, [
    el("p", { class: "row-label", id: `label-${key}`, text: label }),
    ...(desc ? [el("p", { class: "row-desc", text: desc })] : []),
  ]);
  // A switch also flips from its label, so the target is the whole text.
  if (control?.getAttribute?.("role") === "switch") {
    text.classList.add("row-toggle");
    text.addEventListener("click", () => control.click());
  }
  return el("div", { class: stacked ? "row stacked" : "row" }, [
    text,
    ...(control ? [control] : []),
    el("p", { class: note?.warn ? "row-note warn" : "row-note", role: "status", text: note?.text ?? "" }),
  ]);
}

function toggle(key, on, onChange, disabled = false) {
  const button = el("button", {
    class: "switch",
    type: "button",
    role: "switch",
    disabled,
    "aria-checked": String(on),
    "aria-labelledby": `label-${key}`,
    "data-focus": key,
  });
  button.addEventListener("click", () => onChange(!on));
  return button;
}

function group(title, desc, children) {
  return el("section", { class: "group" }, [
    ...(title ? [el("h2", { class: "group-title", text: title })] : []),
    ...(desc ? [el("p", { class: "group-desc", text: desc })] : []),
    ...children,
  ]);
}

function button(text, onClick, { primary = false, focus, iconCode, extra = "" } = {}) {
  const classes = ["button", primary ? "primary" : "", extra].filter(Boolean).join(" ");
  const node = el("button", { class: classes, type: "button", "data-focus": focus ?? text }, [
    ...(iconCode ? [icon(iconCode)] : []),
    el("span", { text }),
  ]);
  node.addEventListener("click", onClick);
  return node;
}

// ---- General ----

function parseHotkey(label) {
  const parts = label.split("+");
  return { mods: new Set(parts.slice(0, -1)), key: parts.at(-1) };
}

const draftLabel = () => [...MODIFIERS.filter((mod) => draft.mods.has(mod)), draft.key].join("+");

function draftWarning() {
  if (draft.mods.size === 0 || (draft.mods.size === 1 && draft.mods.has("Shift"))) {
    return { text: t("settings.hotkey.noModifier"), warn: true, blocks: true };
  }
  if (!draft.mods.has("Win")) return { text: t("settings.hotkey.noWin"), warn: true };
  return null;
}

function hotkeyRow() {
  const picker = el("div", { class: "hotkey", role: "group", "aria-labelledby": "label-hotkey" });
  for (const mod of MODIFIERS) {
    const cap = el("button", {
      class: "keycap",
      type: "button",
      text: mod,
      "aria-pressed": String(draft.mods.has(mod)),
      "data-focus": `mod-${mod}`,
    });
    cap.addEventListener("click", () => {
      if (draft.mods.has(mod)) draft.mods.delete(mod);
      else draft.mods.add(mod);
      delete notes.hotkey;
      render();
    });
    picker.append(cap, el("span", { class: "plus", "aria-hidden": "true", text: "+" }));
  }
  const select = el("select", { class: "select", "aria-label": t("settings.hotkey.key"), "data-focus": "hotkey-key" });
  for (const key of KEYS) select.append(el("option", { value: key, text: key, selected: key === draft.key }));
  select.addEventListener("change", () => {
    draft.key = select.value;
    delete notes.hotkey;
    render();
  });
  const warning = draftWarning();
  const label = draftLabel();
  const changed = label.toLowerCase() !== settings.hotkey.toLowerCase();
  const apply = button(t("settings.hotkey.apply"), () =>
    save(
      "hotkey",
      async () => {
        const next = await api.setHotkey(label);
        notes.hotkey = { text: t("settings.hotkey.saved", { hotkey: next.hotkey }) };
        return next;
      },
      (reason) => t(reason === "taken" ? "settings.hotkey.taken" : "settings.failed", { hotkey: label }),
    ),
  );
  apply.disabled = !changed || Boolean(warning?.blocks);
  picker.append(select, apply);

  // A warning about the combination being picked comes before older news.
  if (changed && warning) notes.hotkey = warning;
  else if (!notes.hotkey && !settings.hotkeyWorks) {
    notes.hotkey = { text: t("settings.hotkey.notWorking", { hotkey: settings.hotkey }), warn: true };
  } else if (notes.hotkey?.warn && !changed && settings.hotkeyWorks) delete notes.hotkey;
  return row("hotkey", t("settings.hotkey.label"), t("settings.hotkey.desc"), picker, { stacked: true });
}

function generalPane() {
  const language = el("select", { class: "select", "aria-labelledby": "label-language", "data-focus": "language" });
  for (const [value, text] of [
    ["auto", t("settings.language.auto")],
    ["en", "English"],
    ["ar", "العربية"],
  ]) {
    language.append(el("option", { value, text, selected: value === settings.language }));
  }
  language.addEventListener("change", () => set("language", language.value));
  return [
    group(null, null, [hotkeyRow()]),
    group(null, null, [
      row("keepWindowReady", t("settings.ready.label"), t("settings.ready.desc"),
        toggle("keepWindowReady", settings.keepWindowReady, (on) => set("keepWindowReady", on))),
      row("gameHint", t("settings.hint.label"), t("settings.hint.desc"),
        toggle("gameHint", settings.gameHint, (on) => set("gameHint", on))),
      row("startWithWindows", t("settings.autostart.label"), t("settings.autostart.desc"),
        toggle("startWithWindows", settings.startWithWindows, (on) => set("startWithWindows", on))),
      row("language", t("settings.language.label"), t("settings.language.desc"), language),
    ]),
  ];
}

// ---- Folders ----

function folderRow(key, folder, actionText, onAction, fixed) {
  const path = el("div", { class: "row-path", title: folder.path }, [
    el("bdi", { text: folder.path }),
    ...(folder.found ? [] : [el("span", { class: "missing", text: ` ${t("settings.folders.missing")}` })]),
  ]);
  const node = el("div", { class: "row" }, [path]);
  if (!fixed) {
    const action = el("button", { class: "text-button", type: "button", text: actionText, "data-focus": `${key}-${folder.path}` });
    action.addEventListener("click", onAction);
    node.append(action);
  }
  return node;
}

/** Removing a folder deletes the tags on its screenshots for good, so it
 * asks first, like clearing the index. */
function confirmRemoveRow(folder) {
  const text = el("div", {}, [
    el("p", { class: "row-label" }, [el("bdi", { text: folder.path })]),
    el("p", { class: "row-desc", text: t("settings.folders.confirmText") }),
  ]);
  return el("div", { class: "row" }, [
    text,
    el("div", { class: "confirm" }, [
      button(t("settings.folders.confirm"), () => {
        confirmingRemove = null;
        save("folders", () => api.removeFolder(folder.path));
      }, { focus: "remove-confirm" }),
      button(t("settings.folders.cancel"), () => {
        confirmingRemove = null;
        render();
      }, { focus: "remove-cancel" }),
    ]),
  ]);
}

function foldersPane() {
  const fixed = settings.foldersFromEnv;
  const watched = settings.folders.length
    ? settings.folders.map((folder) =>
        folder.path === confirmingRemove
          ? confirmRemoveRow(folder)
          : folderRow("remove", folder, t("settings.folders.remove"), () => {
              confirmingRemove = folder.path;
              render();
              ui.pane.querySelector('[data-focus="remove-cancel"]')?.focus();
            }, fixed))
    : [el("p", { class: "empty-row", text: t("settings.folders.none") })];
  const note = notes.folders ? [el("p", { class: "row-note warn", role: "status", text: notes.folders.text })] : [];
  // Lakta reads the files right in each folder, not the folders inside it, so
  // there's nothing to skip: removing a folder is the way to leave it out.
  return [
    ...(fixed ? [el("p", { class: "empty-row", text: t("settings.folders.fromEnv") })] : []),
    group(t("settings.folders.title"), t("settings.folders.desc"), [
      ...watched,
      ...note,
      ...(fixed ? [] : [button(t("settings.folders.add"), () => save("folders", () => api.addFolder()), { iconCode: 0xe710, extra: "add-button" })]),
    ]),
  ];
}

// ---- Text recognition ----

function ocrPane() {
  const help = group(null, t("settings.ocr.help"), [
    button(t("settings.ocr.open"), () => api.openLanguageSettings(), { iconCode: 0xe8a7 }),
  ]);
  if (settings.ocr.length === 0) {
    return [group(t("settings.ocr.title"), null, [el("p", { class: "empty-row", text: t("settings.ocr.none") })]), help];
  }
  const on = settings.ocr.filter((language) => language.on).map((language) => language.tag);
  const rows = settings.ocr.map((language) => {
    const key = `ocr-${language.tag}`;
    return row(key, language.name, null, toggle(key, language.on, (next) => {
      const tags = next ? [...on, language.tag] : on.filter((tag) => tag !== language.tag);
      if (tags.length === 0) {
        notes[key] = { text: t("settings.ocr.keepOne"), warn: true };
        render();
        return;
      }
      save(key, () => api.setSetting("ocrLanguages", tags));
    }));
  });
  return [group(t("settings.ocr.title"), t("settings.ocr.desc"), rows), help];
}

// ---- Games ----

function gamesPane() {
  const rows = settings.games.map((game) => {
    const choices = el("div", { class: "segmented", role: "radiogroup", "aria-label": game.app || game.exe });
    for (const choice of ["auto", "game", "notGame"]) {
      const option = el("button", {
        type: "button",
        role: "radio",
        "aria-checked": String(game.choice === choice),
        text: t(`settings.games.${choice}`),
        "data-focus": `game-${game.exe}-${choice}`,
      });
      option.addEventListener("click", () => set("gameChoice", { exe: game.exe, choice }));
      choices.append(option);
    }
    const key = `game-${game.exe}`;
    const node = row(key, game.app || game.exe, game.app ? game.exe : null, choices);
    node.querySelector(".row-label").dir = "auto";
    return node;
  });
  return [
    group(null, t("settings.games.desc"), rows.length ? rows : [el("p", { class: "empty-row", text: t("settings.games.empty") })]),
  ];
}

// ---- Index ----

function indexPane() {
  let control;
  if (confirmingClear) {
    control = el("div", { class: "confirm" }, [
      button(t("settings.index.confirm"), () => {
        confirmingClear = false;
        save("clear", async () => {
          try {
            const next = await api.clearIndex();
            notes.clear = { text: t("settings.index.cleared") };
            return next;
          } catch (error) {
            if (String(error) !== "clearing") throw error;
            // Not failed: the indexer clears when it gets to it.
            notes.clear = { text: t("settings.index.stillClearing") };
            return settings;
          }
        });
      }, { focus: "clear-confirm" }),
      button(t("settings.index.cancel"), () => {
        confirmingClear = false;
        render();
      }, { focus: "clear-cancel" }),
    ]);
  } else {
    control = button(t("settings.index.clear"), () => {
      confirmingClear = true;
      render();
      ui.pane.querySelector('[data-focus="clear-cancel"]')?.focus();
    }, { focus: "clear" });
  }
  const clearRow = row(
    "clear",
    t("settings.index.clearLabel"),
    confirmingClear ? t("settings.index.confirmText") : t("settings.index.clearDesc"),
    control,
  );
  return [
    group(null, t("settings.index.count", { n: settings.screenshots }), [clearRow]),
    group(null, t("settings.index.removeOne"), []),
  ];
}

// ---- Drawing ----

const PANES = { general: generalPane, folders: foldersPane, ocr: ocrPane, games: gamesPane, index: indexPane };

function renderNav() {
  ui.nav.replaceChildren(
    ...SECTIONS.map(([id, code]) => {
      const item = el("button", {
        class: "nav-item",
        type: "button",
        role: "tab",
        id: `tab-${id}`,
        "aria-selected": String(id === section),
        "aria-controls": "pane",
        tabIndex: id === section ? 0 : -1,
      }, [icon(code), el("span", { text: t(`settings.nav.${id}`) })]);
      item.addEventListener("click", () => open(id));
      return item;
    }),
  );
}

function renderRestart() {
  ui.restart.hidden = !settings.restartNeeded;
  if (!settings.restartNeeded) return;
  ui.restart.replaceChildren(
    el("span", { text: t("settings.restart.note") }),
    button(t("settings.restart.now"), () => api.restartApp(), { focus: "restart" }),
  );
}

function render() {
  // Redrawing replaces the controls: keep the focus on the same one, or on
  // the shortcut's key once "Use this shortcut" is done (it turns disabled).
  const focused = document.activeElement?.dataset?.focus;
  renderNav();
  renderRestart();
  ui.pane.setAttribute("aria-labelledby", `tab-${section}`);
  ui.pane.replaceChildren(el("h1", { class: "pane-title", text: t(`settings.nav.${section}`) }), ...PANES[section]());
  if (!focused) return;
  const same = ui.main.querySelector(`[data-focus="${CSS.escape(focused)}"]`);
  if (same && !same.disabled) same.focus();
  else if (same) same.closest(".row")?.querySelector("select, button:not(:disabled)")?.focus();
}

function open(id) {
  section = id;
  confirmingClear = false;
  confirmingRemove = null;
  render();
  ui.main.scrollTop = 0;
  $(`tab-${id}`).focus();
}

// Up and down move between the sections, like a list.
function onNavKey(event) {
  const index = SECTIONS.findIndex(([id]) => id === section);
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step) {
    event.preventDefault();
    open(SECTIONS[(index + step + SECTIONS.length) % SECTIONS.length][0]);
  } else if (event.key === "Home" || event.key === "End") {
    event.preventDefault();
    open(SECTIONS[event.key === "Home" ? 0 : SECTIONS.length - 1][0]);
  }
}

// ---- Start ----

async function main() {
  api = await connect();
  const info = await api.init();
  await loadStrings(info.language);
  applyTheme(info.theme);
  lockBrowserFeatures();
  document.title = t("settings.windowTitle");
  settings = await api.getSettings();
  draft = parseHotkey(settings.hotkey);
  const asked = new URLSearchParams(location.search).get("section");
  if (PANES[asked]) section = asked;
  ui.nav.addEventListener("keydown", onNavKey);
  render();
}

main();
