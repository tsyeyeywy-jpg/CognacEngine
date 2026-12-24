// Cognac Launcher: the texts of the interface in its language.
//
// The code is written with the English text; i18n/<lang>.js gives the wording of another language, keyed by it:
//   t("text")          the text in the interface's language
//   t("text", n)       the n-th other wording of the same English text (catalog key "text\u0004n")
//   t`a ${x} b`        a template: the key is "a {0} b", the values go into the translation's {0}, {1}…
//   t(n)`a ${x} b`     the same, n-th other wording
//   pl("file|files")   the three forms (one, few, many) of a counted word, for plural(count, one, few, many)
//                      (catalog key "\u0001file|files")
// English is the default. The language chosen in Settings is kept in localStorage ("cognac.lang") and in the
// launcher's own settings; changing it reloads the page, so every text is made again in the new language. A text the
// catalog lacks is shown in English.
import ru from "./i18n/ru.js";

const CATALOGS = { ru };
/** The languages the interface offers, each in its own name. */
export const LANGUAGES = [{ code: "en", name: "English" }, { code: "ru", name: "Русский" }];
export const STORAGE_KEY = "cognac.lang";
const VARIANT = "\u0004";
const COUNTED = "\u0001";

function normalise(code) {
  const text = String(code || "").trim().toLowerCase().split(/[-_]/)[0];
  return LANGUAGES.some((entry) => entry.code === text) ? text : "en";
}

function stored() {
  try {
    return typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_KEY) : null;
  } catch (err) {
    return null;    // storage turned off: English
  }
}

/** The language of the interface ("en" or "ru"). Node (the tests run page modules without a DOM): English. */
export const lang = normalise(stored());
/** The locale numbers and dates are written in. */
export const LOCALE = lang === "ru" ? "ru-RU" : "en-GB";
const catalog = CATALOGS[lang] || {};
if (typeof document !== "undefined" && document.documentElement) {
  document.documentElement.lang = lang;
}

/**
 * Keeps `code` as the interface's language. Returns true when it differs from the one in use (the page must reload
 * to show it).
 */
export function setLanguage(code) {
  const next = normalise(code);
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch (err) {
    // storage turned off: the choice holds until the page reloads
  }
  return next !== lang;
}

function lookup(key, variant) {
  if (variant) {
    const other = catalog[key + VARIANT + variant];
    if (typeof other === "string") {
      return other;
    }
  }
  const found = catalog[key];
  return typeof found === "string" ? found : key;
}

function template(strings, values, variant) {
  let key = strings[0];
  for (let i = 1; i < strings.length; i += 1) {
    key += `{${i - 1}}${strings[i]}`;
  }
  return lookup(key, variant).replace(/\{(\d+)\}/g,
    (whole, index) => (Number(index) < values.length ? String(values[Number(index)]) : whole));
}

export function t(first, ...rest) {
  if (typeof first === "number") {
    return (strings, ...values) => template(strings, values, first);
  }
  if (Array.isArray(first) && Array.isArray(first.raw)) {
    return template(first, rest, 0);
  }
  return lookup(String(first), rest[0] || 0);
}

export function pl(forms, variant = 0) {
  const found = lookup(COUNTED + forms, variant);
  if (found !== COUNTED + forms) {
    const parts = found.split("|");
    if (parts.length === 3) {
      return parts;
    }
  }
  const [one, many = one] = String(forms).split("|");
  return [one, many, many];
}
