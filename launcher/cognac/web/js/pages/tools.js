// Cognac Launcher — page "Инструменты" (owner: TOOLS).
// File verification against the package manifest, the shader cache, a dry run, the diagnostics report, the runtime's
// builds and NVIDIA's DLSS files, the A/B comparison (compare-section.js), the logs, and the resets. Everything long is
// a job of backend/maintenance.py: the cards follow it (ctx.trackJob) with a progress bar and a cancel button, and show
// its last result. #/tools/compare opens the page at the comparison. With a Cognac package as the active runtime (`own`)
// the cards are about that package: its cache is only counted, its libraries are the Components page's, the launch is
// checked on the page "Подбор настроек", and Cognac.exe is built only where its sources are.

import { t, pl } from "../i18n.js";
import { compareSection } from "./compare-section.js";

const PROBLEMS = [
  ["missing", t("No file"), "bad"],
  ["wrong_size", t("Different size"), "bad"],
  ["wrong_hash", t("SHA-256 does not match"), "bad"],
  ["unreadable", t("Cannot be read"), "warn"],
];

// The words of the start script's "@leonida picture" line (the values in words: ctx.fmt.picture).
const PICTURE = [
  ["console", t("Console")],
  ["output", t("Output")],
  ["render", t("Render")],
  ["upscaler", t("Scaling")],
  ["dynamic", t("Dynamic resolution")],
  ["cap", t("Frame limit")],
  ["sharpen", t("Sharpness")],
  ["title", t("Game settings set")],
  ["anisotropy", t("Anisotropy")],
  ["raytracing", t("Ray tracing")],
  ["cushion_mb", t("Committed memory headroom")],
];

export default {
  id: "tools",
  title: t("Tools"),
  icon: "tools",
  order: 70,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let data = null;
    let lastReport = null;

    // ---------------------------------------------------------------- helpers

    /** A progress bar with a cancel button that follows one job at a time (hidden while none runs). */
    function jobBar() {
      const bar = ui.progress({ size: "s" });
      let jobId = null;
      const cancel = ui.button({
        label: t("Cancel"), icon: "x", kind: "ghost", size: "s",
        onClick: () => (jobId ? api.post(`/api/jobs/${encodeURIComponent(jobId)}/cancel`, {}) : null),
      });
      const root = h("div", { class: "tl-job", hidden: true }, h("div", { class: "tl-job__bar" }, bar), cancel);
      root.busy = () => jobId !== null;
      root.follow = (id, onUpdate) => {
        jobId = id;
        root.hidden = false;
        bar.set({ label: t("Launch…"), value: null, text: "" });
        cancel.setDisabled(false);
        return ctx.trackJob(id, (job) => {
          const share = Number.isFinite(job.done) && Number.isFinite(job.total) && job.total > 0
            ? job.done / job.total : null;
          bar.set({
            label: job.cancel_requested ? t("Cancelling…") : (job.text || job.title || t("Running…")),
            value: share,
            text: share !== null ? fmt.share(share) : "",
          });
          cancel.setDisabled(Boolean(job.cancel_requested));
          if (typeof onUpdate === "function") {
            onUpdate(job);
          }
        }).then((job) => {
          if (jobId === id) {
            jobId = null;
            root.hidden = true;
          }
          return job;
        });
      };
      return root;
    }

    /** What a job's end means for the user: the result, or a toast with why not. */
    function ended(job, okText) {
      if (job.state === "done") {
        if (okText !== false) {
          ctx.toast(okText || (job.result && job.result.text) || job.text || t("Done."), "ok");
        }
        return job.result || {};
      }
      if (job.state === "cancelled") {
        ctx.toast(t("Cancelled."), "info");
      } else if (job.state === "failed") {
        ctx.toast(job.error || t("Failed."), "bad");
      } else {
        ctx.toast(job.error || t("The launcher does not know about this job: reload the page."), "warn");
      }
      return null;
    }

    /** In preview mode (--no-run) a command is not started: the dialog shows what would have run. */
    function dialog(options) {
      const made = ui.modal(options);
      made.el.classList.add("page-tools-dialog");
      return made;
    }

    /** `what` is the whole clause: "Сборка не запускалась". */
    function showPreview(answer, what) {
      const words = (answer.would_run || []).map((word) => (/\s/.test(word) ? `"${word}"` : word)).join(" ");
      return dialog({
        title: t("Preview mode"),
        icon: "eye",
        body: [
          h("p", {}, t`${what}: the launcher was opened with --no-run. The command that would have run:`),
          h("pre", { class: "tl-command selectable" }, words || "—"),
        ],
        actions: [{ label: t("OK"), kind: "primary", value: true, autofocus: true }],
      }).open();
    }

    async function copyText(text, shownNode) {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch {
        // Without the clipboard API: select the shown text itself (a node outside an open modal dialog is inert,
        // so a hidden textarea would not do) and copy the selection; it stays selected for Ctrl+C.
        if (!shownNode) {
          return false;
        }
        const range = document.createRange();
        range.selectNodeContents(shownNode);
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        try {
          return document.execCommand("copy");
        } catch {
          return false;
        }
      }
    }

    const dateText = (unix) => (Number.isFinite(unix) ? `${fmt.date(unix)} (${fmt.ago(unix)})` : fmt.DASH);
    const files = (n) => fmt.count(n, ...pl("file|files"));
    // What a clean-up plan removes, in words: "3 папки", "5 файлов", "2 файла и 1 папку".
    const planWhat = (plan) => fmt.list([
      plan.files ? files(plan.files) : null,
      plan.folders ? fmt.count(plan.folders, ...pl("folder|folders", 1)) : null,
    ]);
    const blocked = () => Boolean(data && data.game_running);
    // A preparation of the shaders that works in the cache (this launcher's, a play start's, a Shader Center job's
    // or a warm's lock): the cache's clean-up and quarantine wait for it. { busy, source, why, pid } or null.
    const preparing = () => (data && data.preparing && data.preparing.busy ? data.preparing : null);
    const cacheBlocked = () => blocked() || Boolean(preparing());
    const cacheWhy = () => (preparing() ? preparing().why : blocked() ? t("Not available while the game is running") : "");
    const toShaders = (kind = "secondary") => ui.button({ label: t("Open \"Shaders\""), icon: "layers", size: "s", kind,
      onClick: () => ctx.go("shaders") });
    // Two cards side by side that share the row (auto-fit: no empty column beside them on a wide window).
    const pair = (...children) => h("div", { class: "grid tl-pair" }, children);

    // ---------------------------------------------------------------- the page's frame

    const reportButton = ui.button({ label: t("Diagnostics report"), icon: "file-text", kind: "primary",
      onClick: () => openReport() });
    el.append(ui.pageHeader({
      title: t("Tools"),
      subtitle: t("Game file check, shader cache, runtime build and logs. Everything runs on this PC, ")
        + t("without the internet."),
      actions: reportButton,
    }));
    const banners = h("div", { class: "tl-banners" });
    const loading = h("div", { class: "stack" }, ui.skeleton({ height: "10rem" }), ui.skeleton({ height: "14rem" }));
    el.append(banners, loading);

    try {
      data = await api.get("/api/maintenance/overview", null, { signal: ctx.signal });
    } catch (err) {
      loading.replaceWith(ui.banner({ kind: "bad", title: t("Tools did not open"), text: err.message }));
      return () => {};
    }
    loading.remove();
    // The active Cognac package ({ name, version, root, exe, built, bytes }), or null with another runtime.
    const own = (data.cognac && data.cognac.package) || null;

    async function reload() {
      try {
        data = await api.get("/api/maintenance/overview", null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          ctx.toast(err.message, "bad");
        }
        return;
      }
      renderAll();
    }

    function renderBanners() {
      banners.replaceChildren();
      if (data.game_running) {
        banners.append(ui.banner({
          kind: "warn", title: t("Game running"),
          text: t("The full check, build, cache preparation and clearing, and settings reset are not available until the game is closed."),
        }));
      }
      const busy = preparing();
      if (busy) {
        banners.append(ui.banner({
          kind: "info", title: t("The shader cache is busy"),
          text: t`${busy.why} Clearing the shader cache and moving damaged files to quarantine will wait for the preparation to end.`,
          actions: toShaders(),
        }));
      }
    }

    // Whether a preparation works in the cache: asked every 10 s and after each start's or Shader Center's event, so
    // a warm started elsewhere greys the cache's buttons too (the server refuses them anyway).
    let busyAsked = false;
    async function refreshBusy() {
      if (busyAsked || !data) {
        return;
      }
      busyAsked = true;
      try {
        const answer = await api.get("/api/maintenance/overview", { only: "preparing" }, { signal: ctx.signal });
        const now = (answer && answer.preparing) || {};
        const before = data.preparing || {};
        if (Boolean(now.busy) !== Boolean(before.busy) || (now.why || "") !== (before.why || "")) {
          data.preparing = now;
          renderBanners();
          renderCache();
          renderPrep();
        }
      } catch {
        // (the launcher did not answer: the next tick asks again; the server refuses a move while busy anyway)
      } finally {
        busyAsked = false;
      }
    }

    // ---------------------------------------------------------------- Проверка файлов

    const verifyBody = h("div", { class: "stack" });
    const verifyJob = jobBar();
    const quickBtn = ui.button({ label: t("Quick check"), icon: "search", onClick: () => startVerify("quick") });
    const fullBtn = ui.button({ label: t("Full check (SHA-256)"), icon: "shield-check",
      onClick: () => startVerify("full") });
    const verifyCard = ui.card({
      title: t("Game files"), icon: "shield-check",
      subtitle: t("Compares your copy with the package manifest from the repository: the name, size and SHA-256 of each file."),
      footer: ui.row(quickBtn, fullBtn, h("span", { class: "tl-footnote" },
        t("The launcher downloads nothing and does not change the game files."))),
    }, verifyBody, verifyJob);

    function problemRows(last) {
      const rows = [];
      for (const [key, label, tone] of PROBLEMS) {
        for (const item of last[key] || []) {
          rows.push({ ...item, problem: label, tone });
        }
      }
      return rows;
    }

    function renderVerify() {
      verifyBody.replaceChildren();
      const man = data.manifest || {};
      const game = data.game || {};
      if (!man.ok) {
        verifyBody.append(ui.banner({ kind: "bad", title: t("Manifest not read"), text: man.error || "" }));
      }
      // The folder is chosen on the Settings page (its system folder dialog): the one place a path comes from.
      const toSettings = () => ui.button({ label: t("Settings"), icon: "settings", size: "s",
        onClick: () => ctx.go("settings") });
      if (!game.set) {
        verifyBody.append(ui.banner({ kind: "warn", title: t("Game folder not selected"),
          text: t("Set it on the \"Settings\" page — then there will be something to check."), actions: toSettings() }));
      } else if (!game.exists) {
        verifyBody.append(ui.banner({ kind: "bad", title: t("No game folder"), text: game.path,
          actions: toSettings() }));
      }
      verifyBody.append(ui.kv([
        [t("Game folder"), game.path ? h("span", { class: "mono tl-path" }, game.path) : null,
          game.set && game.exists && !game.exe ? t("it has no game_scarlett_master.exe") : null],
        [t("Manifest"), man.ok ? `${man.file}: ${files(man.files)}, ${fmt.bytes(man.bytes)}` : null],
      ]));
      const last = data.verify;
      if (!last) {
        verifyBody.append(ui.emptyState({
          compact: true, icon: "shield",
          title: t("No checks yet"),
          text: t("The quick check compares file presence and size in seconds, the full one also the SHA-256 of each."),
        }));
      } else {
        const mode = last.mode === "full" ? t("full, SHA-256") : t("quick, by size");
        verifyBody.append(ui.grid({ min: "10rem" },
          ui.stat({ label: t("Checked"), value: fmt.int(last.checked),
            unit: fmt.plural(last.checked, ...pl("file|files")), size: "s" }),
          ui.stat({ label: t("Matched"), value: fmt.int(last.ok), unit: fmt.plural(last.ok, ...pl("file|files")),
            size: "s",
            tone: last.problems ? null : "ok" }),
          ui.stat({ label: t("Mismatches"), value: fmt.int(last.problems), size: "s",
            tone: last.problems ? "bad" : "ok" }),
          ui.stat({ label: t("When"), value: fmt.ago(last.at), size: "s",
            hint: `${mode}, ${fmt.duration(last.seconds)}` })));
        if (last.problems) {
          verifyBody.append(ui.banner({
            kind: "warn", title: t("Restore these files from your copy of the game"),
            text: t("The launcher does not download the game or fix its files: copy them again from where ")
              + t("you got the package, and check again."),
          }));
          verifyBody.append(ui.table({
            dense: true,
            columns: [
              { key: "name", label: t("File"), mono: true },
              { key: "problem", label: t("What is wrong"), render: (r) => ui.badge(r.problem, r.tone) },
              { key: "expected", label: t("Expected size"), align: "right", nowrap: true, render: (r) => fmt.bytes(r.expected) },
              { key: "actual", label: t("Now"), align: "right", nowrap: true,
                render: (r) => (Number.isFinite(r.actual) ? fmt.bytes(r.actual) : (r.why || null)) },
            ],
            rows: problemRows(last),
          }));
          const shown = problemRows(last).length;
          if (shown < last.problems) {
            verifyBody.append(h("p", { class: "muted" }, t`The first ${shown} of ${last.problems} are shown.`));
          }
        }
        ctx.badge("tools", last.problems ? last.problems : null, "bad");
      }
      const usable = man.ok && game.set && game.exists;
      quickBtn.setDisabled(!usable || verifyJob.busy());
      fullBtn.setDisabled(!usable || verifyJob.busy() || blocked());
      fullBtn.title = blocked() ? t("Not available while the game is running") : "";
    }

    async function startVerify(mode) {
      if (mode === "full") {
        const man = data.manifest || {};
        const yes = await ctx.confirm({
          title: t("Full file check?"),
          icon: "shield-check",
          text: t`The launcher will read all ${fmt.bytes(man.bytes)} of the game and compare the SHA-256 of each file with the manifest. `
            + t("The time depends on the drive speed; reading runs at low priority, the check can be cancelled.\n\n")
            + t("While it runs, the game cannot be launched."),
          confirmLabel: t("Check"),
        });
        if (!yes) {
          return;
        }
      }
      const answer = await api.post("/api/maintenance/verify", { mode });
      await followVerify(answer.job);
    }

    async function followVerify(id) {
      quickBtn.setDisabled(true);
      fullBtn.setDisabled(true);
      const job = await verifyJob.follow(id);
      const result = ended(job, false);
      if (result) {
        ctx.toast(result.text || t("Check finished."), result.problems ? "warn" : "ok");
      }
      await reload();
    }

    // ---------------------------------------------------------------- Шейдеры и кэш

    const cacheBody = h("div", { class: "stack" });
    const cacheJob = jobBar();
    const scanBtn = ui.button({ label: own ? t("Count the size") : t("Check cache"), icon: "search",
      onClick: () => startCacheScan() });
    const moveBtn = ui.button({ label: t("Move damaged files"), icon: "archive", onClick: () => quarantine() });
    const clearBtn = ui.button({ label: t("Clear shader cache"), icon: "trash", kind: "danger",
      onClick: () => clearShaderCache() });
    // The Shader Center («Шейдеры») prepares, checks and repairs this cache; this card counts it and clears it.
    const cacheCard = ui.card({
      title: t("Shader cache"), icon: "layers",
      subtitle: own
        ? t("Built pipelines and pictures in the Cognac folder. Launches and shader preparation fill it; here it is only counted.")
        : t("Translated shaders, built pipelines and pictures in the data folder (cache-2). Preparation, ")
          + t("checking and repairing the cache are on the \"Shaders\" page."),
      actions: toShaders("ghost"),
      footer: own ? ui.row(scanBtn) : ui.row(scanBtn, moveBtn, h("span", { class: "grow" }), clearBtn),
    }, cacheBody, cacheJob);

    function renderCache() {
      cacheBody.replaceChildren();
      const scan = data.cache;
      cacheBody.append(ui.kv([[t("Folder"), h("span", { class: "mono tl-path" }, data.cache_folder)]]));
      if (!scan) {
        cacheBody.append(ui.emptyState({
          compact: true, icon: "layers", title: own ? t("Not counted yet") : t("The cache has not been checked yet"),
          text: own ? t("The count shows how much room the cache takes.")
            : t("The check will count the cache size and find files that are certainly damaged."),
        }));
        moveBtn.setDisabled(true);
        clearBtn.setDisabled(cacheBlocked());
        clearBtn.title = cacheWhy();
        return;
      }
      if (!scan.exists) {
        cacheBody.append(ui.emptyState({ compact: true, icon: "layers", title: t("No cache yet"),
          text: t("It will appear on the first launch or shader preparation.") }));
      } else {
        const parts = scan.parts || {};
        const part = (key, label) => ui.stat({
          label, value: fmt.bytes(parts[key] && parts[key].bytes), size: "s",
          hint: parts[key] ? files(parts[key].files) : null,
        });
        cacheBody.append(ui.grid({ min: "9rem" },
          ui.stat({ label: t("Total"), value: fmt.bytes(scan.bytes), size: "s", hint: files(scan.files),
            tone: "accent" }),
          part("shaders", t("Shaders")), part("pipelines", t("Pipelines")), part("images", t("Pictures")),
          scan.judged === false ? part("other", t("Other files"))
            : ui.stat({ label: t("Damaged", 1), value: fmt.int(scan.damaged_count), size: "s",
              tone: scan.damaged_count ? "warn" : "ok",
              hint: scan.damaged_count ? fmt.bytes(scan.damaged_bytes) : t("empty and incomplete files") })));
        if (scan.damaged && scan.damaged.length) {
          cacheBody.append(ui.table({
            dense: true,
            columns: [
              { key: "rel", label: t("File in cache"), mono: true },
              { key: "why", label: t("Why"), render: (r) => ui.badge(r.why, "warn") },
              { key: "bytes", label: t("Size"), align: "right", nowrap: true, render: (r) => fmt.bytes(r.bytes) },
            ],
            rows: scan.damaged,
          }));
        }
      }
      const driver = scan.dxcache;
      cacheBody.append(ui.kv([
        [scan.judged === false ? t("Counted") : t("Checked"), dateText(scan.at)],
        [t("NVIDIA driver cache"), driver && driver.exists ? `${fmt.bytes(driver.bytes)}, ${files(driver.files)}` : null,
          t("The driver's shared cache, for information only: the launcher does not touch it. If it overflows, set ")
          + t("\"Shader Cache Size\" = \"Unlimited\" in the NVIDIA control panel.")],
      ]));
      moveBtn.setDisabled(!scan.id || !scan.damaged_count || cacheBlocked());
      moveBtn.title = cacheWhy();
      clearBtn.setDisabled(cacheBlocked());
      clearBtn.title = cacheWhy();
    }

    async function startCacheScan() {
      const answer = await api.post("/api/maintenance/cache/scan", {});
      scanBtn.setDisabled(true);
      try {
        const job = await cacheJob.follow(answer.job);
        const result = ended(job, false);
        if (result) {
          data.cache = result;
          renderCache();
        }
      } finally {
        scanBtn.setDisabled(false);
      }
    }

    async function quarantine() {
      const scan = data.cache;
      if (!scan || !scan.id) {
        return;
      }
      const items = (scan.damaged || []).slice(0, 25).map((item) => `${item.rel} — ${item.why}`);
      if (scan.damaged_count > items.length) {
        items.push(t`… and ${scan.damaged_count - items.length} more`);
      }
      // A broken file of the runtime's pipeline library takes the library's other files along (the server moves
      // host-pipelines.bin, .meta.json, .names and the pending .next together or not at all).
      const library = scan.damaged_library
        ? t(" The pipeline library (host-pipelines) will move entirely, together with the intact files: the library, its ")
          + t("description and the name list are useless separately. The runtime will rebuild the pipelines from it.")
        : t(" Intact shaders and pipelines stay in place.");
      const yes = await ctx.confirm({
        title: t`Move ${files(scan.damaged_count)} to quarantine?`,
        icon: "archive",
        text: t("The files will move to the cache-quarantine folder next to the cache, keeping their places: nothing is deleted.")
          + t`${library} The runtime will translate again whatever is missing.`,
        items,
        confirmLabel: t("Move"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/cache/quarantine", { scan: scan.id, confirm: true });
      const job = await cacheJob.follow(answer.job);
      if (ended(job)) {
        await startCacheScan();
      }
    }

    async function cleanup(kind, extra = {}) {
      const plan = await api.get("/api/maintenance/cleanup", { kind, ...extra });
      if (plan.blocked) {
        ctx.toast(plan.blocked, "warn");
        return null;
      }
      if (!plan.count) {
        ctx.toast(t("Nothing to delete."), "info");
        return null;
      }
      // A library item stands for its files together: "pipelines\host-pipelines.bin (+ .meta.json, .names, .next)".
      const together = (item) => {
        const others = (item.members || []).filter((name) => !item.name.endsWith(name));
        return others.length ? t` (together with ${others.join(", ")})` : "";
      };
      const items = plan.items.slice(0, 30).map((item) => `${item.name}${together(item)} — ${fmt.bytes(item.bytes)}`);
      if (plan.count > items.length) {
        items.push(t`… and ${plan.count - items.length} more`);
      }
      const cost = plan.cost ? t`\n\nThe next launch will translate the shaders and build the pipelines again: that takes minutes (${plan.cost}).` : "";
      const keeps = plan.keeps && plan.keeps.length
        ? t`\n\nThey stay in place (only game launches and preparation write them): ${plan.keeps.join(", ")}.` : "";
      const library = plan.items.some((item) => item.members && item.members.length)
        ? t(" The pipeline library moves only as a whole, with its description and name list.") : "";
      const yes = await ctx.confirm({
        title: plan.aside ? t`${plan.title}: move ${planWhat(plan)} to quarantine?` : t`${plan.title}: delete ${planWhat(plan)}?`,
        danger: true,
        text: plan.aside
          ? t`${fmt.bytes(plan.bytes)} of ${plan.folder} will move to the cache quarantine (cache-quarantine): the "Cache quarantine" cleanup `
            + t`deletes them for good.${library}${keeps}${cost}`
          : t`${fmt.bytes(plan.bytes)} will be freed on ${plan.folder}. Deletion cannot be undone.${cost}`,
        items,
        confirmLabel: plan.aside ? t("Move") : t("Delete"),
      });
      if (!yes) {
        return null;
      }
      const answer = await api.post("/api/maintenance/cleanup", { plan: plan.plan, confirm: true });
      const job = await cacheJob.follow(answer.job);
      return ended(job);
    }

    async function clearShaderCache() {
      if (await cleanup("shader-cache")) {
        await startCacheScan();
      }
    }

    // Подготовка шейдеров: the runner's own -PrepareOnly start (its "run" events), else a job of this module.
    const prepBar = ui.progress({ size: "s" });
    const prepState = h("div", { class: "tl-job", hidden: true }, h("div", { class: "tl-job__bar" }, prepBar));
    const prepJob = jobBar();
    const prepNote = h("p", { class: "muted", hidden: true });
    const prepEmpty = ui.emptyState({ compact: true, icon: "bolt", title: t("Not run in this session"),
      text: t("The preparation's progress and result will appear here; it can be stopped at any moment.") });
    const prepBtn = ui.button({ label: t("Prepare shaders"), icon: "bolt", onClick: () => prepare() });
    const prepStop = ui.button({ label: t("Stop"), icon: "stop", kind: "ghost",
      onClick: () => api.post("/api/runner/stop", {}) });
    prepStop.hidden = true;
    let prepBusy = false;
    // (a preparation from elsewhere, a warm's lock or a Shader Center job, is not started a second time from here)
    const prepDisabled = () => blocked() || prepBusy || prepJob.busy() || Boolean(preparing())
      || (!data.runner && Boolean(data.config_error));
    // The button and the reason it is greyed, together: after each poll, run event and page render.
    function renderPrep() {
      prepBtn.setDisabled(prepDisabled());
      prepBtn.title = cacheWhy();
    }
    const prepCard = ui.card({
      title: t("Shader preparation"), icon: "bolt",
      subtitle: own
        ? t("Builds the pipelines previous launches drew with ahead of time, without starting the game (-WarmCache).")
        : t("Translates all the game's shaders into the cache and builds the pipelines previous launches drew with — without ")
          + t("launching the game (-PrepareOnly). The next start will be faster."),
      footer: ui.row(prepBtn, prepStop),
    }, prepEmpty, prepNote, prepState, prepJob);

    function showRun(run) {
      if (!run || run.kind !== "prepare") {
        return;
      }
      const busy = Boolean(run.busy);
      prepBusy = busy;
      prepEmpty.hidden = true;
      prepState.hidden = !busy;
      prepStop.hidden = !busy;
      renderPrep();
      const step = run.progress;
      if (busy) {
        const share = step && Number.isFinite(step.done) && Number.isFinite(step.total) && step.total > 0
          ? step.done / step.total : null;
        prepBar.set({ label: (step && step.text) || run.stage_title || t("Preparing…"), value: share,
          text: share !== null ? fmt.share(share) : "" });
      }
      if (!busy && run.verdict_text) {
        prepNote.hidden = false;
        prepNote.textContent = t`Last preparation: ${run.verdict_text}`;
      }
    }

    async function prepare() {
      const answer = await api.post("/api/maintenance/run", { action: "prepare" });
      if (answer.preview) {
        await showPreview(answer, t("Shader preparation was not run"));
        return;
      }
      if (answer.run) {
        showRun(answer.run);
        return;
      }
      if (answer.job) {
        prepBtn.setDisabled(true);
        try {
          ended(await prepJob.follow(answer.job));
        } finally {
          renderPrep();
        }
      }
    }

    // ---------------------------------------------------------------- Диагностика

    const dryBody = h("div", { class: "stack" });
    const dryJob = jobBar();
    const dryBtn = ui.button({ label: t("Trial launch"), icon: "terminal", onClick: () => dryRun() });
    const dryCard = ui.card({
      title: t("Trial launch"), icon: "terminal",
      subtitle: t("The launch script (-DryRun) will show the memory check and all settings of the current profile and launch ")
        + t("nothing."),
      footer: ui.row(dryBtn),
    }, dryBody, dryJob);
    const checkCard = ui.card({
      title: t("Launch check"), icon: "terminal",
      subtitle: t("Nothing is started: the page \"Settings selection\" shows what a launch passes to Cognac."),
      footer: ui.row(ui.button({ label: t("Open the launch check"), icon: "arrow-right", onClick: () => ctx.go("tuning") })),
    }, h("p", { class: "muted" }, t("Every setting with its variable, the output and render size, the whole command, and after a launch what the runtime's own log says it was given.")));
    let dryPicture = null;

    function renderDry() {
      dryBody.replaceChildren();
      if (data.config_error) {
        dryBody.append(ui.banner({ kind: "warn", title: t("The launch command cannot be built"), text: data.config_error }));
      }
      const profile = data.profile;
      // config.describe's ids in words (fmt: the same names as the Play and Graphics pages').
      dryBody.append(ui.kv([
        [t("Profile"), profile ? profile.name || profile.id : null],
        [t("Console and scaling"), profile ? [profile.console ? fmt.consoleName(profile.console) : null,
          profile.upscaler ? fmt.upscaler(profile.upscaler) : null].filter(Boolean).join(", ") : null],
      ]));
      if (dryPicture) {
        dryBody.append(h("div", { class: "tl-subhead" }, t("What a launch will show (according to the script)")));
        dryBody.append(ui.kv(PICTURE.filter(([key]) => dryPicture[key] !== undefined)
          .map(([key, label]) => [label, fmt.picture(key, dryPicture[key])])));
      }
      dryBtn.setDisabled(Boolean(data.config_error) || dryJob.busy() || blocked());
    }

    async function dryRun() {
      const answer = await api.post("/api/maintenance/run", { action: "dry-run" });
      if (answer.preview) {
        await showPreview(answer, t("No trial launch was run"));
        return;
      }
      dryBtn.setDisabled(true);
      try {
        const result = ended(await dryJob.follow(answer.job));
        if (result && result.picture) {
          dryPicture = result.picture;
        }
      } finally {
        renderDry();
      }
    }

    const errorBody = h("div", { class: "stack" }, ui.skeleton({ lines: 2 }));
    const errorCard = ui.card({ title: t("Last error"), icon: "alert",
      subtitle: t("The line with which the launch script named the log's last error."),
      actions: ui.iconButton({ icon: "refresh", label: t("Reload"), onClick: () => loadError() }) }, errorBody);

    async function loadError() {
      try {
        const found = await api.get("/api/maintenance/logs/last-error");
        ui.append(ui.clear(errorBody), found.line
          ? h("pre", { class: "tl-command tl-command--bad selectable" }, found.line)
          : ui.emptyState({ compact: true, icon: "check-circle", title: t("No errors named"),
            text: t("Neither this session's output nor the last launch named an error.") }),
        found.source === "history" ? h("p", { class: "muted" }, t`From history: launch ${fmt.date(found.when)}.`) : null);
      } catch (err) {
        errorBody.replaceChildren(ui.banner({ kind: "bad", text: err.message }));
      }
    }

    const output = ui.logView({ empty: t("Command output will appear here."), label: t("Command output") });
    const outputCard = ui.card({
      title: t("Command output"), icon: "terminal",
      subtitle: t("What the commands run from the launcher print: checks, build, preparation, game."),
      actions: ui.button({ label: t("Clear view"), icon: "x", kind: "ghost", size: "s", onClick: () => output.clear() }),
    }, output);
    let outputSeq = 0;
    api.get("/api/log", { limit: 400 }).then((tail) => {
      outputSeq = tail.seq || 0;
      output.setLines(tail.lines || []);
    }, () => {});
    ctx.on("log", (lines, event) => {
      if (event && Number.isFinite(event.seq) && event.seq <= outputSeq) {
        return;
      }
      output.append(Array.isArray(lines) ? lines : [String(lines)]);
    });

    // ---------------------------------------------------------------- Рантайм

    const buildBody = h("div", { class: "stack" });
    const buildJob = jobBar();
    const buildBtn = ui.button({ label: t("Rebuild"), icon: "refresh", onClick: () => build("build") });
    const buildPlayBtn = ui.button({ label: t("Build play (LTO)"), icon: "package", onClick: () => build("build-play") });
    const buildCognacBtn = ui.button({ label: t("Build Cognac.exe"), icon: "package", onClick: () => build("build-cognac") });
    const buildCard = ui.card(data.cognac ? {
      title: t("Runtime builds"), icon: "package",
      subtitle: t("Cognac.exe is the program that starts the game. A released package is ready to use; a new Cognac.exe is built only from the sources."),
      footer: ui.row(buildCognacBtn, h("span", { class: "tl-footnote" }, t("build-city.ps1: Rust, MSVC and the Windows SDK are needed; the build takes minutes."))),
    } : {
      title: t("Runtime builds"), icon: "package",
      subtitle: t("The leonida.exe that launches the game: the launch script builds diag itself; play is faster but takes longer to build."),
      footer: ui.row(buildBtn, buildPlayBtn, h("span", { class: "tl-footnote" }, t("LTO build: several minutes."))),
    }, buildBody, buildJob);

    const folderText = (path) => h("span", { class: "mono tl-path" }, path);

    /** Cognac: the installed package as it is, and the sources beside the launcher, when there are any. */
    function cognacTiles({ package: pack, sources }) {
      return pair(
        ui.card({ tile: true, title: "Cognac.exe", icon: pack && pack.built ? "check-circle" : "x-circle",
          tone: pack && !pack.built ? "warn" : null },
        pack ? ui.kv([
          [t("Version"), [pack.name, pack.version].filter(Boolean).join(" "), pack.built ? null : t("there is no Cognac.exe in the folder")],
          [t("Built"), pack.built ? dateText(pack.built) : null],
          [t("Size"), pack.built ? fmt.bytes(pack.bytes) : null],
          [t("Folder"), folderText(pack.root)],
        ]) : h("p", { class: "muted" }, t("The active runtime is not a Cognac package: choose one in Settings → Runtime.")),
        pack ? ui.row(ui.badge(t("ready-made package"), "ok"), pack.experimental ? ui.badge(t("experimental"), "warn") : null) : null),
        ui.card({ tile: true, title: t("Cognac sources"), icon: sources.present ? "check-circle" : "info" },
          sources.present ? ui.kv([
            [t("Version they build"), sources.version],
            [t("Folder"), folderText(sources.folder)],
            [t("Last build"), sources.built ? `${dateText(sources.built)}, ${fmt.bytes(sources.bytes)}` : t("not built here yet")],
          ]) : h("p", { class: "muted" },
            t("There are none beside this launcher: the package is ready-made and is not rebuilt. To build Cognac.exe yourself, take the CognacEngine repository from GitHub and open the launcher from it: the build needs its source folder runtime-src."))));
    }

    function buildTile(info) {
      const title = info.profile === "play" ? "play (LTO)" : "diag";
      const badges = [];
      if (info.exists) {
        badges.push(info.dlss ? ui.badge(t("with DLSS"), "ok") : ui.badge(t("without DLSS"), "warn"));
        for (const word of info.features.filter((f) => f !== "dlss")) {
          badges.push(ui.badge(word));
        }
      }
      return ui.card({ tile: true, title, icon: info.exists ? "check-circle" : "x-circle",
        tone: info.exists ? null : "warn" },
      info.exists
        ? ui.kv([[t("Built"), dateText(info.built)], [t("Size"), fmt.bytes(info.bytes)]])
        : h("p", { class: "muted" }, info.profile === "play"
          ? t("Not built. The launch script takes it only with -Build play.")
          : t("Not built. The launch script will build it itself on the first launch.")),
      badges.length ? ui.row(...badges) : null);
    }

    function renderBuilds() {
      if (data.cognac) {
        buildBody.replaceChildren(cognacTiles(data.cognac));
        buildCognacBtn.setDisabled(!data.windows || !data.cognac.sources.present || buildJob.busy() || blocked());
        return;
      }
      const buildable = data.can_build !== false;
      buildBody.replaceChildren(buildable
        ? pair(...data.builds.map(buildTile))
        : ui.banner({ kind: "info", text: t("There is no Leonida checkout to build: the active runtime is not one. Choose the folder of a Leonida checkout in Settings → Runtime; its leonida.exe is built there.") }));
      const off = !data.windows || !buildable || buildJob.busy() || blocked();
      buildBtn.setDisabled(off);
      buildPlayBtn.setDisabled(off);
    }

    async function build(action) {
      const play = action === "build-play";
      const yes = await ctx.confirm(action === "build-cognac" ? {
        title: t("Build Cognac.exe?"),
        icon: "package",
        text: t("build-city.ps1 builds Cognac.exe from the runtime-src folder (cargo build --release): the CPU is fully loaded for minutes. Rust, MSVC and the Windows SDK must be installed; cargo downloads the Rust libraries that are not on this PC yet.")
          + t("\n\nThe program stays in runtime-src\\target\\release: the installed runtime does not change.")
          + t("\n\nWhile the build runs, the game cannot be launched. The build's progress is in \"Command output\"."),
        confirmLabel: t("Build", 1),
      } : {
        title: play ? t("Build the play runtime?") : t("Rebuild the runtime?"),
        icon: "package",
        text: (play
          ? t("build-nvidia.ps1 -Profile play builds leonida.exe with cross-module optimization (LTO): several minutes, ")
            + t("the CPU will be fully loaded.")
          : t("build-nvidia.ps1 rebuilds leonida.exe (diag profile), with DLSS if the NVIDIA files are in place."))
          + t("\n\nWhile the build runs, the game cannot be launched. The build's progress is in \"Command output\"."),
        confirmLabel: t("Build", 1),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/run", { action, confirm: true });
      if (answer.preview) {
        await showPreview(answer, t("No build was run"));
        return;
      }
      for (const btn of [buildBtn, buildPlayBtn, buildCognacBtn]) {
        btn.setDisabled(true);
      }
      ended(await buildJob.follow(answer.job));
      await reload();
    }

    const dlssBody = h("div", { class: "stack" });
    const dlssJob = jobBar();
    const dlssBtn = ui.button({ label: t("Download DLSS files"), icon: "download", onClick: () => getDlss() });
    const toComponents = () => ui.button({ label: t("Open \"Components\""), icon: "package", onClick: () => ctx.go("components") });
    const dlssCard = ui.card(own ? {
      title: t("DLSS and FSR files"), icon: "download",
      subtitle: t("The upscaling libraries in the Cognac folder. Installing them and checking their SHA-256 is the \"Components\" page's job."),
      footer: ui.row(toComponents()),
    } : {
      title: t("NVIDIA DLSS files", 1), icon: "download",
      subtitle: t("DLSS is the runtime's only anti-aliasing: without it the picture is simply stretched, with jagged edges."),
      footer: ui.row(dlssBtn),
    }, dlssBody, dlssJob);

    function renderDlss() {
      const dlss = data.dlss;
      if (dlss.package) {
        dlssBody.replaceChildren(ui.kv([
          ["nvngx_dlss.dll", dlss.present ? ui.row(ui.badge(t("present"), "ok"), fmt.bytes(dlss.bytes)) : ui.badge(t("no"), "warn"),
            dlss.present ? null : t("Without it DLSS does not work: the picture is the game's own scaling, soft and not sharpened.")],
          ["FidelityFX (AMD)", dlss.amd_present ? ui.badge(t("files present"), "ok") : ui.badge(t("no files"), "info"),
            dlss.amd_present ? null : t("Without these libraries FSR does not work.")],
          [t("Folder"), folderText(dlss.folder)],
        ]));
        return;
      }
      dlssBody.replaceChildren(ui.kv([
        ["nvngx_dlss.dll", dlss.present ? ui.row(ui.badge(t("present"), "ok"), fmt.bytes(dlss.bytes))
          : ui.badge(t("no"), "warn")],
        ["FidelityFX (AMD)", dlss.amd_present ? ui.badge(t("files present"), "ok") : ui.badge(t("no files"), "info"),
          dlss.amd_present ? null : t("Without the signed AMD libraries FSR 3 frame generation is not available.")],
      ]));
      dlssBtn.setLabel(dlss.present ? t("Download again") : t("Download DLSS files"));
      dlssBtn.setDisabled(!data.windows || !dlss.script || dlssJob.busy() || blocked());
    }

    async function getDlss() {
      const plan = (data.dlss && data.dlss.plan) || { streamline: true };
      const what = plan.streamline
        ? t("Get-NVIDIA-DLSS.cmd downloads about 70 MB from NVIDIA's own GitHub: github.com/NVIDIA/DLSS (about 60 MB) ")
          + t("and the frame generation files from github.com/NVIDIA-RTX/Streamline (about 10 MB, taken out of the archive in ")
          + t("parts). If the server does not serve the archive in parts, the script downloads it whole — about 263 MB more.")
        : t("Get-NVIDIA-DLSS.cmd -NoStreamline downloads only the DLSS files — about 60 MB from github.com/NVIDIA/DLSS, ")
          + t("NVIDIA's own GitHub. The Streamline files are not needed: they serve only DLSS frame generation, and it needs ")
          + "RTX 40/50.";
      const yes = await ctx.confirm({
        title: t("Download the DLSS files from NVIDIA?"),
        icon: "download",
        text: t`${what} Everything goes to the d3d12\\nvidia-sdk folder. These are NVIDIA files under its licenses; the licenses `
          + t("are kept next to them.\n\nThis is the only download the launcher makes. After it the runtime ")
          + t("must be rebuilt (the launch script will do it itself)."),
        confirmLabel: t("Download"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/run", { action: "get-dlss", confirm: true });
      if (answer.preview) {
        await showPreview(answer, t("No download was started"));
        return;
      }
      dlssBtn.setDisabled(true);
      ended(await dlssJob.follow(answer.job));
      await reload();
    }

    const linkBody = h("div", { class: "stack" });
    const linkBtn = ui.button({ label: t("Create shortcut"), icon: "link", onClick: () => makeShortcut() });
    const linkCard = ui.card({
      title: t("Desktop shortcut"), icon: "link",
      subtitle: t("\"Cognac Launcher\" with the launcher's icon: it opens this launcher."),
      footer: ui.row(linkBtn),
    }, linkBody);

    function renderShortcut() {
      const link = data.shortcut || {};
      linkBody.replaceChildren(ui.kv([
        [t("Shortcut"), link.exists ? ui.badge(t("present", 1), "ok") : ui.badge(t("no"), "info")],
        [t("Where"), link.path ? folderText(link.path) : null],
        [t("Opens"), link.target ? h("span", { class: "mono" }, link.target) : null],
      ]));
      linkBtn.setLabel(link.exists ? t("Create again") : t("Create shortcut"));
      linkBtn.setDisabled(!data.windows || !link.target_exists);
    }

    async function makeShortcut() {
      const answer = await api.post("/api/maintenance/shortcut", {});
      if (answer.preview) {
        await showPreview(answer, t("No shortcut was created"));
        return;
      }
      ended(await ctx.trackJob(answer.job));
      await reload();
    }

    // ---------------------------------------------------------------- Журналы

    const logsBody = h("div", { class: "stack" }, ui.skeleton({ lines: 3 }));
    const logsCard = ui.card({
      title: t("Launch logs"), icon: "file-text",
      subtitle: own
        ? t("play.log is written anew at every launch; the logs of the named sessions are kept in logs\\runs.")
        : t("play-*.log from %LOCALAPPDATA%\\Leonida\\logs; the launch script itself keeps the last five."),
      actions: ui.row(
        ui.iconButton({ icon: "refresh", label: t("Refresh list"), onClick: () => loadLogs() }),
        ui.button({ label: t("Open folder"), icon: "folder-open", size: "s",
          onClick: () => openThing({ what: "logs" }) })),
    }, logsBody);

    async function openThing(body) {
      const answer = await api.post("/api/maintenance/open", body);
      if (answer && answer.preview) {
        ctx.toast(t(2)`Preview mode: ${answer.would_open} would have opened`, "info");
      }
    }

    function verdictCell(row) {
      if (!row.run) {
        return null;
      }
      const run = row.run;
      const fps = Number.isFinite(run.fps) ? t`scene ${fmt.fps(run.fps)} FPS` : null;
      return h("div", { class: "tl-verdict" },
        ui.badge(run.verdict || "—", run.tone === "ok" ? "ok" : run.tone === "bad" ? "bad" : run.tone === "warn" ? "warn" : "info"),
        fps ? h("span", { class: "muted" }, fps) : null);
    }

    async function loadLogs() {
      let list;
      try {
        list = await api.get("/api/maintenance/logs");
      } catch (err) {
        logsBody.replaceChildren(ui.banner({ kind: "bad", text: err.message }));
        return;
      }
      if (!list.logs.length) {
        logsBody.replaceChildren(ui.emptyState({ icon: "file-text", title: t("No logs"),
          text: !list.exists ? t("There is no log folder yet: the first launch will create it.")
            : own ? t("They will appear after the first launch.")
              : t("They will appear after a game launch with a log (-QuietLog or -Log).") }));
        return;
      }
      logsBody.replaceChildren(ui.table({
        columns: [
          { key: "modified", label: t("Modified", 1), nowrap: true, sortable: true, render: (r) => fmt.date(r.modified) },
          { key: "name", label: t("File"), mono: true, render: (r) => (r.kept
            ? h("span", {}, r.name, " ", ui.badge(t("saved"), "info")) : r.name) },
          { key: "bytes", label: t("Size"), align: "right", nowrap: true, sortable: true, render: (r) => fmt.bytes(r.bytes) },
          { key: "run", label: t("Launch"), render: verdictCell },
          { key: "actions", label: "", align: "right", nowrap: true, render: (r) => ui.row(
            ui.iconButton({ icon: "eye", label: t`Show ${r.name}`, size: "s", onClick: () => viewLog(r) }),
            ui.iconButton({ icon: "external", label: t`Open ${r.name} in editor`, size: "s",
              onClick: () => openThing({ what: "log", id: r.id }) })) },
        ],
        rows: list.logs,
      }));
    }

    async function viewLog(row) {
      let count = 400;
      const view = ui.logView({ nowrap: true, empty: t("The log is empty."), label: t`Log ${row.name}` });
      const info = h("div", { class: "stack" });
      async function load() {
        const tail = await api.get("/api/maintenance/logs/tail", { id: row.id, lines: count });
        view.setLines(tail.lines);
        ui.append(ui.clear(info),
          tail.error_line ? ui.banner({ kind: "warn", title: t("The log's last error"), text: tail.error_line }) : null,
          h("p", { class: "muted" }, t`${fmt.bytes(tail.bytes)}, modified ${fmt.date(tail.modified)}`
            + (tail.partial ? t`; the last ${fmt.count(tail.lines.length, ...pl("line|lines"))} are shown` : "")
            + t(". Color codes removed, lines longer than 2000 characters truncated.")));
      }
      const pick = ui.segmented({
        ariaLabel: t("How many lines to show"), size: "s", value: count,
        options: [{ value: 400, label: t("400 lines") }, { value: 1000, label: "1000" }, { value: 4000, label: "4000" }],
        onChange: (next) => {
          count = next;
          return load();
        },
      });
      await load();
      await dialog({
        title: row.name, icon: "file-text", size: "xl",
        body: [ui.row(pick), info, view],
        actions: [
          { label: t("Open in editor"), icon: "external", onClick: async () => {
            await openThing({ what: "log", id: row.id });
            return false;
          } },
          { label: t("Close"), kind: "primary", value: true, autofocus: true },
        ],
      }).open();
    }

    // ---------------------------------------------------------------- Сброс

    const resetBtn = ui.button({ label: t("Reset launcher settings"), icon: "undo", kind: "danger",
      onClick: () => resetSettings() });
    const resetCard = ui.card({
      title: t("Launcher settings"), icon: "undo",
      subtitle: t("Graphics, controls, appearance — the cognac\\*.json files. They are first copied to cognac\\backup-<time>; ")
        + t("launch history, profile measurements and game folders remain."),
      footer: ui.row(resetBtn),
    });
    const titleBtn = ui.button({ label: t("Restore the game's graphics to the original"), icon: "history",
      onClick: () => resetTitleGraphics() });
    const titleCard = own ? ui.card({
      title: t("Game graphics"), icon: "sliders",
      subtitle: t("Each launch of Cognac writes the game's graphics settings from the chosen profile: there is nothing to restore by hand."),
      footer: ui.row(ui.button({ label: t("Open \"Graphics\""), icon: "sliders", onClick: () => ctx.go("graphics") })),
    }) : ui.card({
      title: t("Game graphics"), icon: "history",
      subtitle: t("Before a launch the script writes the game's graphics settings file, and keeps the first file as settings.xml.original. ")
        + t("This button asks the next launch to restore it (-TitleGraphics original)."),
      footer: ui.row(titleBtn),
    });

    async function resetSettings() {
      const preview = await api.get("/api/maintenance/reset/settings");
      if (!preview.files.length) {
        ctx.toast(t("Nothing to reset: the launcher settings have not been written yet."), "info");
        return;
      }
      const yes = await ctx.confirm({
        title: t("Reset launcher settings?"),
        danger: true,
        text: t`These files will be copied to ${preview.folder}\\backup-<time> and deleted; the launcher will return to `
          + t("default settings.") + (preview.kept.length ? t` Remaining: ${preview.kept.join(", ")}.` : ""),
        items: preview.files,
        confirmLabel: t("Reset"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/reset/settings", { confirm: true });
      ctx.toast(answer.text, "ok");
      await ctx.refresh();
    }

    async function resetTitleGraphics() {
      const yes = await ctx.confirm({
        title: t("Restore the game's graphics to the original?"),
        text: t("The next launch will restore the game's graphics settings file to its first values (from settings.xml.original): ")
          + t("the \"Original game file\" set, anisotropy and individual switches \"As in the set\", motion blur ")
          + t("off, so nothing is written on top. The profile will become \"Custom settings\"; a graphics set can ")
          + t("be chosen again on the \"Graphics\" page."),
        confirmLabel: t("Restore"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/reset/title-graphics", { confirm: true });
      ctx.toast(answer.text, "ok");
      await ctx.refresh();
    }

    // ---------------------------------------------------------------- the report

    async function openReport() {
      const answer = await api.post("/api/maintenance/report", {});
      const job = await ctx.trackJob(answer.job);
      const result = ended(job, false);
      if (!result) {
        return;
      }
      lastReport = result.text;
      const text = h("pre", { class: "tl-report selectable", tabindex: "0", "aria-label": t("Report text") }, lastReport);
      await dialog({
        title: t("Diagnostics report"), icon: "file-text", size: "xl",
        body: [
          h("p", { class: "muted" }, t("Versions, builds, this PC, the profile and the last launches. The game folder path and user ")
            + t("name are replaced; there are no game files in the report. Paste it into a bug report.")),
          text,
        ],
        actions: [
          { label: t("Save to file"), icon: "save", onClick: async () => {
            const saved = await api.post("/api/maintenance/report/save", {});
            if (saved.saved) {
              ctx.toast(t`Saved: ${saved.saved}`, "ok");
            }
            return false;
          } },
          { label: t("Copy"), icon: "copy", onClick: async () => {
            const copied = await copyText(lastReport, text);
            ctx.toast(copied ? t("Report copied.") : t("The report text is selected: press Ctrl+C to copy it."),
              copied ? "ok" : "info");
            return false;
          } },
          { label: t("Close"), kind: "primary", value: true, autofocus: true },
        ],
      }).open();
    }

    // ---------------------------------------------------------------- layout

    const compare = compareSection(ctx, { dialog });
    el.append(
      ui.section({ title: t("File check") }, verifyCard),
      ui.section({ title: t("Shaders and cache") }, pair(cacheCard, prepCard)),
      ui.section({ title: t("Diagnostics") }, pair(own ? checkCard : dryCard, errorCard), outputCard),
      compare.el,
      ui.section({ title: t("Runtime") }, buildCard, pair(dlssCard, linkCard)),
      ui.section({ title: t("Logs") }, logsCard),
      ui.section({ title: t("Reset", 1) }, pair(resetCard, titleCard)),
    );

    function renderAll() {
      renderBanners();
      renderVerify();
      renderCache();
      renderDry();
      renderBuilds();
      renderDlss();
      renderShortcut();
      renderPrep();
      resetBtn.setDisabled(blocked());
      titleBtn.setDisabled(Boolean(data.config_error));
    }

    renderAll();
    loadLogs();
    loadError();
    const toCompare = () => {
      if (ctx.route()[0] === "compare") {
        compare.el.scrollIntoView({ block: "start" });
      }
    };
    compare.load().then(toCompare);
    ctx.on("route", toCompare);

    // Jobs of this module that were already running when the page opened: follow them.
    const running = data.jobs || {};
    for (const [name, job] of Object.entries(running)) {
      if (name === "verify-quick" || name === "verify-full") {
        followVerify(job.id);
      } else if (name === "cache-scan" || name === "cache-quarantine" || name === "cleanup") {
        cacheJob.follow(job.id).then((end) => ended(end, false)).then(reload);
      } else if (name === "dry-run") {
        dryJob.follow(job.id).then((end) => ended(end, false));
      } else if (name === "build" || name === "build-play" || name === "build-cognac") {
        buildJob.follow(job.id).then((end) => ended(end, false)).then(reload);
      } else if (name === "get-dlss") {
        dlssJob.follow(job.id).then((end) => ended(end, false)).then(reload);
      } else if (name === "prepare") {
        prepJob.follow(job.id).then((end) => ended(end, false));
      }
    }
    const state = ctx.state() || {};
    if (state.runner && state.runner.run) {
      showRun(state.runner.run);
    }
    let wasRunning = Boolean(data.game_running);
    let wasBusy = null;
    let wasStage = null;
    ctx.on("run", (run) => {
      showRun(run);
      const now = Boolean(run && run.running);
      if (now !== wasRunning) {
        wasRunning = now;
        reload();
      }
      // A start that begins or ends its preparation (-PrepareOnly, or a play start's shader stages) changes what
      // the cache's buttons may do.
      const busy = Boolean(run && run.busy);
      const stage = (run && run.stage) || null;
      if (busy !== wasBusy || stage !== wasStage) {
        wasBusy = busy;
        wasStage = stage;
        refreshBusy();
      }
      if (run && !run.busy && run.verdict) {
        loadLogs();
        loadError();
        compare.load();
      }
    });
    ctx.on("shaders", () => refreshBusy());
    // (a comparison's start, its end and the settings given back after it say so as a change of this module)
    ctx.on("changed", (what) => {
      if (what && what.module === "maintenance") {
        compare.load();
      }
    });
    ctx.every(10000, () => refreshBusy());

    return () => {};
  },
};
