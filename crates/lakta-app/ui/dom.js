// Small DOM helpers shared by the search and review windows.

/** Makes a `tag` element. `class` and `text` set those; names with a dash,
 * `role` and `dir` become attributes; anything else is set as a property. */
export function el(tag, props = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else if (key.includes("-") || key === "role" || key === "dir") node.setAttribute(key, value);
    else node[key] = value;
  }
  node.append(...children);
  return node;
}

/** A glyph from the Windows icon font (Segoe Fluent Icons). */
export function icon(codepoint) {
  return el("span", { class: "icon", "aria-hidden": "true", text: String.fromCodePoint(codepoint) });
}

export const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

/** Turns off what makes a WebView feel like a web page: the right-click menu,
 * Ctrl+wheel and Ctrl+key zoom, reload, find, print, back and forward. */
export function lockBrowserFeatures() {
  document.addEventListener("contextmenu", (event) => event.preventDefault());
  document.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey) event.preventDefault();
    },
    { passive: false },
  );
  const blocked = new Set(["+", "=", "-", "_", "0", "r", "p", "f", "g", "j", "h", "u", "s", "o", "n", "t", "w"]);
  document.addEventListener("keydown", (event) => {
    const key = event.key.toLowerCase();
    if (event.key === "F5" || event.key === "F3" || event.key === "F7" || event.key === "F12") event.preventDefault();
    else if ((event.ctrlKey || event.metaKey) && blocked.has(key)) event.preventDefault();
    else if (event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) event.preventDefault();
  });
}

/** Follows the Windows light or dark setting, unless `forced`. */
export function applyTheme(forced) {
  const media = matchMedia("(prefers-color-scheme: dark)");
  const apply = () => {
    document.documentElement.dataset.theme = forced ?? (media.matches ? "dark" : "light");
  };
  media.addEventListener("change", apply);
  apply();
}
