// Cognac Launcher — icons (owner: FOUNDATION).
// Original drawings on a 24 x 24 grid: stroke 1.75, round caps and joins, no fill (the .icon rule of components.css).
// No emoji and nobody else's glyphs. A page asks for one by name:
//
//     import { icon } from "../icons.js";        (pages get it as ctx.ui.icon)
//     icon("play")                               -> <svg class="icon" aria-hidden="true">
//     icon("alert", { title: "Внимание" })       -> the same with role="img" and that label
//     icon("bolt", { size: "1.5rem", class: "icon--gradient" })
//
// An unknown name draws the "help" circle and says so once in the console: a typo shows, nothing breaks.

const NS = "http://www.w3.org/2000/svg";

export const ICONS = {
  engine: '<path fill="currentColor" stroke="none" d="M22.1 6.3 18.7 8.3A7.4 7.4 0 1 0 18.7 15.7L22.1 17.7A11.35 11.35 0 1 1 22.1 6.3Z"/><path fill="currentColor" opacity=".65" stroke="none" d="M16.9 9.5 13.7 11.35A1.8 1.8 0 1 0 13.7 12.65L16.9 14.5A5.5 5.5 0 1 1 16.9 9.5Z"/><path fill="currentColor" stroke="none" d="m20.7 9.3 2.6 2.7-2.6 2.7-2.6-2.7Z"/>',
  dashboard:'<rect x="3" y="3" width="7" height="10" rx="1.6"/><rect x="14" y="3" width="7" height="6" rx="1.6"/><rect x="3" y="17" width="7" height="4" rx="1.6"/><rect x="14" y="13" width="7" height="8" rx="1.6"/>',
  density:'<path d="M3 5h18M3 12h18M3 19h18"/><path stroke-width="4" d="M8 5h1m6 7h1m-9 7h1"/>',
  // ---- the run
  play: '<path d="M7.5 4.8v14.4L19 12z"/>',
  stop: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
  pause: '<path d="M8.5 5v14M15.5 5v14"/>',
  power: '<path d="M12 3.5v8M6.6 6.6a8 8 0 1 0 10.8 0"/>',
  bolt: '<path d="M13 3L5 13.5h6L10 21l8.5-11h-6z"/>',
  gauge: '<path d="M4.2 17.5a9 9 0 1 1 15.6 0"/><path d="M12 13l4-4.5"/><circle cx="12" cy="13.5" r="1.2"/>',
  target: '<circle cx="12" cy="12" r="7.5"/><path d="M12 2.5v4M12 17.5v4M2.5 12h4M17.5 12h4"/>',

  // ---- navigation and sections
  home: '<path d="M4 11l8-7 8 7v8a1 1 0 0 1-1 1h-4.5v-6h-5v6H5a1 1 0 0 1-1-1z"/>',
  settings: '<circle cx="12" cy="12" r="6.2"/><circle cx="12" cy="12" r="2.4"/>'
    + '<path d="M12 2.5v3.3M12 18.2v3.3M2.5 12h3.3M18.2 12h3.3M5.3 5.3l2.3 2.3M16.4 16.4l2.3 2.3M5.3 18.7l2.3-2.3M16.4 7.6l2.3-2.3"/>',
  sliders: '<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/>'
    + '<circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>',
  gamepad: '<path d="M7 8h10a5 5 0 0 1 5 5v1.5a3.5 3.5 0 0 1-6.3 2.1L15 16H9l-.7.6A3.5 3.5 0 0 1 2 14.5V13a5 5 0 0 1 5-5z"/>'
    + '<path d="M7 10.8v3M5.5 12.3h3M15.8 11.2h.01M18 13.4h.01"/>',
  keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2.5"/>'
    + '<path d="M6.5 10h.01M10.2 10h.01M13.8 10h.01M17.5 10h.01M6.5 14h.01M17.5 14h.01M9.8 14h4.4"/>',
  mouse: '<rect x="6.5" y="3" width="11" height="18" rx="5.5"/><path d="M12 7v3.5"/>',
  puzzle: '<path d="M9.5 4.5a2 2 0 1 1 4 0V6H17a1 1 0 0 1 1 1v3.5h1.5a2 2 0 1 1 0 4H18V19a1 1 0 0 1-1 1h-3.5v-1.5a2 2 0 1 0-4 0V20H6'
    + 'a1 1 0 0 1-1-1v-3.5h1.5a2 2 0 1 0 0-4H5V7a1 1 0 0 1 1-1h3.5z"/>',
  save: '<path d="M5 4h11l4 4v11a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"/><path d="M8 4v5h7V4M8 20v-6h8v6"/>',
  tools: '<path d="M20.5 7.2a4.5 4.5 0 0 1-6 5.3L7 20a2.1 2.1 0 0 1-3-3l7.5-7.5a4.5 4.5 0 0 1 5.3-6L13.9 6.4l.6 3.1 3.1.6z"/>',
  activity: '<path d="M3 12h4l2.5-7 5 14 2.5-7h4"/>',
  chart: '<path d="M4 20h16M7 16v-5M12 16V6M17 16V9"/>',
  "hard-drive": '<path d="M5.5 5h13l3 9v4a1 1 0 0 1-1 1h-17a1 1 0 0 1-1-1v-4z"/><path d="M2.5 14h19M17.5 16.5h.01M14 16.5h.01"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  "folder-open": '<path d="M3 17V7a2 2 0 0 1 2-2h4l2 2.5h6.5a2 2 0 0 1 2 2V11"/>'
    + '<path d="M3 17l2.2-5.2A1.5 1.5 0 0 1 6.6 11h13.6a1 1 0 0 1 .9 1.4l-2.2 5.4a2 2 0 0 1-1.9 1.2H5a2 2 0 0 1-2-2z"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5.5M12 7.5h.01"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.6 2.2c-.7.4-1.1.9-1.1 1.8M12 16.5h.01"/>',
  book: '<path d="M5 4.5h11a3 3 0 0 1 3 3v12H8a3 3 0 0 1-3-3z"/><path d="M5 16.5a3 3 0 0 1 3-3h11"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.4 0 2-.9 2-1.9 0-1.6-1.3-1.6-1.3-3 0-.9.7-1.6 1.7-1.6H17a3.5 3.5 0 0 0 3.5-3.5'
    + 'C20.5 6.4 16.7 3.5 12 3.5z"/><path d="M7.5 12.3h.01M9.3 8.2h.01M14 7.3h.01"/>',

  // ---- signals
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  "check-circle": '<circle cx="12" cy="12" r="9"/><path d="M8 12.3l2.8 2.8L16 9.5"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
  "x-circle": '<circle cx="12" cy="12" r="9"/><path d="M9 9l6 6M15 9l-6 6"/>',
  alert: '<path d="M12 4l9 15.5H3z"/><path d="M12 10v4.5M12 17h.01"/>',
  shield: '<path d="M12 3l7.5 3v5.5c0 4.5-3.1 8-7.5 9.5-4.4-1.5-7.5-5-7.5-9.5V6z"/>',
  "shield-check": '<path d="M12 3l7.5 3v5.5c0 4.5-3.1 8-7.5 9.5-4.4-1.5-7.5-5-7.5-9.5V6z"/><path d="M8.8 11.8l2.2 2.2 4-4.2"/>',
  lock: '<rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8.5 10.5v-3a3.5 3.5 0 0 1 7 0v3M12 14.5v2"/>',
  bell: '<path d="M6.5 16.5V11a5.5 5.5 0 0 1 11 0v5.5l1.5 2H5zM10 20.5a2.2 2.2 0 0 0 4 0"/>',
  star: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z"/>',
  sparkles: '<path d="M10 4l1.6 4.4L16 10l-4.4 1.6L10 16l-1.6-4.4L4 10l4.4-1.6zM18 14l.8 2.2 2.2.8-2.2.8L18 20l-.8-2.2-2.2-.8 2.2-.8z"/>',
  "wifi-off": '<path d="M4 4l16 16M8.5 16.5a5 5 0 0 1 7 0M5 13a9.5 9.5 0 0 1 4.3-2.5M19 13a9.5 9.5 0 0 0-5-2.7'
    + 'M2 9.5a14 14 0 0 1 3.6-2.4M22 9.5A14 14 0 0 0 9.8 5.7M12 19.5h.01"/>',

  // ---- the PC
  cpu: '<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5" rx=".5"/>'
    + '<path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/>',
  gpu: '<path d="M2.5 6v13"/><rect x="5" y="7" width="16.5" height="9" rx="1.5"/>'
    + '<circle cx="10.2" cy="11.5" r="2.1"/><circle cx="16.3" cy="11.5" r="2.1"/><path d="M8 16v2.5h6V16"/>',
  memory: '<rect x="3" y="7" width="18" height="8" rx="1"/>'
    + '<path d="M7 10v2M10.3 10v2M13.7 10v2M17 10v2M5 15v2.5M9.5 15v2.5M14.5 15v2.5M19 15v2.5"/>',
  thermometer: '<path d="M10 14.3V5.5a2 2 0 1 1 4 0v8.8a4 4 0 1 1-4 0z"/><path d="M12 9v6"/><circle cx="12" cy="17.6" r="1"/>',
  monitor: '<rect x="2.5" y="4" width="19" height="12.5" rx="2"/><path d="M8.5 20h7M12 16.5V20"/>',
  window: '<rect x="3" y="4.5" width="18" height="15" rx="2"/><path d="M3 9h18"/>',
  maximize: '<path d="M4 9V4.5h4.5M20 9V4.5h-4.5M4 15v4.5h4.5M20 15v4.5h-4.5"/>',
  terminal: '<rect x="2.5" y="4.5" width="19" height="15" rx="2"/><path d="M6.5 9.5l3 2.5-3 2.5M12 14.5h5"/>',
  package: '<path d="M12 3l8 4.3v9.4L12 21l-8-4.3V7.3z"/><path d="M4 7.3l8 4.3 8-4.3M12 11.6V21"/>',
  archive: '<rect x="3" y="4.5" width="18" height="4.5" rx="1"/><path d="M4.5 9v9.5a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1V9M10 13h4"/>',
  file: '<path d="M6.5 3.5h7L18 8v11.5a1 1 0 0 1-1 1H6.5a1 1 0 0 1-1-1v-15a1 1 0 0 1 1-1z"/><path d="M13.5 3.5V8H18"/>',
  "file-text": '<path d="M6.5 3.5h7L18 8v11.5a1 1 0 0 1-1 1H6.5a1 1 0 0 1-1-1v-15a1 1 0 0 1 1-1z"/>'
    + '<path d="M13.5 3.5V8H18M8.5 12.5h7M8.5 16h5"/>',
  image: '<rect x="3" y="4.5" width="18" height="15" rx="2"/><circle cx="8.5" cy="9.5" r="1.6"/><path d="M3.5 17l5-4.5 3.5 3 3-2.5 5.5 4.5"/>',
  code: '<path d="M8.5 7l-5 5 5 5M15.5 7l5 5-5 5"/>',
  key: '<circle cx="8" cy="15.5" r="4"/><path d="M11 12.5l9-9M16.5 7l3 3M14 9.5l2 2"/>',

  // ---- the picture
  eye: '<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>',
  "eye-off": '<path d="M4 4l16 16M9.9 6a9.6 9.6 0 0 1 2.1-.5c6 0 9.5 6.5 9.5 6.5a17 17 0 0 1-2.6 3.4'
    + 'M6.2 7.6A16.5 16.5 0 0 0 2.5 12S6 18.5 12 18.5a9 9 0 0 0 3.6-.8M10 10a2.8 2.8 0 0 0 4 4"/>',
  sun: '<circle cx="12" cy="12" r="3.8"/>'
    + '<path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.5 1.5M17.2 17.2l1.5 1.5M5.3 18.7l1.5-1.5M17.2 6.8l1.5-1.5"/>',
  moon: '<path d="M20 14.2A8.3 8.3 0 0 1 9.8 4 8.3 8.3 0 1 0 20 14.2z"/>',
  droplet: '<path d="M12 3.5s6 6.2 6 10.5a6 6 0 0 1-12 0c0-4.3 6-10.5 6-10.5z"/>',
  layers: '<path d="M12 3.5l9 4.8-9 4.8-9-4.8z"/><path d="M3.5 12.5L12 17l8.5-4.5M3.5 16.5L12 21l8.5-4.5"/>',
  car: '<path d="M5 17.5v-4.2l1.8-5a2 2 0 0 1 1.9-1.3h6.6a2 2 0 0 1 1.9 1.3l1.8 5v4.2z"/>'
    + '<path d="M5 13.3h14M7 17.5v2M17 17.5v2M8 15.4h.01M16 15.4h.01"/>',
  walk: '<circle cx="13" cy="4.5" r="1.8"/><path d="M9 21l2.5-6.5-2-2.5 1-4.5 3 1.5 1.5 3 3 1M11.5 14.5l3 2.5.5 4M10.5 7.5L7 9.5v3"/>',

  // ---- actions
  refresh: '<path d="M20 12a8 8 0 0 1-14.3 4.9M4 12a8 8 0 0 1 14.3-4.9"/><path d="M18.5 3.5v4h-4M5.5 20.5v-4h4"/>',
  download: '<path d="M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 19.5h14"/>',
  upload: '<path d="M12 15.5v-11M7.5 9L12 4.5 16.5 9M5 19.5h14"/>',
  search: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5l5 5"/>',
  filter: '<path d="M4 5.5h16l-6 7.5v5l-4 2v-7z"/>',
  external: '<path d="M13.5 4.5h6v6M19.5 4.5L11 13M17.5 14v4.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1H10"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3-3A4 4 0 0 0 13 5.3l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
  trash: '<path d="M4.5 6.5h15M9.5 6.5v-2a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2M6.5 6.5l.8 12.1a1.5 1.5 0 0 0 1.5 1.4h6.4'
    + 'a1.5 1.5 0 0 0 1.5-1.4l.8-12.1M10 10.5v6M14 10.5v6"/>',
  copy: '<rect x="8.5" y="8.5" width="11.5" height="11.5" rx="2"/><path d="M15.5 8.5V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7.5a2 2 0 0 0 2 2h2.5"/>',
  edit: '<path d="M4 20l1-4.5L16 4.5a2.1 2.1 0 0 1 3 3L8 18.5z"/><path d="M14 6.5l3 3"/>',
  undo: '<path d="M8 5L4 9l4 4"/><path d="M4 9h10a5.5 5.5 0 0 1 0 11h-3"/>',
  swap: '<path d="M4 8h14M14.5 4.5L18 8l-3.5 3.5M20 16H6M9.5 12.5L6 16l3.5 3.5"/>',
  history: '<path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1L3.5 8.5"/><path d="M3.5 4v4.5H8M12 7.5V12l3 2"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.2 2"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  minus: '<path d="M5 12h14"/>',
  list: '<path d="M8.5 6.5h11M8.5 12h11M8.5 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01"/>',
  menu: '<path d="M4.5 7h15M4.5 12h15M4.5 17h15"/>',
  more: '<circle cx="6" cy="12" r=".9"/><circle cx="12" cy="12" r=".9"/><circle cx="18" cy="12" r=".9"/>',
  user: '<circle cx="12" cy="8" r="3.8"/><path d="M4.5 20a7.5 7.5 0 0 1 15 0"/>',
  heart: '<path d="M12 20S4 14.6 4 9.3A4.3 4.3 0 0 1 12 7a4.3 4.3 0 0 1 8 2.3C20 14.6 12 20 12 20z"/>',

  // ---- arrows
  "chevron-right": '<path d="M9 5.5l6.5 6.5L9 18.5"/>',
  "chevron-left": '<path d="M15 5.5L8.5 12l6.5 6.5"/>',
  "chevron-down": '<path d="M5.5 9l6.5 6.5L18.5 9"/>',
  "chevron-up": '<path d="M5.5 15L12 8.5l6.5 6.5"/>',
  "arrow-right": '<path d="M5 12h14M13 6l6 6-6 6"/>',
  "arrow-left": '<path d="M19 12H5M11 6l-6 6 6 6"/>',
  "arrow-up": '<path d="M12 19V5M6 11l6-6 6 6"/>',
  "arrow-down": '<path d="M12 5v14M6 13l6 6 6-6"/>',
};

const warned = new Set();
const parsed = new Map();
const SHAPE = /<(path|circle|rect)((?:\s+[a-z-]+="[^"]*")*)\s*\/>/g;
const ATTRIBUTE = /([a-z-]+)="([^"]*)"/g;

/** The shapes of one icon's text as [tag, [[attribute, value], ...]]: elements are built from them, nothing is
 *  ever parsed as HTML. */
function shapes(markup) {
  let list = parsed.get(markup);
  if (!list) {
    list = [...markup.matchAll(SHAPE)].map((m) => [m[1], [...m[2].matchAll(ATTRIBUTE)].map((a) => [a[1], a[2]])]);
    parsed.set(markup, list);
  }
  return list;
}

/** Whether there is an icon of that name. */
export function hasIcon(name) {
  return Object.prototype.hasOwnProperty.call(ICONS, name);
}

/** The names of all icons, sorted. */
export function iconNames() {
  return Object.keys(ICONS).sort();
}

/**
 * An icon as an <svg class="icon"> element.
 * options: size (a CSS length for both sides, "1.5rem"), class (more class names), title (makes the icon a picture
 * with that label for a screen reader; without it the icon is decoration and hidden from one).
 */
export function icon(name, options = {}) {
  let markup = ICONS[name];
  if (markup === undefined) {
    if (!warned.has(name)) {
      warned.add(name);
      console.warn(`icons.js: no icon named "${name}"`);
    }
    markup = ICONS.help;
  }
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", options.class ? `icon ${options.class}` : "icon");
  svg.setAttribute("focusable", "false");
  svg.dataset.icon = name;
  for (const [tag, attributes] of shapes(markup)) {
    const shape = document.createElementNS(NS, tag);
    for (const [key, value] of attributes) {
      shape.setAttribute(key, value);
    }
    svg.append(shape);
  }
  if (options.title) {
    svg.setAttribute("role", "img");
    svg.setAttribute("aria-label", options.title);
    const title = document.createElementNS(NS, "title");
    title.textContent = options.title;
    svg.prepend(title);
  } else {
    svg.setAttribute("aria-hidden", "true");
  }
  if (options.size) {
    svg.style.width = options.size;
    svg.style.height = options.size;
  }
  return svg;
}
