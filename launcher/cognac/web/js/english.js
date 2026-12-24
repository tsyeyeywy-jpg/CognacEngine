// Cognac Launcher: the English interface over the pages and the backend texts that are written in Russian.
//
// Most of the interface is written in English (i18n.js). The Cognac pages are written in Russian, and so is what
// their backend answers, often put together from parts ("Рендер " + size). Here such a text is turned into English
// where every one of them ends up, on the page: whole when the catalog has it whole, else part by part, the longest
// part first. A text the catalog does not have stays as it is. With Russian chosen nothing here runs.
import { lang } from "./i18n.js";
import catalog from "./i18n/en.js";

const CYRILLIC = /[А-Яа-яЁё]/;
const ATTRIBUTES = ["title", "aria-label", "placeholder", "label"];
// What is a program's output or the user's own: logs, commands, and any text with a path in it.
const LEFT = "pre, code, textarea, script, style";
const PATH = /[A-Za-z]:\\[^\\]/;
const quote = (text) => text.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
let parts = null;

function pattern() {
  const keys = Object.keys(catalog).sort((a, b) => b.length - a.length);
  // A part begins and ends where a word does; a single letter ("с": seconds) only after a number.
  return new RegExp(keys.map((key) => (/^[а-яё]$/.test(key) && key === "с" ? "(?<=\\d\\s?)" : /^[А-Яа-яЁё]/.test(key) ? "(?<![А-Яа-яЁё])" : "")
    + quote(key) + (/[А-Яа-яЁё]$/.test(key) ? "(?![А-Яа-яЁё])" : "")).join("|"), "g");
}

/** `text` in English, when it is one of the Russian ones; else as it is. */
export function english(text) {
  if (typeof text !== "string" || !CYRILLIC.test(text) || PATH.test(text)) return text;
  const bare = text.trim();
  const whole = Object.hasOwn(catalog, bare) ? catalog[bare] : null;
  if (whole !== null) return text.replace(bare, () => whole);
  parts ||= pattern();
  return text.replace(parts, (found) => catalog[found]).replace(/«/g, "\u201c").replace(/»/g, "\u201d");
}

/** The text in the interface's language. */
export const say = (text) => (lang === "ru" ? text : english(text));

function left(node) {
  const element = node.nodeType === 1 ? node : node.parentElement;
  return !element || element.closest(LEFT) !== null;
}

function text(node) {
  if (!CYRILLIC.test(node.data) || left(node)) return;
  const said = english(node.data);
  if (said !== node.data) node.data = said;
}

function attributes(element) {
  for (const name of ATTRIBUTES) {
    const value = element.getAttribute(name);
    if (value && CYRILLIC.test(value)) {
      const said = english(value);
      if (said !== value) element.setAttribute(name, said);
    }
  }
}

function tree(node) {
  if (node.nodeType === 3) return text(node);
  if (node.nodeType !== 1) return undefined;
  attributes(node);
  const walk = document.createTreeWalker(node, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    if (walk.currentNode.nodeType === 3) text(walk.currentNode);
    else attributes(walk.currentNode);
  }
  return undefined;
}

/** Keeps the document in English from now on; nothing with Russian chosen. */
export function start() {
  if (lang === "ru" || typeof MutationObserver === "undefined") return;
  // A page's observer runs before the next paint: no Russian is seen first.
  new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === "childList") change.addedNodes.forEach(tree);
      else if (change.type === "characterData") text(change.target);
      else attributes(change.target);
    }
  }).observe(document.documentElement, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRIBUTES });
  tree(document.documentElement);
}
