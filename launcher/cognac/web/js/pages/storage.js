// Cognac Launcher — page "Хранилище" (owner: TOOLS).
// The PC's fixed drives, what takes room (counted by a job of backend/maintenance.py from the real folders), the
// folders with "open", and the clean-ups: each one shows what goes and how much it frees before anything is deleted.
// Saves and the game folder are never cleaned here; the shader cache only by its own red button. With a Cognac package
// as the active runtime (info.package) the folders are the package's own, and of its cache, saves and logs nothing is
// cleaned: the clean-ups left (info.cleanups) are of what another runtime left on this PC.

import { t, pl } from "../i18n.js";

const KINDS_NOTE = {
  game: t("your copy of the game"),
  cache: t("translated shaders and pipelines"),
  saves: t("game saves"),
  save_backups: t("ZIP copies and deleted saves"),
  quarantine: t("damaged cache files"),
  data_other: t("temporary files and game settings"),
  logs: t("launch logs and measurements"),
  captures: t("F9 snapshots"),
  screenshots: t("F4 screenshots"),
  dxcache: t("driver cache shared by all games"),
  builds: t("leonida.exe and build files"),
  runtime: t("Cognac.exe, its libraries and profiles"),
  mods: t("the .dll and .asi files Cognac loads"),
  former: t("what runtime updates replaced"),
  other: t("caches, saves and logs Cognac does not read"),
};

const CLEANUP_CARDS = [
  {
    kind: "logs", title: t("Old logs"), icon: "file-text",
    text: t("play-*.log older than the last five (the launch script usually deletes them itself) and measure-* measurement folders, ")
      + t("except the five newest. The kept folder is not touched."),
  },
  {
    kind: "quarantine", title: t("Cache quarantine"), icon: "archive",
    text: t("Damaged cache files the check moved here. If the game works normally, they are not needed."),
  },
  {
    kind: "captures", title: t("Old frame captures"), icon: "image",
    text: t("F9 snapshots in the captures folder changed before the chosen age."),
  },
  {
    kind: "shader-cache", title: t("Shader cache"), icon: "trash", danger: true,
    text: t("Deletes the translated shaders, built pipelines and pictures (cache-2). Needed only when the cache is broken: ")
      + t("the next launch rebuilds everything, which takes minutes."),
  },
];

export default {
  id: "storage",
  title: t("Storage"),
  icon: "hard-drive",
  order: 80,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let info = null;
    let view = "all";
    let captureDays = 30;

    // ---------------------------------------------------------------- a job bar (as on the tools page)

    function jobBar() {
      const bar = ui.progress({ size: "s" });
      let jobId = null;
      const cancel = ui.button({
        label: t("Cancel"), icon: "x", kind: "ghost", size: "s",
        onClick: () => (jobId ? api.post(`/api/jobs/${encodeURIComponent(jobId)}/cancel`, {}) : null),
      });
      const root = h("div", { class: "st-job", hidden: true }, h("div", { class: "st-job__bar" }, bar), cancel);
      root.busy = () => jobId !== null;
      root.follow = (id) => {
        jobId = id;
        root.hidden = false;
        bar.set({ label: t("Launch…"), value: null, text: "" });
        cancel.setDisabled(false);
        return ctx.trackJob(id, (job) => {
          const share = Number.isFinite(job.done) && Number.isFinite(job.total) && job.total > 0
            ? job.done / job.total : null;
          bar.set({ label: job.cancel_requested ? t("Cancelling…") : (job.text || job.title || t("Running…")),
            value: share, text: share !== null ? fmt.share(share) : "" });
          cancel.setDisabled(Boolean(job.cancel_requested));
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

    function ended(job, quiet) {
      if (job.state === "done") {
        if (!quiet) {
          ctx.toast((job.result && job.result.text) || job.text || t("Done."), "ok");
        }
        return job.result || {};
      }
      ctx.toast(job.state === "cancelled" ? t("Cancelled.") : (job.error || t("Failed.")),
        job.state === "cancelled" ? "info" : "bad");
      return null;
    }

    const files = (n) => fmt.count(n, ...pl("file|files"));
    // What a clean-up plan removes, in words: "3 папки", "5 файлов", "2 файла и 1 папку".
    const planWhat = (plan) => fmt.list([
      plan.files ? files(plan.files) : null,
      plan.folders ? fmt.count(plan.folders, ...pl("folder|folders", 1)) : null,
    ]);

    // ---------------------------------------------------------------- frame

    const scanBtn = ui.button({ label: t("Recount"), icon: "refresh", kind: "primary", onClick: () => rescan(true) });
    el.append(ui.pageHeader({
      title: t("Storage"),
      subtitle: t("Where the game, caches and saves are, how much space they take and what can be safely removed."),
      actions: scanBtn,
    }));
    const scanJob = jobBar();
    const loading = h("div", { class: "stack" }, ui.skeleton({ height: "8rem" }), ui.skeleton({ height: "12rem" }));
    el.append(scanJob, loading);

    try {
      info = await api.get("/api/maintenance/storage", null, { signal: ctx.signal });
    } catch (err) {
      loading.replaceWith(ui.banner({ kind: "bad", title: t("Storage did not open"), text: err.message }));
      return () => {};
    }
    loading.remove();

    async function reload() {
      try {
        info = await api.get("/api/maintenance/storage", null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          ctx.toast(err.message, "bad");
        }
        return;
      }
      renderAll();
    }

    async function rescan(force) {
      const answer = await api.post("/api/maintenance/storage/scan", { force: Boolean(force) });
      await followScan(answer.job);
    }

    async function followScan(id) {
      scanBtn.setDisabled(true);
      try {
        const job = await scanJob.follow(id);
        ended(job, true);
      } finally {
        scanBtn.setDisabled(false);
      }
      await reload();
    }

    // ---------------------------------------------------------------- Диски

    const disksBody = h("div");

    function diskCard(disk) {
      const share = disk.total > 0 ? disk.used / disk.total : null;
      const freeShare = disk.total > 0 ? disk.free / disk.total : 1;
      const tone = freeShare < 0.08 ? "bad" : freeShare < 0.15 ? "warn" : null;
      return ui.card({ title: t`Drive ${disk.drive}`, icon: "hard-drive", tone: tone === "bad" ? "bad" : null },
        ui.progress({ label: t("Used"), value: share, text: fmt.share(share), tone, size: "l" }),
        ui.row(ui.num(fmt.bytes(disk.free)), h("span", { class: "muted" }, t`free of ${fmt.bytes(disk.total)}`)),
        disk.roles.length
          ? ui.row(...disk.roles.map((role) => ui.chip({ label: role, tone: "accent" })))
          : h("p", { class: "muted" }, t("The launcher keeps nothing here.")));
    }

    function renderDisks() {
      disksBody.replaceChildren(info.disks.length
        ? h("div", { class: "grid st-fit" }, info.disks.map(diskCard))
        : ui.emptyState({ icon: "hard-drive", title: t("No drives found"), text: t("Windows did not name any drive.") }));
    }

    // ---------------------------------------------------------------- Что занимает место

    const usageBody = h("div", { class: "stack" });
    const viewPick = ui.segmented({
      ariaLabel: t("What to show"), size: "s", value: view,
      options: [{ value: "all", label: t("Everything") }, { value: "nogame", label: t("Without the game") }],
      onChange: (next) => {
        view = next;
        renderUsage();
      },
    });
    const usageCard = ui.card({ title: t("By kind of data"), icon: "chart", actions: viewPick,
      subtitle: info.package ? t("The game, Cognac, its cache, saves and logs — by the real sizes of the folders.")
        : t("Game, caches, saves, logs and builds — by the real sizes of the folders.") }, usageBody);

    function drivesOf(id) {
      const folder = info.scan && info.scan.folders ? info.scan.folders[id === "data_other" ? "data" : id] : null;
      const path = folder && folder.path;
      return typeof path === "string" && /^[A-Za-z]:/.test(path) ? path.slice(0, 2).toUpperCase() : null;
    }

    function renderUsage() {
      usageBody.replaceChildren();
      const scan = info.scan;
      if (!scan || !Array.isArray(scan.kinds)) {
        usageBody.append(scanJob.busy()
          ? ui.skeleton({ lines: 3 })
          : ui.emptyState({ icon: "chart", title: t("Not counted yet"),
            text: t("Press \"Recount\": the launcher will walk the folders and count their size.") }));
        return;
      }
      const kinds = scan.kinds.filter((kind) => kind.bytes > 0 && (view === "all" || kind.id !== "game"));
      const total = kinds.reduce((sum, kind) => sum + kind.bytes, 0);
      if (!total) {
        usageBody.append(ui.emptyState({ compact: true, icon: "chart", title: t("Empty"),
          text: t("There is nothing in the folders the launcher knows yet.") }));
        return;
      }
      const summary = kinds.map((kind) => `${kind.label}: ${fmt.bytes(kind.bytes)}`).join("; ");
      usageBody.append(
        ui.row(ui.stat({ label: view === "all" ? t("Total in known folders") : t("Total without the game"), value: fmt.bytes(total),
          size: "l", tone: "gradient", plain: true }),
        h("span", { class: "muted" }, t`counted ${fmt.ago(scan.at)}`)),
        h("div", { class: "st-bar", role: "img", "aria-label": summary },
          kinds.map((kind) => h("div", {
            class: "st-bar__seg", dataset: { kind: kind.id }, title: `${kind.label}: ${fmt.bytes(kind.bytes)}`,
            style: { flexGrow: String(kind.bytes / total) },
          }))),
        h("ul", { class: "st-legend" }, kinds.map((kind) => h("li", { class: "st-legend__item" },
          h("span", { class: "st-legend__swatch", dataset: { kind: kind.id }, "aria-hidden": "true" }),
          h("span", { class: "st-legend__name" }, kind.label,
            h("span", { class: "st-legend__note" }, KINDS_NOTE[kind.id] || "")),
          drivesOf(kind.id) ? ui.badge(drivesOf(kind.id)) : h("span"),
          h("span", { class: "st-legend__size" }, ui.num(fmt.bytes(kind.bytes))),
          h("span", { class: "st-legend__share muted" }, fmt.share(kind.bytes / total))))),
      );
      const game = scan.folders && scan.folders.game;
      if (game && game.cached) {
        usageBody.append(h("p", { class: "muted" }, t("The game folder size is taken from the previous count: nothing has been added to it ")
          + t("or removed since. \"Recount\" walks it again.")));
      }
    }

    // ---------------------------------------------------------------- Папки

    const foldersBody = h("div");

    async function openFolder(row) {
      const answer = await api.post("/api/maintenance/open", { what: row.id });
      if (answer && answer.preview) {
        ctx.toast(t`Preview mode: the folder ${answer.would_open} would have opened`, "info");
      }
    }

    function renderFolders() {
      foldersBody.replaceChildren(ui.table({
        caption: t("Launcher folders"),
        columns: [
          { key: "label", label: t("Folder"), render: (r) => h("div", { class: "st-folder" },
            h("span", { class: "st-folder__name" }, r.label), h("span", { class: "muted" }, r.hint)) },
          { key: "path", label: t("Path"), render: (r) => (r.path
            ? h("span", { class: "mono st-path", title: r.path }, fmt.path(r.path, 56)) : h("span", { class: "dim" }, t("not selected"))) },
          { key: "bytes", label: t("Size"), align: "right", nowrap: true, sortable: true,
            sortValue: (r) => (Number.isFinite(r.bytes) ? r.bytes : -1),
            render: (r) => (!r.exists ? h("span", { class: "dim" }, t("no folder"))
              : Number.isFinite(r.bytes) ? ui.num(fmt.bytes(r.bytes)) : null) },
          { key: "files", label: t("Files", 1), align: "right", nowrap: true,
            render: (r) => (r.exists && Number.isFinite(r.files) ? fmt.int(r.files) : null) },
          { key: "open", label: "", align: "right", render: (r) => ui.iconButton({
            icon: "folder-open", label: t`Open: ${r.label}`, size: "s", disabled: !r.exists,
            onClick: () => openFolder(r) }) },
        ],
        rows: info.folders,
      }));
    }

    // ---------------------------------------------------------------- Очистка

    const cleanupJob = jobBar();
    const cleanupButtons = [];

    async function cleanup(kind) {
      const query = kind === "captures" ? { kind, days: captureDays } : { kind };
      const plan = await api.get("/api/maintenance/cleanup", query);
      if (!plan.count) {
        ctx.toast(t`${plan.title}: nothing to delete.`, "info");
        return;
      }
      const items = plan.items.slice(0, 30).map((item) => `${item.name} — ${fmt.bytes(item.bytes)}`);
      if (plan.count > items.length) {
        items.push(t`… and ${plan.count - items.length} more`);
      }
      const cost = plan.cost
        ? t`\n\nThe next launch will translate the shaders and build the pipelines again: that takes minutes (${plan.cost}).` : "";
      const yes = await ctx.confirm({
        title: t`${plan.title}: delete ${planWhat(plan)}?`,
        danger: true,
        text: t`${fmt.bytes(plan.bytes)} will be freed on ${plan.folder}. Deletion cannot be undone.${cost}`,
        items,
        confirmLabel: t`Delete ${fmt.bytes(plan.bytes)}`,
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/maintenance/cleanup", { plan: plan.plan, confirm: true });
      cleanupButtons.forEach((btn) => btn.setDisabled(true));
      try {
        ended(await cleanupJob.follow(answer.job));
      } finally {
        cleanupButtons.forEach((btn) => btn.setDisabled(false));
      }
      await rescan(false);
    }

    const offered = CLEANUP_CARDS.filter((entry) => !Array.isArray(info.cleanups) || info.cleanups.includes(entry.kind));
    const cleanupCards = offered.map((entry) => {
      const btn = ui.button({
        label: entry.danger ? t("Clear shader cache") : t("Review and clear"),
        icon: entry.danger ? "trash" : "search", kind: entry.danger ? "danger" : "secondary",
        onClick: () => cleanup(entry.kind),
      });
      cleanupButtons.push(btn);
      let extra = null;
      if (entry.kind === "captures") {
        extra = ui.field({
          label: t("Older than"), stack: false,
          control: ui.select({
            ariaLabel: t("Older than how many days"), value: captureDays,
            options: [{ value: 7, label: t("7 days") }, { value: 30, label: t("30 days") }, { value: 90, label: t("90 days") },
              { value: 365, label: t("a year") }],
            onChange: (next) => {
              captureDays = next;
            },
          }),
        });
      }
      return ui.card({ title: entry.title, icon: entry.icon, tone: entry.danger ? "bad" : null,
        footer: ui.row(btn) }, h("p", { class: "st-text" }, entry.text), extra);
    });

    // ---------------------------------------------------------------- layout

    el.append(
      ui.section({ title: t("Drives"), description: t("All fixed drives of this PC and what the launcher keeps on them.") }, disksBody),
      ui.section({ title: t("What takes up space") }, usageCard),
      ui.section({ title: t("Folders"), description: info.package
        ? t("They open in Explorer. Cognac keeps its cache, saves and logs in its own folder.")
        : t("They open in Explorer. Paths are set on the \"Settings\" page."),
        actions: ui.button({ label: t("Settings"), icon: "settings", size: "s", kind: "ghost",
          onClick: () => ctx.go("settings") }) },
        ui.card({ flush: true }, foldersBody)),
      ui.section({ title: t("Cleanup"), description: !info.package
        ? t("Each cleanup first shows what will go and how much space will be ")
          + t("freed. This page does not touch saves or the game folder.")
        : cleanupCards.length
          ? t("What another runtime left on this PC: each cleanup first shows what will go. The cache, saves and logs of Cognac are not touched.")
          : null },
      cleanupJob, cleanupCards.length ? ui.grid({ min: "17rem" }, ...cleanupCards)
        : ui.card({}, ui.emptyState({ compact: true, icon: "check-circle", title: t("Nothing to clean up"),
          text: t("The launcher does not delete the cache, saves and logs of Cognac; another runtime left nothing on this PC.") }))),
    );

    function renderAll() {
      renderDisks();
      renderUsage();
      renderFolders();
    }

    renderAll();
    if (info.running && info.running.state === "running") {
      if (info.running.name === "storage-scan") {
        followScan(info.running.id);
      } else {
        cleanupJob.follow(info.running.id).then((job) => ended(job, true)).then(reload);
      }
    } else if (!info.scan) {
      rescan(false).catch((err) => ctx.toast(err.message, "bad"));
    }
    ctx.on("changed", (change) => {
      if (change && change.module === "maintenance" && !scanJob.busy()) {
        reload();
      }
    });
    return () => {};
  },
};
