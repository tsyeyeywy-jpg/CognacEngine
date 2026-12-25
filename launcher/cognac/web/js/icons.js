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
  steam: '<circle fill="currentColor" stroke="none" cx="12" cy="12" r="10.7"/><path stroke="#13263c" stroke-width="2.2" d="M1.4 12.8 8 15.5"/><path stroke="none" fill="#13263c" d="M7.8 13.2 12 8l4.4 4.4-5.8 4.1z"/><circle stroke="#13263c" stroke-width="1.8" cx="8.2" cy="15.8" r="2.5"/><circle cx="15.7" cy="8.7" r="4" stroke="#13263c" stroke-width="1.9" fill="currentColor"/><circle cx="15.7" cy="8.7" r="2.25" fill="#13263c" stroke="none"/>',
  shader: '<path fill="currentColor" fill-opacity=".13" d="m12 2 9.2 14-9.2 6-9.2-6Z"/><path d="m3.3 15.8 8.7-4.5 8.7 4.5M12 3v18"/><path stroke="none" fill="currentColor" opacity=".64" d="m12 3 8.7 12.8L12 11.3Zm0 8.3v10l-8.7-5.5z"/>',
  windows: '<path stroke="none" fill="currentColor" d="M2 5l8.4-1.2v7.4H2zm0 7.6h8.4v7.6L2 19zm10-9L22 2v9.2H12zm0 9h10V22l-10-1.6z"/>',
  xbox: '<circle stroke="none" fill="currentColor" cx="12" cy="12" r="10.5"/><path stroke="none" fill="#111516" d="M4 5q2.8-3 8 .6Q17.6 2 20 5q-1.9-1.5-6.2 2.6Q20 15 20.6 18 16 12 12 10q-5 3-8.6 8 .8-4 6.8-10.4Q6 3.6 4 5"/>',
  playstation: '<path fill="currentColor" stroke="none" d="M9 1.8l6 1.9c3.6 1.2 4.8 3.1 4.8 6 0 3.3-1.7 4.2-4.6 3V6.9c0-1.4-1.9-1.9-1.9-.6v15.8L9 20.7zm5.5 13.1c3-1.1 5.3-1 7.5.1 1.9.8 1.5 2.1-.3 2.8l-7.2 2.6v-2.1l5.3-1.9c.8-.4-.8-.8-1.7-.4l-3.6 1.2zM8 13.1 2 15.3c-4.4 1.6.2 4.7 6 4.1v-2c-3.2.6-5.1.1-3.4-.5L8 15.5z"/>',
  engine: '<path stroke="none" fill="currentColor" d="M1 7.3 7.1 1.6h16.2l-3.7 4.1H8.7l-3.3 3.2v6.2l3.3 3.2h10.9l3.7 4.1H7.1L1 16.7Z"/><path stroke="none" fill="#fff7f2" d="m7.5 9.7 2.2-2.2h8.4l-2.9 3.1h-3.8l-.9.9v1l.9.9h3.8l2.9 3.1H9.7l-2.2-2.2z"/><path stroke="none" fill="currentColor" d="m16.6 12 3-3.2h3.2L19.9 12l2.9 3.2h-3.2Z"/><path stroke="none" fill="#fff" opacity=".28" d="M1 7.3 7.1 1.6h16.2l-1.1 1.2H7.6L1 9z"/>',
  dashboard:'<rect x="3" y="3" width="7" height="10" rx="1.6"/><rect x="14" y="3" width="7" height="6" rx="1.6"/><rect x="3" y="17" width="7" height="4" rx="1.6"/><rect x="14" y="13" width="7" height="8" rx="1.6"/>',
  density: '<path d="M3 7h4m5 0h9M3 17h9m5 0h4"/><circle cx="9.5" cy="7" r="2.7" fill="currentColor" fill-opacity=".21"/><circle cx="14.5" cy="17" r="2.7" fill="currentColor" fill-opacity=".21"/>',
  // ---- the run
  play: '<path stroke="none" fill="currentColor" d="M7.1 3.6q0-1.6 1.5-.85l13 8.3q1.45.93 0 1.9l-13 8.3q-1.5.75-1.5-.85z"/><path stroke-width="2.4" opacity=".5" d="M3 6.2v11.6"/>',
  stop: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
  pause: '<path d="M8.5 5v14M15.5 5v14"/>',
  power: '<path d="M12 3.5v8M6.6 6.6a8 8 0 1 0 10.8 0"/>',
  bolt: '<path d="M13 3L5 13.5h6L10 21l8.5-11h-6z"/>',
  gauge: '<path d="M4.2 17.5a9 9 0 1 1 15.6 0"/><path d="M12 13l4-4.5"/><circle cx="12" cy="13.5" r="1.2"/>',
  target: '<circle cx="12" cy="12" r="8.1" fill="currentColor" fill-opacity=".12"/><circle cx="12" cy="12" r="2.8" fill="currentColor" stroke="none"/><path d="M12 1.5v5M12 17.5v5M1.5 12h5m11 0h5"/>',

  // ---- navigation and sections
  home: '<path d="M4 11l8-7 8 7v8a1 1 0 0 1-1 1h-4.5v-6h-5v6H5a1 1 0 0 1-1-1z"/>',
  settings: '<path fill="currentColor" fill-opacity=".16" d="m9.7 2-.55 2.45-2.1 1.2-2.3-.7L2.4 9l1.85 1.7v2.6L2.4 15l2.35 4.05 2.3-.7 2.1 1.2L9.7 22h4.6l.55-2.45 2.1-1.2 2.3.7L21.6 15l-1.85-1.7v-2.6L21.6 9l-2.35-4.05-2.3.7-2.1-1.2L14.3 2Z"/><circle cx="12" cy="12" r="3.55"/>',
  sliders: '<path d="M3 6h3m5 0h10M3 12h10m5 0h3M3 18h3m5 0h10" stroke-width="2"/><path stroke="none" fill="currentColor" d="M6 3.3h5v5.4H6zM13 9.3h5v5.4h-5zm-7 6h5v5.4H6z"/>',
  gamepad: '<path fill="currentColor" fill-opacity=".17" d="M8 5.8q4 1.3 8 0c3.6-1 5.1 1.9 5.8 6.9.85 5.9-1.4 8-4.25 5.38L15 15.7H9l-2.55 2.38C3.6 20.7 1.35 18.6 2.2 12.7 2.9 7.7 4.4 4.8 8 5.8Z"/><path d="M5.7 11h4m-2-2v4"/><path stroke-width="2.5" d="M15 12h.01M18 9.6h.01"/>',
  keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2.5"/>'
    + '<path d="M6.5 10h.01M10.2 10h.01M13.8 10h.01M17.5 10h.01M6.5 14h.01M17.5 14h.01M9.8 14h4.4"/>',
  mouse: '<rect x="6.5" y="3" width="11" height="18" rx="5.5"/><path d="M12 7v3.5"/>',
  puzzle: '<path fill="currentColor" fill-opacity=".16" d="M3.1 5.7h5.45V4.25a2.45 2.45 0 0 1 4.9 0V5.7h4.85v4.85h1.45a2.45 2.45 0 0 1 0 4.9H18.3v5.45h-5v-1.45a2.3 2.3 0 1 0-4.6 0v1.45H3.1v-5.6h1.45a2.3 2.3 0 0 0 0-4.6H3.1Z"/>',
  save: '<path fill="currentColor" fill-opacity=".19" d="M5 5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16l-7-4.4L5 21Z"/><path fill="currentColor" stroke="none" d="m12 5.6 1.3 2.8 3 .4-2.2 2.1.55 3-2.65-1.42-2.65 1.42.55-3-2.2-2.1 3-.4Z"/>',
  tools: '<path d="M14.9 3.3a5 5 0 0 0-4.4 6.9l-7.4 7.4a2.4 2.4 0 0 0 3.4 3.4l7.4-7.4a5.5 5.5 0 0 0 7.2-6.5l-3.6 3.5-3.5-.9-.8-3.2 3.6-3.3Z" fill="currentColor" fill-opacity=".23"/>',
  activity: '<path d="M3.5 18a9.65 9.65 0 1 1 17 0" fill="currentColor" fill-opacity=".1"/><path d="M5.7 12h1.6M8 7.5l1.1 1.3M12 6v1.4m5.7 5.2h1.4"/><path stroke="none" fill="currentColor" d="m10.35 14.35 8.55-7.6-5.15 10a2.2 2.2 0 1 1-3.4-2.4ZM6.2 19h11.6v2.1H6.2Z"/>',
  chart: '<path d="M4 20h16M7 16v-5M12 16V6M17 16V9"/>',
  "hard-drive": '<path d="M2 14.5 4.6 5h14.8l2.6 9.5" fill="currentColor" fill-opacity=".15"/><rect x="2" y="12.5" width="20" height="7.5" rx="2.4"/><path d="M6 16.3h.01M10 16.3h.01M15.5 16.3H18" stroke-width="2"/>',
  folder: '<path d="M2.5 7.5V5a1.5 1.5 0 0 1 1.5-1.5h5L12 6h7.5a2 2 0 0 1 2 2v10.5a2 2 0 0 1-2 2h-15a2 2 0 0 1-2-2Z"/><path d="M2.8 9.5h18.4v9q0 1.8-1.8 1.8H4.6q-1.8 0-1.8-1.8Z" fill="currentColor" fill-opacity=".24"/>',
  "folder-open": '<path d="M2.4 18V5.8a2 2 0 0 1 2-2H9l2.6 2.8h6.3q1.6 0 1.6 1.5"/><path fill="currentColor" fill-opacity=".23" d="m2.4 18.5 2.2-7.2q.45-1.3 2-1.3H21q1.35 0 .95 1.25l-2.3 7.5q-.4 1.55-2 1.55H3.8q-1.8 0-1.4-1.8Z"/>',
  info: '<circle cx="12" cy="12" r="9.5" fill="currentColor" fill-opacity=".13"/><path d="M12 11v5.3M12 7.3h.01" stroke-width="2.7"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.6 2.2c-.7.4-1.1.9-1.1 1.8M12 16.5h.01"/>',
  book: '<path d="M5 4.5h11a3 3 0 0 1 3 3v12H8a3 3 0 0 1-3-3z"/><path d="M5 16.5a3 3 0 0 1 3-3h11"/>',
  palette: '<path fill="currentColor" fill-opacity=".15" d="M12 2.5a9.5 9.5 0 1 0 0 19c2.3 0 2.8-1.5 1.85-3.5-.8-1.75.25-3 2.25-3h2.5C25 15 21.6 2.5 12 2.5Z"/><path d="M6.6 13.4h.01m.95-4.55h.01m4.13-2.3h.01m4.54 1.65h.01" stroke-width="2.75"/>',

  // ---- signals
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  "check-circle": '<circle cx="12" cy="12" r="9.3" fill="currentColor" fill-opacity=".16"/><path d="m7.5 12 3 3.1 6.2-6.35" stroke-width="2.35"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
  "x-circle": '<circle cx="12" cy="12" r="9"/><path d="M9 9l6 6M15 9l-6 6"/>',
  alert: '<path d="M10.35 3.9q1.65-2.7 3.3 0l8 14.25q1.2 2.25-1.6 2.25H3.95q-2.8 0-1.6-2.25Z" fill="currentColor" fill-opacity=".14"/><path d="M12 9v4m0 3.4h.01" stroke-width="2.3"/>',
  shield: '<path d="M12 3l7.5 3v5.5c0 4.5-3.1 8-7.5 9.5-4.4-1.5-7.5-5-7.5-9.5V6z"/>',
  "shield-check": '<path fill="currentColor" fill-opacity=".18" d="M12 1.9 21 5v6.4q-.5 6.7-9 10.7-8.5-4-9-10.7V5Z"/><path stroke-width="2.2" d="m7.8 11.6 2.9 3 5.7-6"/>',
  lock: '<rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8.5 10.5v-3a3.5 3.5 0 0 1 7 0v3M12 14.5v2"/>',
  bell: '<path d="M5.5 10a6.5 6.5 0 1 1 13 0c0 5 2.3 5.6 2.3 6.9 0 1.1-1.9 1.1-1.9 1.1H5.1s-1.9 0-1.9-1.1c0-1.3 2.3-1.9 2.3-6.9Z" fill="currentColor" fill-opacity=".16"/><path d="M10 20.6q2 2 4 0M12 2v1.3"/>',
  star: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z"/>',
  sparkles: '<path d="M10 4l1.6 4.4L16 10l-4.4 1.6L10 16l-1.6-4.4L4 10l4.4-1.6zM18 14l.8 2.2 2.2.8-2.2.8L18 20l-.8-2.2-2.2-.8 2.2-.8z"/>',
  "wifi-off": '<path d="M4 4l16 16M8.5 16.5a5 5 0 0 1 7 0M5 13a9.5 9.5 0 0 1 4.3-2.5M19 13a9.5 9.5 0 0 0-5-2.7'
    + 'M2 9.5a14 14 0 0 1 3.6-2.4M22 9.5A14 14 0 0 0 9.8 5.7M12 19.5h.01"/>',

  // ---- the PC
  cpu: '<rect x="4.7" y="4.7" width="14.6" height="14.6" rx="2.4" fill="currentColor" fill-opacity=".11"/><rect x="8.6" y="8.6" width="6.8" height="6.8" rx="1" stroke="none" fill="currentColor"/><path d="M8 2v2m4-2v2m4-2v2M8 20v2m4-2v2m4-2v2M2 8h2m-2 4h2m-2 4h2m16-8h2m-2 4h2m-2 4h2"/>',
  gpu: '<path d="M1.5 3.6h2V20M4 5.5h17.5v12H4Z" fill="currentColor" fill-opacity=".12"/><path d="M7.5 20h7.7m2.8 0h.5"/><circle cx="9" cy="11.5" r="3.2"/><circle cx="16.8" cy="11.5" r="3.2"/><path d="M9 11.5h.01m7.8 0h.01" stroke-width="2.2"/>',
  memory: '<rect x="3" y="7" width="18" height="8" rx="1"/>'
    + '<path d="M7 10v2M10.3 10v2M13.7 10v2M17 10v2M5 15v2.5M9.5 15v2.5M14.5 15v2.5M19 15v2.5"/>',
  thermometer: '<path d="M10 14.3V5.5a2 2 0 1 1 4 0v8.8a4 4 0 1 1-4 0z"/><path d="M12 9v6"/><circle cx="12" cy="17.6" r="1"/>',
  monitor: '<rect x="2" y="3.5" width="20" height="14" rx="2" fill="currentColor" fill-opacity=".15"/><path d="M8 21h8m-4-3v3M6 8.8V7.4h2.5M18 12v1.5h-2.5"/>',
  window: '<rect x="3" y="4.5" width="18" height="15" rx="2"/><path d="M3 9h18"/>',
  maximize: '<path d="M4 9V4.5h4.5M20 9V4.5h-4.5M4 15v4.5h4.5M20 15v4.5h-4.5"/>',
  terminal: '<rect x="2.5" y="4.5" width="19" height="15" rx="2"/><path d="M6.5 9.5l3 2.5-3 2.5M12 14.5h5"/>',
  package: '<path fill="currentColor" fill-opacity=".12" d="m12 1.9 9.1 4.9v10.4L12 22.1l-9.1-4.9V6.8Z"/><path d="M3.2 7 12 12l8.8-5M12 12v9.1M7.5 4.8l9 4.7v3"/><path stroke="none" fill="currentColor" opacity=".35" d="M12 12v9.1l8.5-4.4V7.1z"/>',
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
  layers: '<path stroke="none" fill="currentColor" d="m12 1.6 10.9 5.6L12 13 1.1 7.2Z"/><path d="m2.5 12 9.5 5.1 9.5-5.1" stroke-width="2"/><path d="m2.5 16.7 9.5 5 9.5-5" opacity=".55" stroke-width="2"/>',
  car: '<path d="M5 17.5v-4.2l1.8-5a2 2 0 0 1 1.9-1.3h6.6a2 2 0 0 1 1.9 1.3l1.8 5v4.2z"/>'
    + '<path d="M5 13.3h14M7 17.5v2M17 17.5v2M8 15.4h.01M16 15.4h.01"/>',
  walk: '<circle cx="13" cy="4.5" r="1.8"/><path d="M9 21l2.5-6.5-2-2.5 1-4.5 3 1.5 1.5 3 3 1M11.5 14.5l3 2.5.5 4M10.5 7.5L7 9.5v3"/>',

  // ---- actions
  refresh: '<path d="M20 12a8 8 0 0 1-14.3 4.9M4 12a8 8 0 0 1 14.3-4.9"/><path d="M18.5 3.5v4h-4M5.5 20.5v-4h4"/>',
  download: '<path fill="currentColor" fill-opacity=".16" d="M3 14.5V19a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4.5"/><path d="M12 2.5V15M6.9 9.85 12 15l5.1-5.15" stroke-width="2.5"/>',
  upload: '<path d="M12 15.5v-11M7.5 9L12 4.5 16.5 9M5 19.5h14"/>',
  search: '<circle cx="10.4" cy="10.4" r="7.4" fill="currentColor" fill-opacity=".09"/><path d="m15.9 16 5 5" stroke-width="2.45"/>',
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
  list: '<path fill="currentColor" fill-opacity=".13" d="M5 2.4h10l4.4 4.5v14.6H5Z"/><path d="M14.7 2.7v5h4M8.7 12h7m-7 4h5"/>',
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
