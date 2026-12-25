// Cognac Launcher — the "Runtime" section of the Settings page (backend/runtimes.py).
// Every runtime the launcher knows, with its kind and family (Leonida, VIctory, LARP or a fork read from the
// executable's settings prefix), version, branch and build, the starter of its package (read, never run), the settings
// it passes and what of it is mapped, and its status: Supported (a known family, and everything reaches it as its own
// starter passes it), Partially supported (it starts the game; what does not apply or was not verified is listed),
// Unsupported (it cannot start the game; why and what to do are listed). Runtimes are added by the Windows dialog (a
// folder or an executable) or found by a scan the user starts; one is active and can be switched at any time.
// GET /api/runtimes/list; POST add, scan, activate, recheck, forget, open-folder.

import { words as w } from "../presets.js";
import { t } from "../i18n.js";

const TONES = { supported: "ok", partial: "warn", unsupported: "bad" };
const SOURCES = {
  manual: t("added by you"), scan: t("found by a scan"), bundled: t("beside the launcher"),
  checkout: t("the launcher's own checkout"), argument: t("given at start"),
};

export function runtimeSection(ctx) {
  const { ui, fmt, api } = ctx;
  const { h } = ui;
  const body = h("div", { class: "runtimes stack" }, ui.skeleton({ lines: 3 }));
  let shown = "";
  let busy = false;

  async function call(path, payload, okText) {
    if (busy) {
      return null;
    }
    busy = true;
    try {
      const answer = await api.post(path, payload || {});
      if (answer && answer.preview) {
        ctx.toast(t("Preview mode: nothing is changed."), "info");
        return null;
      }
      if(answer && !answer.cancelled)await ctx.refresh?.();
      if (answer && answer.runtimes) {
        show(answer);
      }
      if (okText && !(answer && answer.cancelled)) {
        ctx.toast(okText, "ok");
      }
      return answer;
    } catch (err) {
      ctx.toast(err && err.message ? err.message : String(err), "bad");
      return null;
    } finally {
      busy = false;
    }
  }

  async function load() {
    try {
      show(await api.get("/api/runtimes/list"));
    } catch (err) {
      body.replaceChildren(ui.banner({ kind: "bad", title: t("The runtime list did not load"),
        text: err && err.message ? err.message : String(err) }));
    }
  }

  function mono(text, title) {
    return h("span", { class: "mono selectable", title: title || text }, text);
  }

  function item(runtime) {
    const tone = TONES[runtime.status] || "info";
    const consoles = Object.entries(runtime.consoles || {});
    const settings = Object.entries(runtime.settings || {});
    const facts = [
      [t("Kind"), runtime.kind],
      runtime.family_name ? [t("Family"), runtime.prefix ? `${runtime.family_name} (${runtime.prefix}_*)` : runtime.family_name] : null,
      [t("Version"), runtime.version || t("not stated by the runtime")],
      [t("Build"), [runtime.build, runtime.builds && runtime.builds.length > 1 ? `(${runtime.builds.join(", ")})` : ""]
        .filter(Boolean).join(" ") || fmt.DASH],
      runtime.branch ? [t("Branch"), h("span", { class: "mono" }, runtime.branch)] : null,
      runtime.commit ? [t("Commit"), h("span", { class: "mono" }, runtime.commit)] : null,
      runtime.sha256 ? [t("SHA-256"), h("span", { class: "mono selectable", title: runtime.sha256 }, runtime.sha256.slice(0, 16) + "…")] : null,
      runtime.exe && runtime.exe !== runtime.path ? [t("Executable"), mono(fmt.path(runtime.exe, 72), runtime.exe)] : null,
      consoles.length
        ? [t("Starter"), h("div", { class: "runtime__lines" }, consoles.map(([console, chain]) =>
          h("div", {}, h("span", { class: "muted" }, (console === "series-s" ? "Series S" : console === "series-x" ? "Series X" : console) + ": "),
            mono(chain))))]
        : (runtime.settings_file ? [t("Settings from"), h("span", { class: "mono" }, runtime.settings_file)] : null),
      settings.length
        ? [t("Its settings"), h("div", { class: "runtime__lines" }, settings.map(([key, value]) => mono(`${key}=${value}`)))]
        : null,
      runtime.settings_cleared && runtime.settings_cleared.length
        ? [t("Cleared from the environment"), mono(runtime.settings_cleared.join(", "))] : null,
      [t("Path"), h("span", { class: "mono selectable", title: runtime.path }, fmt.path(runtime.path, 72))],
      // A Cognac package: what it says it can do (cognac-features.json: the pages offer only these switches), and
      // that its data and its caches are its own, so two packages side by side never share a save or a cache.
      runtime.adapter === "cognac-package"
        ? [t("Optional features"), (runtime.runtime_features || []).length
          ? h("span", { class: "mono" }, runtime.runtime_features.join(", "))
          : t("none declared (no list in cognac-features.json)")] : null,
      runtime.own_data ? [t("Its own data and cache"), h("div", { class: "runtime__lines" },
        mono(fmt.path(runtime.own_data, 72), runtime.own_data), mono(fmt.path(runtime.own_cache, 72), runtime.own_cache))] : null,
      [t("Where from"), SOURCES[runtime.source] || runtime.source || fmt.DASH],
    ].filter(Boolean);
    const notes = [];
    for (const problem of runtime.problems || []) {
      notes.push(h("li", { class: "runtime__problem" }, h("strong", {}, problem.text),
        problem.fix ? h("span", { class: "muted" }, " " + problem.fix) : null));
    }
    for (const limit of runtime.limits || []) {
      notes.push(h("li", { class: "runtime__limit muted" }, limit));
    }
    const group = (title, texts, cls) => h("div", { class: "runtime__group" },
      h("div", { class: "runtime__heading" }, title),
      h("ul", { class: ["runtime__notes", cls].filter(Boolean).join(" ") }, texts.map((text) => h("li", {}, text))));
    const mapped = runtime.mapped || [];
    const info = runtime.notes || [];
    const mappedBlock = mapped.length ? group(t("Mapped from its starter"), mapped) : null;
    const limitsHeading = (runtime.limits || []).length && runtime.status !== "unsupported"
      ? h("div", { class: "runtime__heading" }, t("Not mapped or not verified (why it is partial)")) : null;
    const infoBlock = info.length ? group(t("Good to know"), info, "muted") : null;
    const actions = [];
    if (!runtime.active && runtime.status !== "unsupported") {
      actions.push(ui.button({ label: t("Use this runtime"), icon: "check", size: "s", kind: "primary",
        onClick: () => call("/api/runtimes/activate", { id: runtime.id }, t("The runtime is switched: the next start uses it.")) }));
    }
    actions.push(ui.button({ label: t("Check again"), icon: "refresh", size: "s",
      onClick: () => call("/api/runtimes/recheck", { id: runtime.id }) }));
    actions.push(ui.button({ label: t("Open folder"), icon: "folder", size: "s",
      onClick: () => call("/api/runtimes/open-folder", { id: runtime.id }) }));
    if (runtime.can_archive) {
      actions.push(ui.button({label:w("Archive version","В архив"),icon:"package",size:"s",
        onClick:async()=>{
          const confirmed=await ui.confirm({title:w("Remove this version from installed builds?","Убрать версию из установленных?"),
            text:w("The copy stays in versions under Archived. Use Add folder to restore it.",
              "Сборка останется в папке versions с пометкой Archived. Её можно вернуть через «Добавить папку»."),
            items:[runtime.path],confirmLabel:w("Archive","В архив")});
          if(!confirmed)return;
          const result=await call("/api/runtimes/forget",{id:runtime.id,archive:true});
          if(result?.archived)ctx.toast(w("Archived in ","Копия сохранена в ")+result.archived,"ok");
        }}));
    }
    actions.push(ui.button({ label: t("Forget"), icon: "trash", size: "s", kind: "ghost",
      onClick: async () => {
        const sure = await ui.confirm({ title: t("Forget this runtime?"), text: t("The launcher stops listing it. Its files are not touched; it can be added again."),
          items: [runtime.path], confirmLabel: t("Forget") });
        if (sure) {
          call("/api/runtimes/forget", { id: runtime.id });
        }
      } }));
    return ui.card({
      class: ["runtime", runtime.active && "runtime--active"].filter(Boolean).join(" "),
      icon: runtime.family === "victory" ? "layers" : "package",
      title: runtime.label || runtime.kind,
      subtitle: runtime.active ? t("Active: the next start uses it") : null,
      actions: h("div", { class: "row" }, runtime.experimental ? ui.badge(t("experimental", 1), "warn") : null,
        ui.badge(runtime.status_text, tone)),
    },
    h("details",{class:"version-info"},h("summary",{},w("Build details","Сведения о сборке")),ui.kv(facts),
    mappedBlock,
    limitsHeading,
    notes.length ? h("ul", { class: "runtime__notes" }, notes) : null,
    infoBlock),
    h("div", { class: "row runtime__actions" }, actions));
  }

  function show(data) {
    const text = JSON.stringify(data);
    if (text === shown) {
      return;
    }
    shown = text;
    const list = data.runtimes || [];
    const children = [];
    if (list.length && !list.some((r) => r.active)) {
      children.push(ui.banner({
        kind: "warn", title: t("No runtime is selected"),
        text: t("The launcher has no runtime of its own. Add the folder of a runtime package (Leonida, VIctory, LARP or a fork of them), a Leonida or VIctory checkout, or a runtime executable, or scan the drives for one."),
      }));
    }
    for (const runtime of list) {
      children.push(item(runtime));
    }
    if (!list.length) {
      children.push(ui.emptyState({ icon: "package", title: t("No runtimes yet"),
        text: t("Nothing is looked for without you: add a runtime or start a scan."), compact: true }));
    }
    body.replaceChildren(...children);
  }

  const actions = h("div", { class: "row" },
    ui.button({ label: t("Add folder…"), icon: "folder", size: "s",
      onClick: () => call("/api/runtimes/add", { kind: "folder" }) }),
    ui.button({ label: t("Add executable…"), icon: "plus", size: "s",
      onClick: () => call("/api/runtimes/add", { kind: "file" }) }),
    ui.button({ label: t("Scan drives"), icon: "search", size: "s",
      onClick: () => call("/api/runtimes/scan", { where: "drives" }, t("Looking for runtimes: the list updates when the scan ends.")) }),
    ui.button({ label: t("Scan a folder…"), icon: "search", size: "s",
      onClick: () => call("/api/runtimes/scan", { where: "folder" }) }),
    ui.button({ label: t("Check all"), icon: "refresh", size: "s", kind: "ghost",
      onClick: () => call("/api/runtimes/recheck", {}) }));

  ctx.on("changed", (data) => {
    if (!data || !data.module || data.module === "runtimes") {
      load();
    }
  });

  load();
  return ui.section({
    title: w("Installed builds","Установленные сборки"),
    description: w("Add a local build, scan for installations or switch the active version.","Добавьте локальную сборку, найдите установленную или смените активную версию."),
    actions,
  }, body);
}
