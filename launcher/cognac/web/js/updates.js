// Cognac Launcher: updates of the launcher and of the Cognac runtime, from the signed manifests of
// the GitHub releases (backend/updates.py). Three parts:
//
//   autoUpdate(main, api, ui)      the banner at the top of the page when a release is newer than what is installed
//                                  (asked of the backend at start and every ten minutes: the backend checks GitHub)
//   updateCentre(el, ctx)          the Components page's section: versions, settings, every action
//   runUpdate(...)                 an installation's progress: download (percent, speed, size, time left),
//                                  integrity check, unpacking, installation, the result
//   formerCard(main, api, ui)      once, beside a VictoriaEngine (launcher 1.3.0): the offer to take its saves over
//
// The page never asks GitHub itself and never installs anything the backend did not verify (size, SHA-256, the
// manifest's Ed25519 signature).
import { words as w } from "./presets.js";
import { t, lang } from "./i18n.js";
import fmt from "./format.js";

const FIRST_LOOK_MS = 6500;         // fallback if the event stream is still connecting
const LOOK_MS = 2 * 60 * 1000;     // the page asks the backend (no network) this often
const JOB_MS = 400;
const SNOOZE_HOURS = 24;

let looking = null;
const listeners = new Set();

/** The release's list of changes in the interface's language. */
function changesOf(release) {
  const changes = (release && release.changes) || {};
  const list = lang === "ru" && changes.ru?.length ? changes.ru : changes.en?.length ? changes.en : changes.ru;
  return Array.isArray(list) ? list : [];
}

function kindText(kind) {
  return {
    official: t("published Cognac build"),
    local: t("local Cognac build"),
    foreign: t("another runtime (never replaced)"),
    missing: t("not installed"),
  }[kind] || kind;
}

/** What "Update and restart" installs for this status: "all", "runtime", "launcher" or null. */
function updateTarget(s) {
  const launcher = s.launcher.available && s.launcher.can_update;
  const runtime = s.runtime.available && s.runtime.compatible && (s.runtime.kind === "official" || s.runtime.kind === "local");
  if (launcher && (runtime || (s.runtime.available && s.runtime.kind !== "missing" && !s.runtime.compatible))) {
    return "all";
  }
  if (launcher) {
    return "launcher";
  }
  return runtime ? "runtime" : null;
}

function downloadSize(s, what) {
  let size = 0;
  if ((what === "all" || what === "launcher") && s.launcher.available) {
    size += s.launcher.size || 0;
  }
  if ((what === "all" || what === "runtime" || what === "install-runtime") && s.runtime.available && s.runtime.compatible) {
    size += s.runtime.size || 0;
  }
  return size;
}

function versionsBlock(h, s) {
  const rows = [];
  if (s.launcher.available) {
    rows.push(h("li", {}, t`Launcher ${s.launcher.current} → ${s.launcher.latest}`));
  }
  if (s.runtime.available && s.runtime.kind !== "missing") {
    rows.push(h("li", {}, t`Runtime ${s.runtime.current || "?"} → ${s.runtime.latest}`));
  }
  return h("ul", { class: "ve-versions" }, rows);
}

function notices(h, s, what) {
  const out = [];
  if (s.launcher.available && !s.launcher.can_update && s.launcher.reason) {
    out.push(h("small", { class: "ve-flag warn" }, s.launcher.reason));
  }
  if (s.runtime.available && !s.runtime.compatible) {
    out.push(h("small", { class: "ve-flag note" }, what === "all"
      ? t("The runtime needs the new launcher: it is offered right after the restart.")
      : t("The runtime needs a newer launcher: update the launcher first.")));
  }
  if (s.runtime.available && s.runtime.needs_consent && what !== "launcher") {
    out.push(h("small", { class: "ve-flag warn" },
      t("The installed runtime is a local build: it is replaced only with your consent, and kept in a backup.")));
  }
  if (!s.keys) {
    out.push(h("small", { class: "ve-flag warn" }, t("No update signing key is configured: updates cannot be installed.")));
  }
  return out;
}

/** The modal with the whole list of changes. */
export function whatsNew(ui, s) {
  const { h } = ui;
  const list = changesOf(s.release);
  const body = [
    versionsBlock(h, s),
    list.length ? h("ul", { class: "ve-changes" }, list.map((line) => h("li", {}, line)))
      : h("p", {}, t("The release lists no changes.")),
  ];
  if (s.release && s.release.released) {
    body.push(h("small", {}, t`Released ${fmt.date(Date.parse(s.release.released) / 1000)}`));
  }
  if (s.release && s.release.notes_url && !window.cognacDesktop) {
    body.push(h("p", {}, h("a", { href: s.release.notes_url, target: "_blank", rel: "noopener noreferrer" },
      t("Release notes on GitHub"))));
  }
  const m = ui.modal({ title: t`What's new in Cognac ${s.release ? s.release.tag : ""}`, body,
    actions: [{ label: t("Close"), value: "close" }] });
  m.open();
  return m;
}

/** Asks consent where the backend needs it, then starts the job and shows its progress in `place`. */
export async function runUpdate(api, ui, place, s, what) {
  let consent = false;
  if (s.runtime.needs_consent && (what === "all" || what === "runtime" || what === "repair")) {
    consent = await ui.confirm({
      title: t("Replace the local runtime build?"),
      text: t`The runtime in ${s.runtime.path} is a Cognac build made locally (its program differs from every published build). The update replaces its files and keeps the old ones in a backup, from where "Roll back" returns them. Your settings, saves, caches and logs stay.`,
      confirmLabel: t("Replace"),
      danger: true,
    });
    if (!consent) {
      return null;
    }
  }
  if (what === "rollback") {
    const ok = await ui.confirm({
      title: t("Return to the previous runtime?"),
      text: t`The runtime files are replaced with the backup ${(s.runtime.rollback && s.runtime.rollback.name) || ""}. The current ones are kept in a backup of their own.` + w(" Automatic installation will be turned off."," Автоустановка обновлений будет отключена."),
      confirmLabel: t("Roll back"),
    });
    if (!ok) {
      return null;
    }
  }
  const { job } = await api.post("/api/updates/apply", { what, consent });
  return followJob(api, ui, place, job);
}

function stageText(info) {
  if (!info) {
    return t("Starting…");
  }
  const part = info.what === "launcher" ? t("Launcher") : info.what === "runtime" ? t("Runtime") : "";
  return part ? `${part}: ${info.label}` : info.label;
}

/** Polls the job, drawing its progress and at the end view(ui, job) into `place`; resolves with the last snapshot. */
export function followJob(api, ui, place, id, view = resultView) {
  const { h } = ui;
  const bar = ui.progress({ label: t("Starting…") });
  const detail = h("small", { class: "ve-update__detail", "aria-live": "polite" });
  place.replaceChildren(bar, detail);
  return new Promise((resolve) => {
    const tick = async () => {
      let job;
      try {
        job = await api.get(`/api/jobs/${encodeURIComponent(id)}`);
      } catch (err) {
        // The launcher restarting itself answers nothing: that is the end of a launcher update.
        detail.textContent = t("The launcher is restarting…");
        setTimeout(tick, 1500);
        return;
      }
      let info = null;
      try {
        info = job.text ? JSON.parse(job.text) : null;
      } catch {
        info = { label: job.text };
      }
      const known = Number.isFinite(job.done) && Number.isFinite(job.total) && job.total > 0;
      bar.set({ label: stageText(info), done: known ? job.done : null, total: known ? job.total : null });
      if (info && info.stage === "download" && known) {
        const parts = [t`${fmt.bytes(job.done)} of ${fmt.bytes(job.total)}`];
        if (Number.isFinite(info.speed) && info.speed > 0) {
          parts.push(t`${fmt.bytes(info.speed)}/s`);
        }
        if (Number.isFinite(info.eta)) {
          parts.push(t`≈ ${fmt.duration(info.eta)} left`);
        }
        detail.textContent = parts.join(" · ");
      } else {
        detail.textContent = "";
      }
      if (job.state === "running") {
        setTimeout(tick, JOB_MS);
        return;
      }
      place.replaceChildren(view(ui, job));
      notify();
      resolve(job);
    };
    tick();
  });
}

function resultView(ui, job) {
  const { h } = ui;
  if (job.state === "failed" || job.state === "cancelled") {
    return h("div", { class: "ve-copy" },
      h("strong", {}, job.state === "cancelled" ? t("The update was cancelled.") : t("The update did not finish.")),
      h("small", { class: "ve-flag warn" }, job.error || t("Unknown error")),
      h("small", {}, t("The installed version was kept or restored from its backup.")));
  }
  const r = job.result || {};
  const rt = r.runtime;
  const lines = [];
  if (rt && Array.isArray(rt.damaged)) {           // repair: {damaged: [names], repaired: n}
    lines.push(h("small", {}, rt.damaged.length ? t`Repaired files: ${rt.repaired}`
      : t("Every runtime file matches its package.")));
  } else if (rt && rt.backup) {                     // install: {from, to, backup, ...}
    lines.push(h("small", {}, t`Runtime ${rt.from || "—"} → ${rt.to}` + " · " + t`backup: ${rt.backup}`));
  } else if (rt && rt.to) {                         // rollback: {from, to, version}
    lines.push(h("small", {}, t`Runtime returned to ${rt.version || rt.to}`));
  }
  if (r.launcher && r.launcher.restarting) {
    lines.push(h("strong", {}, t`The launcher restarts as ${r.launcher.to}. This window closes by itself.`));
    setTimeout(() => window.close(), 2500);
  }
  return h("div", { class: "ve-copy" }, h("strong", {}, t("Done.")), lines);
}

function notify() {
  for (const fn of listeners) {
    try {
      fn();
    } catch {
      // a closed page's listener
    }
  }
}

function actionText(s, what) {
  if (what === "runtime") return "Обновить City до " + s.runtime.latest;
  return "Обновить до " + s.launcher.latest;
}

export function announcement(s) {
  if (s.launcher?.available) return "Вышло обновление Cognac " + s.launcher.latest;
  if (s.runtime?.available && s.runtime.kind !== "missing") return "Вышло обновление City " + s.runtime.latest;
  return "";
}

/** The banner: shown when something newer is installable and the user has not put it off. */
function drawBanner(main, api, ui, s) {
  const { h } = ui;
  const previous = main.querySelector(".release-prompt");
  if (previous?.dataset.running === "true") return previous;
  const what = updateTarget(s);
  const title = announcement(s);
  if (!title || s.snoozed || s.busy || !s.release) {
    previous?.remove();
    return null;
  }
  const identity = JSON.stringify([s.snooze_key,what,s.launcher.current,s.runtime.current,s.runtime.kind,s.keys]);
  if (previous?.dataset.identity === identity) return previous;
  previous?.remove();
  const size = downloadSize(s, what || "all");
  const body = h("div", { class: "ve-update__body" });
  const detail = [s.launcher.available ? "Лаунчер " + s.launcher.current + " → " + s.launcher.latest : "",
    s.runtime.available && s.runtime.kind !== "missing" ? "City " + (s.runtime.current || "—") + " → " + s.runtime.latest : "",
    size ? fmt.bytes(size) : "", what && what !== "runtime" ? "С перезапуском" : ""].filter(Boolean).join(" · ");
  const panel = h("section", { class: "ve-panel ve-update release-prompt", role: "status" },
    h("div", {class:"release-copy"}, h("strong", {}, title), h("small", {}, detail), notices(h, s, what)),body);
  panel.dataset.identity = identity;
  const actions = h("div", { class: "ve-update__actions" },
    ui.button({ label: "Что нового", size: "s", onClick: () => whatsNew(ui, s) }),
    ui.button({ label: "Позже", size: "s", onClick: async () => {
      try {
        await api.post("/api/updates/snooze", { key: s.snooze_key, hours: SNOOZE_HOURS });
        panel.remove();
      } catch (e) {
        body.textContent=e.message;
      }
    } }),
    what && s.keys ? ui.button({ label: actionText(s, what),
      kind: "primary", onClick: async () => {
        actions.hidden = true;
        panel.dataset.running = "true";
        try {
          const job = await runUpdate(api, ui, body, s, what);
          if (!job || job.state !== "done") actions.hidden = false;
          else if (what === "runtime") panel.remove();
        } catch (err) {
          actions.hidden = false;
          body.replaceChildren(h("small", { class: "ve-flag warn" }, err.message || String(err)));
        } finally {
          panel.dataset.running = "false";
        }
      } }) : null);
  panel.append(actions);
  main.prepend(panel);
  return panel;
}

/** The result of an update the launcher's restart reported (the worker's file), once. */
function drawLastResult(main, api, ui, s) {
  const r = s.last_result;
  if (!r || main.querySelector(".ve-update-result")) {
    return;
  }
  const { h } = ui;
  const ok = r.ok && !r.rolled_back;
  const panel = h("section", { class: ["ve-panel", "ve-update", "ve-update-result"], role: "status" },
    h("div", { class: "ve-copy" },
      h("strong", {}, ok ? t`The launcher was updated: ${r.from} → ${r.to}` : t`The launcher update to ${r.to || "?"} did not finish`),
      !ok ? h("small", { class: "ve-flag warn" }, r.error || t("Unknown error")) : null,
      r.rolled_back ? h("small", {}, t`Version ${r.from} was restored from its backup.`) : null),
    ui.button({ label: t("OK"), size: "s", onClick: async () => {
      panel.remove();
      try {
        await api.post("/api/updates/forget-result", {});
      } catch {
        // shown again next start
      }
    } }));
  main.prepend(panel);
}

function formerResult(ui, job) {
  const { h } = ui;
  if (job.state !== "done") {
    return h("div", { class: "ve-copy" },
      h("strong", {}, job.state === "cancelled" ? t("Cancelled.") : t("The saves were not taken over.")),
      job.error ? h("small", { class: "ve-flag warn" }, job.error) : null,
      h("small", {}, t("The old folder is as it was.")));
  }
  const r = job.result || {};
  return h("div", { class: "ve-copy" },
    h("strong", {}, t`Saves, settings, mods and cache were taken over: ${r.files} files.`),
    (r.settings || []).length ? h("small", {}, t`The new runtime does not take these old values, its own defaults stay: ${r.settings.join(", ")}.`) : null,
    h("small", {}, t("Start the game and look whether your saves are there. After that the old folder can be deleted.")));
}

/** The first start beside a VictoriaEngine (launcher 1.3.0, runtime 1.3.1.5, which this launcher does not start): one
 *  card that takes its saves, settings, mods and cache over (backend/install.py), for this time or for good declined. */
async function formerCard(main, api, ui) {
  let s;
  try {
    s = await api.get("/api/install/former");
  } catch {
    return;             // asked again at the next start
  }
  if (main.querySelector(".ve-former") || (!s.found && !s.job)) {
    return;
  }
  const { h } = ui;
  const body = h("div", { class: "ve-update__body" });
  const actions = h("div", { class: "ve-update__actions" });
  const question = [
    h("small", {}, t("Take over its saves, settings, mods and cache? The old folder is only read and stays as it is.")),
    h("small", {}, t("Do it before the first game: after that the new runtime has saves of its own, and two sets are never mixed."))];
  const panel = h("section", { class: "ve-panel ve-update ve-former", role: "status" },
    h("div", { class: "ve-copy" },
      h("strong", {}, t("A former VictoriaEngine was found")),
      s.found ? h("small", { class: "mono selectable" }, s.found) : null,
      ...question),
    body, actions);
  const offer = () => actions.replaceChildren(
    ui.button({ label: t("Do not offer again"), size: "s", onClick: async () => {
      panel.remove();
      await api.post("/api/install/former/decline", { source: s.found }).catch(ui.report);
    } }),
    ui.button({ label: t("Later"), size: "s", onClick: () => panel.remove() }),
    ui.button({ label: t("Take over"), kind: "primary", onClick: take }));
  async function take() {
    actions.replaceChildren();
    try {
      await follow((await api.post("/api/install/former/take", { confirm: true, source: s.found })).job);
    } catch (err) {
      body.replaceChildren(h("small", { class: "ve-flag warn" }, err.message || String(err)));
      offer();
    }
  }
  async function follow(job) {
    actions.replaceChildren(ui.button({ label: t("Cancel"), size: "s",
      onClick: () => api.post(`/api/jobs/${encodeURIComponent(job)}/cancel`, {}).catch(ui.report) }));
    const ended = await followJob(api, ui, body, job, formerResult);
    if (ended.state === "done" || !s.found) {
      question.forEach((line) => line.remove());
      actions.replaceChildren(ui.button({ label: t("OK"), size: "s", onClick: () => panel.remove() }));
    } else {
      offer();
    }
  }
  main.prepend(panel);
  if (s.job) {
    follow(s.job);      // started before this page was opened
  } else {
    offer();
  }
}

/** The banner's loop (app.js calls it once at start; the Components page with manual=true to check now). */
export async function autoUpdate(main, api, ui, manual = false, on = null) {
  const look = async (check) => {
    let s;
    try {
      s = check ? await api.post("/api/updates/check", {}) : await api.get("/api/updates/status");
    } catch (err) {
      if (check) {
        throw err;
      }
      return null;
    }
    drawLastResult(main, api, ui, s);
    drawBanner(main, api, ui, check ? { ...s, snoozed: false } : s);
    return s;
  };
  if (manual) {
    const s = await look(true);
    if (s.error) {
      return s.error;
    }
    return s.launcher.available || s.runtime.available ? t`Available: ${s.release ? s.release.tag : ""}`
      : t`Up to date: launcher ${s.launcher.current}, runtime ${s.runtime.current || "—"}`;
  }
  if (looking) {
    return null;
  }
  looking = true;
  const present = s => {
    drawBanner(main, api, ui, s);
    notify();
  };
  if (on) on("updates", present);
  window.addEventListener("ce:release-status", e => present(e.detail));
  formerCard(main, api, ui);
  setTimeout(function again() {
    look(false).finally(() => setTimeout(again, LOOK_MS));
  }, FIRST_LOOK_MS);
  look(false);
  return null;
}

/** Nodes for replaceChildren(), which writes null as "null" and an array as its text: flat, without the gaps. */
function nodes(...items) {
  return items.flat(Infinity).filter((item) => item !== null && item !== undefined && item !== false);
}

function ago(seconds) {
  return Number.isFinite(seconds) ? fmt.ago(seconds) : t("never");
}

/** The Components page's update centre. */
export function updateCentre(el, ctx, onStatus) {
  const { api, ui } = ctx;
  const { h } = ui;
  const box = h("section", { class: "ve-panel ve-updates" });
  const work = h("div", { class: "ve-update__body" });
  const message = h("small", { "aria-live": "polite" });
  el.append(box);
  let current = null;

  async function act(what) {
    message.textContent = "";
    try {
      await runUpdate(api, ui, work, current, what);
    } catch (err) {
      message.textContent = err.message || String(err);
    }
    load();
  }

  async function check() {
    message.textContent = t("Checking…");
    try {
      current = await api.post("/api/updates/check", {});
      message.textContent = current.error || "";
      draw(current);
    } catch (err) {
      message.textContent = err.message || String(err);
    }
  }

  async function setting(change) {
    try {
      current = await api.post("/api/updates/settings", change);
      window.dispatchEvent(new CustomEvent("ce:release-status",{detail:current}));
      draw(current);
    } catch (err) {
      message.textContent = err.message || String(err);
    }
  }

  function row(label, value, ...extra) {
    return h("div", { class: "ve-row release-row" }, typeof label==="string"?h("span",{},label):label, h("strong", {}, value), ...extra);
  }

  function draw(s) {
    onStatus?.(s);
    const L = s.launcher, R = s.runtime;
    const busy = s.busy;
    const what = updateTarget(s);
    const buttons = [
      ui.button({ label: t("Check for updates"), size: "s", disabled: s.checking || busy, onClick: check }),
      what ? ui.button({ label: actionText(s,what), kind: "primary", size: "s", disabled: busy || !s.keys,
        onClick: () => act(what === "launcher" ? "launcher" : what === "runtime" ? "runtime" : "all") }) : null,
      what === "all" && L.available && L.can_update ? ui.button({ label: t("Launcher only"), size: "s", disabled: busy || !s.keys,
        onClick: () => act("launcher") }) : null,
      what === "all" && R.available && R.compatible && R.kind !== "missing" ? ui.button({ label: t("Runtime only"), size: "s",
        disabled: busy || !s.keys, onClick: () => act("runtime") }) : null,
      R.can_install && R.latest && R.compatible ? ui.button({ label: t("Install the runtime"), size: "s", disabled: busy || !s.keys,
        onClick: () => act("install-runtime") }) : null,
      R.kind === "official" || R.kind === "local" ? ui.button({ label: t("Repair the runtime"), size: "s",
        disabled: busy, onClick: () => act("repair") }) : null,
      R.rollback ? ui.button({ label: t("Roll back the runtime"), size: "s", disabled: busy,
        onClick: () => act("rollback") }) : null,
      s.release ? ui.button({ label: t("What's new"), size: "s", onClick: () => whatsNew(ui, s) }) : null,
    ];
    const status = s.offline ? t("offline: the last checked release is shown")
      : s.error ? s.error
      : s.checking ? t("checking…")
      : t`checked ${ago(s.checked)}`;
    box.replaceChildren(...nodes(
      h("div", { class: "ve-head" }, h("strong", {}, ui.icon("refresh"),busy?w("Updating","Обновление"):announcement(s) || t("Updates")), h("small", {}, status)),
      row(h("span",{},ui.icon("engine"),t("Launcher")), L.available ? t`${L.current} → ${L.latest}` : L.current,
        L.available ? h("small", {}, fmt.bytes(L.size)) : h("small", {}, L.latest ? t("up to date") : "Ожидание проверки")),
      row(h("span",{},ui.icon("layers"),"City"), R.available && R.latest ? t`${R.current || "—"} → ${R.latest}` : (R.current || t("not installed")),
        h("small", {}, kindText(R.kind) + (R.path ? " · " + R.path : ""))),
      s.components && s.components.available ? row(h("span",{},ui.icon("package"),t("Components")),
        t`${s.components.ok} of ${s.components.total} verified`,
        s.components.missing.length ? h("small", { class: "ve-flag warn" }, t`missing: ${s.components.missing.join(", ")}`) : null)
        : null,
      s.pinned ? h("small",{class:"ve-flag note"},w("This build is pinned. Only manual updates apply.","Версия закреплена. Обновляется только вручную.")) : null,
      s.pending_runtime ? h("small", { class: "ve-flag note" },
        t`Runtime ${s.pending_runtime} is waiting: install it with "Runtime only".`) : null,
      notices(h, s, what),
      h("div", { class: "ve-update__actions" }, buttons),
      work,
      h("div",{class:"auto-info"},h("strong",{},w("Automatic updates","Автоматическое обновление")),
        h("small",{},w("Installs verified releases while the game is closed. The launcher may restart. Local builds are kept.",
          "Проверенные обновления устанавливаются при закрытой игре. Возможен перезапуск лаунчера. Локальные сборки сохраняются."))),
      h("div", { class: "ve-row ve-update__settings" },
        ui.toggle({ checked: s.settings.auto, label: "Проверять при запуске и далее",
          onChange: (on) => setting({ auto: on }) }),
        ui.toggle({checked:s.auto_install&&s.settings.auto,label:w("Install automatically","Устанавливать автоматически"),
          disabled:busy,onChange:on=>setting(on?{auto:true,auto_install:true}:{auto_install:false})}),
        !s.auto_install&&s.settings.auto?ui.toggle({checked:s.settings.prefetch,label:"Скачивать заранее",onChange:on=>setting({prefetch:on})}):null,
        ui.select({ value: s.settings.channel, options: [
          { value: "stable", label: t("Stable releases") },
          { value: "beta", label: "Beta" },
          { value: "nightly", label: "Nightly" },
          { value: "experimental", label: t("Experimental releases") },
        ], onChange: (value) => setting({ channel: value }) }),
        ui.select({ value: String(s.settings.interval_min), options: [30, 45, 60].map((m) => (
          { value: String(m), label: t`every ${m} min` })), onChange: (value) => setting({ interval_min: Number(value) }) })),
      s.rate_limited_until && s.rate_limited_until * 1000 > Date.now()
        ? h("small", { class: "ve-flag note" }, t`GitHub's limit for anonymous requests: the next check after ${fmt.time(s.rate_limited_until)}`)
        : null,
      message));
  }

  async function load() {
    try {
      current = await api.get("/api/updates/status");
      draw(current);
    } catch (err) {
      box.replaceChildren(h("strong", {}, t("Updates")), h("small", { class: "ve-flag warn" }, err.message || String(err)));
    }
  }

  ctx.on?.("job",j=>{
    if(j.name==="updates"&&j.state!=="running")load();
  });
  listeners.add(load);
  load();
  return () => listeners.delete(load);
}
