// Cognac Launcher — the shell (owner: FOUNDATION).
// Boots the page: asks GET /api/state, loads the page modules (web/js/pages/<id>.js), builds the navigation rail,
// routes by the address's hash (#/graphics, #/controls/keyboard), keeps the one event stream (/api/events) and fans
// it out to the pages (ctx.on), shows the global banners, the toasts, the background jobs and the confirm dialog,
// and applies the launcher's own look (state.appearance) when that module gives one. CONTRACT.md is the reference.
//
// A page module is `export default { id, title, icon, order, mount(el, ctx) { ...; return () => cleanup } }`.
// One that does not load (a syntax error, a missing file) shows its error in its own place; the others go on.

import { editTheme, renderStyle } from "./theme.js";
import { desktop, recordNotice } from "./desktop.js";
import api, { connectEvents } from "./api.js";
import * as ui from "./ui.js";
import fmt from "./format.js";
import { icon } from "./icons.js";
import { t, lang, setLanguage } from "./i18n.js";
import { start as keepEnglish } from "./english.js";

const { h } = ui;

/** The pages, in the order of the rail; a module's own title/icon/order win, these stand in when it fails. */
export const PAGES = [
  {id:"health", title:"Диагностика", icon:"shield-check", order:67},
  {id:"transfers", title:"Загрузки", icon:"download", order:69},
  {id:"releases", title:"Версии", icon:"layers", order:71},
  { id: "home", title: t("Play"), icon: "play", order: 10 },
  { id: "install", title: t("Installation"), icon: "folder", order: 14 },
  { id: "components", title: t("Components"), icon: "package", order: 15 },
  { id: "system", title: t("Hardware"), icon: "cpu", order: 16 },
  { id: "tuning", title: t("Settings picker"), icon: "target", order: 18 },
  { id: "graphics", title: t("Graphics"), icon: "sliders", order: 20 },
  { id: "shaders", title: t("Shaders"), icon: "shader", order: 25 },
  { id: "controls", title: t("Controls"), icon: "gamepad", order: 30 },
  { id: "mods", title: t("Mods"), icon: "puzzle", order: 40 },
  { id: "saves", title: t("Saves"), icon: "save", order: 50 },
  { id: "monitor", title: t("Monitoring"), icon: "activity", order: 60 },
  { id: "logs", title: t("Logs"), icon: "list", order: 65 },
  { id: "tools", title: t("Tools"), icon: "tools", order: 70 },
  { id: "storage", title: t("Storage"), icon: "hard-drive", order: 80 },
  { id: "settings", title: t("Settings"), icon: "settings", order: 90 },
  { id: "about", title: t("About"), icon: "info", order: 100 },
];
const FOOT_FROM = 90;           // pages of this order and later stand at the foot of the rail
const DEFAULT_PAGE = "home";
const APP_TITLE = "Cognac Launcher";
export const ACCENTS = ["cognac", "violet", "pink", "cyan", "green", "orange", "gold", "red", "blue"];
export const BACKGROUNDS = ["glow", "dusk", "plain", "image"];
const MODULE_NAMES = {
  transfers: t("Downloads"), components: t("Components"), runtimes: t("runtimes"),
  install: t("installation and folders"), config: t("graphics and launch command"), hardware: t("PC information"),
  runner: t("game launch"), controls: t("controls"), library: t("mods and saves"), maintenance: t("tools and storage"), shaders: t("Shaders"),
  appearance: t("appearance"), updates: t("updates"), tuning: t("settings picker"),
};
const TOAST_ICONS = { info: "info", ok: "check-circle", warn: "alert", bad: "x-circle" };
const TOASTS_SHOWN = 5;

const shell = {
  state: null,
  listeners: new Map(),         // topic -> Set of fn(data, event); "*" hears every topic
  pages: new Map(),             // id -> { id, title, icon, order, module, error }
  current: null,                // { id, el, scope, cleanup, rest }
  connection: "connecting",     // connecting | open | lost | refused | gone
  run: null,                    // the last "run" event
  sampleGame: undefined,        // whether the last "sample" saw a live game (its status file): any start's
  dismissed: new Set(),         // banners the user closed (by key and text)
  userNav: false,
  serial: 0,
};
const dom = {};

function message(err) {
  if (!err) {
    return t("Unknown error.");
  }
  return err.message ? String(err.message) : String(err);
}

function safe(fn, ...args) {
  try {
    return fn(...args);
  } catch (err) {
    console.error(err);
    return undefined;
  }
}

// ------------------------------------------------------------------ topics

function emit(topic, data, event) {
  for (const key of [topic, "*"]) {
    const set = shell.listeners.get(key);
    if (!set) {
      continue;
    }
    for (const fn of [...set]) {
      safe(fn, data, event || { topic, data });
    }
  }
}

function on(topic, fn) {
  if (!shell.listeners.has(topic)) {
    shell.listeners.set(topic, new Set());
  }
  shell.listeners.get(topic).add(fn);
  return () => {
    const set = shell.listeners.get(topic);
    if (set) {
      set.delete(fn);
    }
  };
}

// ------------------------------------------------------------------ state

let refreshing = null;
let refreshAgain = false;
let refreshTimer = 0;

/** Asks GET /api/state again; resolves with it (and every page hears "state"). */
function refresh() {
  if (refreshing) {
    refreshAgain = true;
    return refreshing;
  }
  refreshing = (async () => {
    try {
      do {
        refreshAgain = false;
        const next = await api.get("/api/state");
        shell.state = next;
        const runner = next && next.runner;
        if (runner && typeof runner.running === "boolean") {
          shell.run = null;
        }
        applyState();
        emit("state", next);
      } while (refreshAgain);
      return shell.state;
    } finally {
      refreshing = null;
    }
  })();
  return refreshing;
}

let noticesTimer = 0;

function scheduleRefresh() {
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => {
    refresh().catch((err) => console.warn("state:", message(err)));
  }, 150);
}

function applyState() {
  const state = shell.state || {};
  applyAppearance(state.appearance);
  renderBanners();
  if (shell.notices) {
    clearTimeout(noticesTimer);
    noticesTimer = setTimeout(shell.notices, 400);
  }
  renderStatus();
  renderVersion();
}

/**
 * The launcher's look from state.appearance (or a part of it, for a live preview on the Settings page):
 * { accent: one of ACCENTS, motion: "on"|"off", background: one of BACKGROUNDS, background_url: "/media/...",
 *   ui_scale: 0.8..1.5, compact: bool (the rail as icons only at any width) }. Unknown values are left as they are.
 */
export function applyAppearance(look) {
  if (!look || typeof look !== "object") {
    return;
  }
  const root = document.documentElement;
  if (typeof look.compact === "boolean") {
    root.dataset.rail = look.compact ? "compact" : "full";
  }
  if (ACCENTS.includes(look.accent)) {
    root.dataset.accent = look.accent;
  }
  renderStyle(look);
  if (look.motion === "on" || look.motion === "off") {
    root.dataset.motion = look.motion;
  } else if (typeof look.motion === "boolean") {
    root.dataset.motion = look.motion ? "on" : "off";
  }
  const image = document.querySelector(".app-bg__image");
  const url = typeof look.background_url === "string" && /^\/[A-Za-z0-9/_.?=&%-]*$/.test(look.background_url)
    ? look.background_url : null;
  if (look.background_choice==="banner") {
    root.dataset.background="studio";
  } else if (BACKGROUNDS.includes(look.background)) {
    root.dataset.background = look.background === "image" && !url ? "glow" : look.background;
  }
  if (image && "background_url" in look) {
    image.style.backgroundImage = url && look.background_choice!=="banner" ? `url("${url}")` : "";
  }
  const scale = Number(look.ui_scale);
  if (Number.isFinite(scale) && scale >= 0.8 && scale <= 1.5) {
    root.style.setProperty("--ui-scale", String(scale));
  }
}

// ------------------------------------------------------------------ the frame

function buildFrame() {
  dom.nav = h("nav", { class: "nav", "aria-label": t("Launcher sections") });
  dom.statusText = h("span", { class: "rail__status-text" });
  dom.status = h("div", { class: "rail__status", role: "status" }, h("span", { class: "rail__dot" }), dom.statusText);
  dom.version = h("button", { type:"button", class:"rail__version", title:"Обновления и версии",
    "aria-label":"Обновления и версии", onclick:()=>go("releases") });
  dom.rail = h("aside", { class: "rail", "aria-label": APP_TITLE },
    h("a", { class: "rail__brand", href: `#/${DEFAULT_PAGE}`, "aria-label": t`${APP_TITLE}: home` },
      icon("engine",{class:"rail__mark"}),
      h("span",{class:"rail__name"},h("strong",{},"Cognac"),h("span",{},"Engine"))),
    dom.nav,
    h("div", { class: "rail__foot" }, dom.status, dom.version));
  dom.banners = h("div", { class: "banners", "aria-live": "polite" });
  dom.notices = h("div", { class: "banners", "aria-live": "polite" });
  dom.host = h("div", { class: "page-host" });
  dom.main = h("main", { class: "main", id: "main", tabindex: "-1" }, dom.banners, dom.notices, dom.host);
  dom.bar = desktop({shell, api, go, on, renderNav, markNav, theme:()=>editTheme(api,refresh)});
  document.getElementById("app").replaceChildren(dom.rail, dom.bar, dom.main);
}

const extended = new Set(["install","logs","tools","health","storage","about","tuning"]);
function renderNav() {
  dom.nav.replaceChildren();
  dom.navItems = new Map();
  const full = document.documentElement.dataset.mode === "full";
  const groups = [
    ["Игра", ["home","saves","mods","controls"]],
    ["Движок", ["releases","transfers","components","graphics","shaders"]],
    ["Система", ["system","monitor","tuning","health"]],
    ["Инструменты", ["install","logs","tools","storage"]],
    ["", ["settings","about"]]
  ];
  for (const [name,ids] of groups) {
    const visible = ids.filter(id=>full||!extended.has(id)||id===shell.current?.id);
    if (!visible.length) continue;
    dom.nav.append(name ? h("div",{class:"nav-section"},name) : h("div",{class:"nav__gap"}));
    for (const id of visible) {
      const entry = shell.pages.get(id);
      if (!entry) continue;
    const badgeEl = h("span", { class: "nav__badge", hidden: true });
    const item = h("a", { class: "nav__item", href: `#/${entry.id}`, title: entry.title, "data-page": entry.id },
      icon(entry.icon), h("span", { class: "nav__label" }, entry.title), badgeEl);
    item.addEventListener("click", () => {
      shell.userNav = true;
    });
    dom.navItems.set(entry.id, { item, badgeEl });
    dom.nav.append(item);
    }
  }
}

function markNav(id) {
  if (!dom.navItems.has(id) || (document.documentElement.dataset.mode !== "full" &&
      [...dom.navItems.keys()].some(other=>other!==id && extended.has(other)))) renderNav();
  const entry = shell.pages.get(id);
  dom.bar.querySelector(".crumb").replaceChildren(...(entry?[icon(entry.icon),entry.title]:[]));
  dom.navItems.get(id)?.item.scrollIntoView({block:"nearest"});
  for (const [pageId, { item }] of dom.navItems) {
    if (pageId === id) {
      item.setAttribute("aria-current", "page");
    } else {
      item.removeAttribute("aria-current");
    }
  }
}

/** A small number or word on a page's item in the rail; null (or "") takes it away. tone: ok|warn|bad|undefined. */
function setBadge(pageId, value, tone) {
  const found = dom.navItems && dom.navItems.get(pageId);
  if (!found) {
    return;
  }
  const empty = value === null || value === undefined || value === "" || value === false;
  found.badgeEl.hidden = empty;
  found.badgeEl.textContent = empty ? "" : String(value);
  if (tone) {
    found.badgeEl.dataset.tone = tone;
  } else {
    delete found.badgeEl.dataset.tone;
  }
}

/** A game that runs but was not started from this window (the old launcher, a script): runner.other_game. */
function otherGame() {
  const runner = shell.state && shell.state.runner;
  return Boolean(runner && runner.other_game);
}

function runningNow() {
  if (shell.run && typeof shell.run.running === "boolean") {
    return shell.run.running || otherGame();
  }
  const runner = shell.state && shell.state.runner;
  if (!runner || typeof runner.running !== "boolean") {
    return null;
  }
  return runner.running || otherGame();
}

function renderStatus() {
  if (!dom.status) {
    return;
  }
  let state = "idle";
  let words = t("Launcher connected");
  if (shell.connection === "lost" || shell.connection === "refused" || shell.connection === "gone") {
    state = "offline";
    words = t("No connection to the launcher");
  } else if (shell.connection === "connecting") {
    words = t("Connecting…");
  } else {
    const running = runningNow();
    if (running === true) {
      state = "running";
      const own = (shell.run && shell.run.running) || (shell.state && shell.state.runner && shell.state.runner.running);
      words = own || !otherGame() ? t("Game running") : t("Game running (not from this window)");
    } else if (running === false) {
      words = lang==="ru" ? "Подключено" : "Connected";
    }
  }
  dom.status.dataset.state = state;
  dom.status.title = words;
  dom.statusText.textContent = words;
}

function renderVersion() {
  if (!dom.version) {
    return;
  }
  const app = (shell.state && shell.state.app) || {};
  dom.version.replaceChildren(icon("refresh"),h("span", {}, "Launcher v"+(app.version || fmt.DASH)),
    app.repo_commit ? h("span", { class: "mono", title: t("Repository commit") }, app.repo_commit) : "",icon("chevron-right"));
}

// ------------------------------------------------------------------ banners

function bannerList() {
  const list = [];
  const app = (shell.state && shell.state.app) || {};
  if (shell.connection === "lost") {
    list.push({ key: "connection", kind: "bad", title: t("No connection to the launcher"),
      text: t("The launcher's console window is closed or it is restarting. The page will reconnect by itself as soon as it answers.") });
  } else if (shell.connection === "refused") {
    list.push({ key: "connection", kind: "warn", title: t("The launcher was restarted"),
      text: t("This page is left over from a previous launch. Reload it to continue."),
      actions: ui.button({ label: t("Reload page"), icon: "refresh", size: "s", kind: "secondary",
        onClick: () => window.location.reload() }) });
  } else if (shell.connection === "gone") {
    list.push({ key: "connection", kind: "bad", title: t("The launcher is closed"),
      text: t("Run CognacLauncher.bat again: this page will reload by itself when it answers."),
      actions: ui.button({ label: t("Check"), icon: "refresh", size: "s", kind: "secondary", onClick: checkAlive }) });
  }
  if (app.can_run === false) {
    dom.bar.querySelector(".preview-mode").hidden = false;
    /* Preview mode is persistent in the header. */
    dom.bar.querySelector(".preview-mode").title = t("Preview mode: nothing is launched") + " · " + (
      t("The launcher was opened with --no-run. Launch buttons and tools answer with the command they would run, ")
        + t("and launch nothing.") + (app.isolated ? t(" Settings are kept in a separate folder: your files are not touched.") : ""));
  } else if (app.isolated) {
    list.push({ key: "isolated", kind: "info", title: t("Separate settings folder"),
      text: t("The launcher was opened with --settings-dir: your usual settings, saves and mods are not touched.") });
  }
  const broken = Object.entries(app.modules || {}).filter(([, status]) => status !== "ok");
  if (broken.length) {
    list.push({ key: "modules", kind: "bad", dismissible: true,
      title: broken.length === 1 ? t("Part of the launcher did not load") : t("Parts of the launcher did not load"),
      text: h("ul", {}, broken.map(([name, status]) => h("li", {},
        h("strong", {}, `${MODULE_NAMES[name] || name} `), h("span", { class: "mono" }, `(${name}): `),
        String(status).replace(/^error:\s*/, "")))) });
  }
  const stateErrors = Object.entries(app.state_errors || {});
  if (stateErrors.length) {
    list.push({ key: "state-errors", kind: "warn", dismissible: true, title: t("Not all information was received"),
      text: h("ul", {}, stateErrors.map(([name, error]) => h("li", {},
        h("strong", {}, `${MODULE_NAMES[name] || name}: `), String(error)))) });
  }
  const failedPages = [...shell.pages.values()].filter((entry) => entry.error);
  if (failedPages.length) {
    list.push({ key: "pages", kind: "warn", dismissible: true, title: t("Not all pages loaded"),
      text: failedPages.map((entry) => `${entry.title}: ${entry.error}`).join(" · ") });
  }
  return list;
}

function renderBanners() {
  if (!dom.banners) {
    return;
  }
  dom.banners.replaceChildren();
  for (const item of bannerList()) {
    const signature = `${item.key}|${item.text instanceof Node ? item.text.textContent : item.text}`;
    if (shell.dismissed.has(signature)) {
      continue;
    }
    dom.banners.append(ui.banner({
      kind: item.kind, title: item.title, text: item.text, actions: item.actions,
      onClose: item.dismissible ? () => shell.dismissed.add(signature) : undefined,
    }));
  }
}

// ------------------------------------------------------------------ toasts and jobs (the floating stack)

function syncStack() {
  const stack = dom.stack;
  if (!stack) {
    return;
  }
  const want = stack.childElementCount > 0;
  if (stack.popover !== undefined && typeof stack.showPopover === "function") {
    const isOpen = stack.matches(":popover-open");
    if (want && !isOpen) {
      stack.showPopover();
    } else if (!want && isOpen) {
      stack.hidePopover();
    }
  } else {
    stack.classList.toggle("is-open", want);
  }
}

/** A dialog went up: the stack is shown again so that it stays above it (the top layer keeps the newest on top). */
function raiseStack() {
  const stack = dom.stack;
  if (stack && typeof stack.showPopover === "function" && stack.matches(":popover-open")) {
    stack.hidePopover();
    stack.showPopover();
  }
}

function leave(el) {
  if (!el.isConnected || el.classList.contains("is-leaving")) {
    return;
  }
  el.classList.add("is-leaving");
  const quick = document.documentElement.dataset.motion === "off"
    || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  setTimeout(() => {
    el.remove();
    syncStack();
  }, quick ? 0 : 220);
}

/** A short note in the corner. kind: info | ok | warn | bad. Returns a function that takes it away. */
export function toast(textValue, kind = "info", options = {}) {
  if(typeof textValue==="string") recordNotice(textValue,kind);
  const tone = TOAST_ICONS[kind] ? kind : "info";
  let timer = 0;
  const el = h("div", { class: "toast", "data-kind": tone, role: tone === "bad" ? "alert" : "status" },
    h("span", { class: "toast__icon" }, icon(TOAST_ICONS[tone])),
    h("div", { class: "toast__text" }, String(textValue ?? "")),
    ui.iconButton({ icon: "x", label: t("Close notification"), size: "s", onClick: () => dismiss() }));
  const dismiss = () => {
    clearTimeout(timer);
    leave(el);
  };
  const wait = Number.isFinite(options.timeout) ? options.timeout : (tone === "bad" ? 9000 : 5000);
  const arm = (ms) => {
    clearTimeout(timer);
    if (ms > 0) {
      timer = setTimeout(dismiss, ms);
    }
  };
  el.addEventListener("mouseenter", () => clearTimeout(timer));
  el.addEventListener("mouseleave", () => arm(2500));
  el.addEventListener("focusin", () => clearTimeout(timer));
  dom.stack.append(el);
  const toasts = [...dom.stack.querySelectorAll(".toast:not(.is-leaving)")];
  for (const old of toasts.slice(0, Math.max(0, toasts.length - TOASTS_SHOWN))) {
    leave(old);
  }
  syncStack();
  raiseStack();
  arm(wait);
  return dismiss;
}

const jobCards = new Map();

function jobWords(job) {
  if(job.name==="updates"&&job.state!=="failed"&&job.state!=="cancelled"&&job.text){
    try{
      const info=JSON.parse(job.text);
      if(info.label)return info.label+(info.speed?" · "+fmt.bytes(info.speed)+"/s":"");
    }catch{/* Older workers send a plain description. */}
  }
  if (job.state === "failed") {
    return job.error || t("Failed.");
  }
  if (job.state === "cancelled") {
    return t("Cancelled.");
  }
  if (job.state === "done") {
    return job.text || t("Done.");
  }
  if (job.cancel_requested) {
    return t("Cancelling…");
  }
  return job.text || t("Running…");
}

function onJob(job) {
  if (!job || typeof job.id !== "string" || job.quiet) {
    return;
  }
  let card = jobCards.get(job.id);
  if (!card) {
    if (job.state !== "running") {
      return;     // a job that ended before this page saw it run: its page shows its result
    }
    const titleEl = h("div", { class: "job-card__title" });
    const textEl = h("div", { class: "job-card__text" });
    const bar = ui.progress({ size: "s" });
    const cancel = ui.iconButton({ icon: "x", label: t("Cancel"), size: "s", onClick: () =>
      api.post(`/api/jobs/${job.id}/cancel`, {}) });
    const close = ui.iconButton({ icon: "x", label: t("Hide"), size: "s", onClick: () => {
      jobCards.delete(job.id);
      leave(el);
    } });
    const el = h("div", { class: "job-card", role: "status", "aria-live": "polite" }, titleEl,
      h("div", { class: "row" }, cancel, close), textEl, bar);
    card = { el, titleEl, textEl, bar, cancel, close, timer: 0 };
    jobCards.set(job.id, card);
    dom.stack.append(el);
    syncStack();
  }
  card.el.dataset.state = job.state;
  card.titleEl.textContent = job.title || job.name || t("Job");
  card.textEl.textContent = jobWords(job);
  card.textEl.title = card.textEl.textContent;
  const running = job.state === "running";
  card.cancel.hidden = !running;
  card.cancel.disabled = Boolean(job.cancel_requested);
  card.close.hidden = running;
  const share = Number.isFinite(job.done) && Number.isFinite(job.total) && job.total > 0 ? job.done / job.total : null;
  card.bar.set({
    value: running ? share : 1,
    text: running && share !== null ? `${Math.round(share * 100)} %` : "",
    tone: job.state === "failed" ? "bad" : job.state === "cancelled" ? "quiet" : job.state === "done" ? "ok" : null,
  });
  if (!running && job.state !== "failed" && !card.timer) {
    card.timer = setTimeout(() => {
      jobCards.delete(job.id);
      leave(card.el);
    }, 6000);
  }
}

/**
 * Follows a background job until it ends: onUpdate(job) for each change; resolves with the job as it ended
 * ({ state: "done"|"failed"|"cancelled", result, error, ... }), or { state: "unknown" } when the launcher no longer
 * knows it.
 */
function trackJob(id, onUpdate) {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (job) => {
      if (settled || !job) {
        return;
      }
      if (typeof onUpdate === "function") {
        safe(onUpdate, job);
      }
      if (job.state !== "running") {
        settled = true;
        off();
        resolve(job);
      }
    };
    const off = on("job", (job) => {
      if (job && job.id === id) {
        finish(job);
      }
    });
    api.get(`/api/jobs/${encodeURIComponent(id)}`).then(finish, (err) => {
      if (!settled) {
        settled = true;
        off();
        resolve({ id, state: "unknown", error: message(err) });
      }
    });
  });
}

// ------------------------------------------------------------------ the event stream

let aliveTimer = 0;

async function checkAlive() {
  const alive = await api.alive();
  if (alive) {
    shell.connection = "refused";     // a launcher answers, but not the one this page came from
    clearInterval(aliveTimer);
    aliveTimer = 0;
  } else {
    shell.connection = "gone";
    if (!aliveTimer) {
      aliveTimer = setInterval(checkAlive, 5000);
    }
  }
  renderStatus();
  renderBanners();
}

/**
 * A Windows notification for the end of a long shader compile (topic "appearance-notify", which appearance.py
 * publishes only while its notify_shaders preference is on): shown when this window is hidden or not in front and
 * the browser of the window has the user's permission (asked on the Settings page). The toast in the window comes
 * from the same event by itself.
 */
function notifyWindows(data) {
  const look = (shell.state && shell.state.appearance) || {};
  if (!data || typeof data.title !== "string" || look.notify_shaders === false) {
    return;
  }
  if (typeof Notification !== "function" || Notification.permission !== "granted") {
    return;
  }
  if (!document.hidden && document.hasFocus()) {
    return;
  }
  try {
    const note = new Notification(data.title, { body: String(data.text || ""), icon: "/img/cognac-256.png",
      tag: "cognac-shaders" });
    note.addEventListener("click", () => {
      window.focus();
      note.close();
    });
  } catch (err) {
    console.warn("notification:", message(err));
  }
}

function handleEvent(event) {
  const { topic, data } = event;
  if (topic === "toast" && data) {
    toast(data.text, data.kind);
  } else if (topic === "appearance-notify") {
    notifyWindows(data);
  } else if (topic === "job") {
    onJob(data);
  } else if (topic === "run") {
    shell.run = data && typeof data === "object" ? data : null;
    renderStatus();
  } else if (topic === "sample") {
    // A game started elsewhere sends no "run" event; the sampler sees its status file. When a game appears or goes
    // there, the state is asked again, and the rail reads runner.other_game from it.
    const gameNow = Boolean(data && data.game);
    if (shell.sampleGame !== undefined && gameNow !== shell.sampleGame) {
      scheduleRefresh();
    }
    shell.sampleGame = gameNow;
  } else if (topic === "changed" || topic === "lost") {
    scheduleRefresh();
  }
  emit(topic, data, event);
}

function connect() {
  shell.events = connectEvents({
    open() {
      const before = shell.connection;
      shell.connection = "open";
      renderStatus();
      renderBanners();
      emit("connection", { state: "open" });
      if (before !== "connecting") {
        scheduleRefresh();      // events may have been missed meanwhile
      }
    },
    event: handleEvent,
    down(reason) {
      if (reason === "refused") {
        shell.events.close();
        checkAlive();
      } else {
        shell.connection = "lost";
        renderStatus();
        renderBanners();
      }
      emit("connection", { state: reason });
    },
  });
}

// ------------------------------------------------------------------ pages

function parseHash() {
  const parts = window.location.hash.replace(/^#\/?/, "").split("/").filter(Boolean);
  const first = parts[0] || "";
  if (shell.pages.has(first)) {
    return { id: first, rest: parts.slice(1) };
  }
  return { id: DEFAULT_PAGE, rest: [] };
}

/** Opens a page: go("graphics"), go("controls", ["keyboard"]). */
function go(pageId, rest = []) {
  shell.userNav = true;
  const hash = `#/${[pageId, ...rest].map((part) => encodeURIComponent(part)).join("/")}`;
  if (window.location.hash === hash) {
    route();
  } else {
    window.location.hash = hash;
  }
}

function route() {
  const { id, rest } = parseHash();
  if (shell.current && shell.current.id === id && id !== "home") {
    shell.current.rest = rest;
    emit("route", { page: id, rest });
    shell.userNav = false;
    return;
  }
  show(id, rest);
}

function makeScope(entry) {
  const offs = new Set();
  const timers = new Set();
  const controller = new AbortController();
  const scope = {
    dispose() {
      for (const off of offs) {
        off();
      }
      offs.clear();
      for (const timer of timers) {
        clearInterval(timer);
      }
      timers.clear();
      controller.abort();
    },
  };
  scope.ctx = Object.freeze({
    page: entry.id,
    api,
    ui,
    fmt,
    icon,
    on(topic, fn) {
      const off = on(topic, fn);
      offs.add(off);
      return () => {
        off();
        offs.delete(off);
      };
    },
    state: () => shell.state,
    refresh,
    toast,
    confirm: ui.confirm,
    go,
    route: () => (shell.current && shell.current.scope === scope ? shell.current.rest.slice() : []),
    setRoute(rest = []) {
      if (!shell.current || shell.current.scope !== scope) {
        return;
      }
      shell.current.rest = rest.slice();
      const hash = `#/${[entry.id, ...rest].map((part) => encodeURIComponent(part)).join("/")}`;
      window.history.replaceState(null, "", hash);
    },
    badge: setBadge,
    trackJob,
    every(ms, fn) {
      const timer = setInterval(() => safe(fn), Math.max(250, ms));
      timers.add(timer);
      return () => {
        clearInterval(timer);
        timers.delete(timer);
      };
    },
    signal: controller.signal,
    applyAppearance,
    connected: () => shell.connection === "open",
  });
  return scope;
}

function unmount(current) {
  if (typeof current.cleanup === "function") {
    safe(current.cleanup);
  }
  current.scope.dispose();
  // The page's dialogs live on <body>: one left open would stay over the next page. Closing one resolves its
  // promise as Esc does (ui.modal listens for "close"). The shell opens no dialog of its own.
  for (const dialog of document.querySelectorAll("dialog.modal")) {
    if (dialog.open) {
      safe(() => dialog.close());
    }
  }
}

function pageError(entry, title, err) {
  return [ui.pageHeader({ title: entry.title }), ui.banner({ kind: "bad", title, text: message(err) })];
}

async function show(id, rest) {
  if (shell.current) {
    unmount(shell.current);
  }
  const entry = shell.pages.get(id);
  const el = h("div", { class: `page page-${id}`, "data-page": id });
  dom.host.replaceChildren(el);
  const scope = makeScope(entry);
  shell.current = { id, el, scope, cleanup: null, rest };
  markNav(id);
  document.title = `${entry.title} — ${APP_TITLE}`;
  dom.main.scrollTop = 0;
  let mountedOK=false;
  const byUser = shell.userNav;
  shell.userNav = false;
  if (entry.error) {
    el.append(...pageError(entry, t("The page did not load"), entry.error));
  } else {
    try {
      let mounted;
      if (!entry.module) {
        const file = id==="home" && (!rest.length || rest[0]==="editions") ? "overview" : id;
        const mod = await import('./pages/' + file + '.js');
        if (scope.ctx.signal.aborted) return;
        if (id !== "home") entry.module=mod.default;
        if (file==="overview") el.classList.add("page-overview");
        mounted=mod.default;
      }
      let cleanup = (entry.module || mounted).mount(el, scope.ctx);
      if (cleanup && typeof cleanup.then === "function") {
        cleanup = await cleanup;
      }
      mountedOK=true;
      if (typeof cleanup === "function") {
        if (shell.current && shell.current.scope === scope) {
          shell.current.cleanup = cleanup;
        } else {
          safe(cleanup);     // the page was left while it was still mounting
        }
      }
    } catch (err) {
      if (scope.ctx.signal.aborted) return;
      console.error(err);
      if (shell.current && shell.current.scope === scope) {
        el.replaceChildren(...pageError(entry, t("The page did not open"), err));
      }
    }
  }
  if(mountedOK && !scope.ctx.signal.aborted)window.cognacDesktop?.mounted?.();
  if (byUser && shell.current && shell.current.scope === scope) {
    const heading = el.querySelector("h1");
    if (heading) {
      heading.tabIndex = -1;
      heading.focus({ preventScroll: true });
    }
  }
}

async function loadPages() {
  const titles={home:"Играть",monitor:"Мониторинг",system:"Мой ПК",tuning:"Подбор настроек",settings:"Настройки",install:"Установка",storage:"Хранилище",about:"О программе"};
  for(const page of PAGES) shell.pages.set(page.id, {...page,
    title: lang==="ru" ? titles[page.id] || page.title :
      ({system:"My PC",monitor:"Performance",releases:"Versions",transfers:"Downloads",health:"Diagnostics"}[page.id]||page.title),
    icon:page.icon, module:null, error:null});
}

// ------------------------------------------------------------------ boot

function bootError(err) {
  const box = document.getElementById("boot");
  if (!box) {
    return;
  }
  const stale = err && err.status === 403;
  box.replaceChildren(
    h("img", { class: "boot__mark", src: "/img/logo.svg", alt: "" }),
    h("h1", { class: "page-header__title" }, stale ? t("The page is out of date") : t("The launcher is not responding")),
    h("p", { class: "boot__text" }, stale
      ? t("The launcher was restarted after this page was opened. Reload it.")
      : message(err)),
    ui.button({ label: t("Reload"), icon: "refresh", kind: "primary", onClick: () => window.location.reload() }));
}

async function boot() {
  ui.setErrorHandler((err) => toast(message(err), "bad"));
  dom.stack = document.getElementById("float-stack");
  document.addEventListener("cognac:layer", raiseStack);
  const skip = document.getElementById("skip-link");
  if (skip) {
    skip.addEventListener("click", () => dom.main && dom.main.focus());
  }
  let state;
  try {
    [state] = await Promise.all([api.get("/api/state"), loadPages()]);
  } catch (err) {
    bootError(err);
    return;
  }
  // The language the launcher keeps (appearance.json) wins over this page's own: each launcher run serves the page
  // from a new address, whose storage starts empty.
  const kept = state && state.app && state.app.language;
  if (kept && kept !== lang && setLanguage(kept)) {
    window.location.reload();
    return;
  }
  keepEnglish();
  shell.state = state;
  buildFrame();
  import("./cognac.js").then((m) => {
    m.autoUpdate(dom.main, api, ui, false, on);
    // What must be said before a start and after a run (a chosen upscaler whose library is missing, a start that
    // failed with an experimental feature on): on every page, asked again whenever the state was.
    shell.notices = () => m.notices(dom.notices, api, ui, (page) => go(page));
  }).catch(ui.report);
  renderNav();
  applyState();
  let starting=false;
  window.cognacDesktop?.onPlay?.(async()=>{
    if(starting || runningNow())return;
    starting=true;
    try{
      const result=await api.post("/api/runner/play",{});
      if(!result.preview)go("home",["session"]);
    }catch(error){go("home");toast(message(error),"bad");}
    finally{starting=false;}
  });
  window.addEventListener("hashchange", route);
  connect();
  route();
  api.get("/api/jobs").then((data) => {
    for (const job of (data && data.jobs) || []) {
      onJob(job);
    }
  }, () => {});
}

boot();
