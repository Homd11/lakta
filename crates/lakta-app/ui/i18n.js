// UI strings and number/date formatting for the Windows display language.
// Strings live in i18n/<language>.json; English is the fallback.

let strings = {};
let fallback = {};
let locale = "en";
let plurals = new Intl.PluralRules("en");
let numbers = new Intl.NumberFormat("en");

const SUPPORTED = ["en", "ar"];

async function readStrings(language) {
  const response = await fetch(`i18n/${language}.json`);
  return response.json();
}

/** Loads the strings for `tag` (a BCP-47 tag such as `ar-EG`) and sets the page direction. */
export async function loadStrings(tag) {
  const base = tag.split("-")[0].toLowerCase();
  const language = SUPPORTED.includes(base) ? base : "en";
  fallback = await readStrings("en");
  strings = language === "en" ? fallback : await readStrings(language);
  locale = language === base ? tag : "en";
  // Latin digits everywhere: OCR reads them, and people type them.
  plurals = new Intl.PluralRules(locale);
  numbers = new Intl.NumberFormat(locale, { numberingSystem: "latn" });
  document.documentElement.lang = locale;
  document.documentElement.dir = language === "ar" ? "rtl" : "ltr";
}

/** The string for `key`, with `{name}` placeholders filled from `values`. */
export function t(key, values = {}) {
  let text = strings[key] ?? fallback[key] ?? key;
  if (typeof text === "object") {
    text = text[plurals.select(values.n ?? 0)] ?? text.other;
  }
  return text.replace(/\{(\w+)\}/g, (_, name) =>
    name === "n" ? numbers.format(values.n) : String(values[name] ?? ""),
  );
}

export function formatNumber(n) {
  return numbers.format(n);
}

function startOfDay(date) {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

/** How many local days ago `unixSeconds` was (0 is today). */
export function daysAgo(unixSeconds, now = new Date()) {
  const then = new Date(unixSeconds * 1000);
  return Math.round((startOfDay(now) - startOfDay(then)) / 86_400_000);
}

function dateText(date, now) {
  const options = { weekday: "long", day: "numeric", month: "long", numberingSystem: "latn" };
  if (date.getFullYear() !== now.getFullYear()) options.year = "numeric";
  return new Intl.DateTimeFormat(locale, options).format(date);
}

/** The heading for the day of `unixSeconds`: Today, Yesterday, or the date. */
export function dayHeading(unixSeconds, now = new Date()) {
  const days = daysAgo(unixSeconds, now);
  if (days === 0) return t("day.today");
  if (days === 1) return t("day.yesterday");
  return dateText(new Date(unixSeconds * 1000), now);
}

/** A short time for a tile: "2:32 PM" today, "Yesterday", then "28 Nov". */
export function shortWhen(unixSeconds, now = new Date()) {
  const date = new Date(unixSeconds * 1000);
  const days = daysAgo(unixSeconds, now);
  if (days === 0) {
    return new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit", numberingSystem: "latn" }).format(date);
  }
  if (days === 1) return t("day.yesterday");
  const options = { day: "numeric", month: "short", numberingSystem: "latn" };
  if (date.getFullYear() !== now.getFullYear()) options.year = "numeric";
  return new Intl.DateTimeFormat(locale, options).format(date);
}

/** When a screenshot was taken, such as "Today at 2:32 PM". */
export function whenText(unixSeconds, now = new Date()) {
  const date = new Date(unixSeconds * 1000);
  const time = new Intl.DateTimeFormat(locale, {
    hour: "numeric",
    minute: "2-digit",
    numberingSystem: "latn",
  }).format(date);
  const days = daysAgo(unixSeconds, now);
  if (days === 0) return t("when.today", { time });
  if (days === 1) return t("when.yesterday", { time });
  return t("when.date", { date: dateText(date, now), time });
}
