// Cognac Launcher — page "Установка" (owner: INSTALL).
// The game folder (checked for game_scarlett_master.exe and against the package manifest by names and sizes), the
// data folder (-Data: shader and pipeline caches, saves), the runtime's builds, every folder a start uses with its
// drive's free room, the owner's Play-VIctory.cmd compared with the RTX-optimized profile, and a search of the
// drives (one level under each root, never a walk of a disk). Backend: backend/install.py, GET /api/install/overview,
// POST detect, use, cache-sizes, old-cache, move-data; folders are chosen with /api/appearance/pick-folder.

import { t, pl } from "../i18n.js";

export default {
  id: "install",
  title: t("Installation"),
  icon: "package",
  order: 14,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let info = null;
    let sizes = null;

    const detectBtn = ui.button({ label: t("Find on drives"), icon: "search", kind: "primary", onClick: detect });
    el.append(ui.pageHeader({
      title: t("Installation"),
      subtitle: t("Where the game is, where caches and saves are written, which runtime build launches it — ")
        + t("and what prevents a launch, if something is wrong."),
      actions: detectBtn,
    }));
    const statusBox = h("div", { class: "stack" });
    const detectBox = h("div");
    const gameBox = h("div");
    const dataBox = h("div");
    const buildsBox = h("div");
    const ownerBox = h("div");
    const foldersBox = h("div");
    const loading = ui.skeleton({ height: "10rem" });
    el.append(statusBox, detectBox, h("div", { class: "grid in-two" }, gameBox, dataBox), ownerBox, buildsBox,
      foldersBox, loading);

    async function load() {
      try {
        info = await api.get("/api/install/overview", null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          statusBox.replaceChildren(ui.banner({ kind: "bad", title: t("Installation information was not received"),
            text: err.message }));
        }
        return;
      }
      loading.remove();
      render();
    }

    // ---------------------------------------------------------------- a job, followed with a bar

    function jobBar() {
      const bar = ui.progress({ size: "s" });
      const root = h("div", { class: "in-job", hidden: true }, bar);
      root.follow = (id) => {
        root.hidden = false;
        bar.set({ label: t("Launch…"), value: null, text: "" });
        return ctx.trackJob(id, (job) => {
          const share = Number.isFinite(job.done) && Number.isFinite(job.total) && job.total > 0
            ? job.done / job.total : null;
          bar.set({ label: job.text || job.title || t("Running…"), value: share,
            text: share !== null ? fmt.share(share) : "" });
        }).then((job) => {
          root.hidden = true;
          if (job.state !== "done") {
            ctx.toast(job.state === "cancelled" ? t("Cancelled.") : (job.error || t("Failed.")),
              job.state === "cancelled" ? "info" : "bad");
          }
          return job;
        });
      };
      return root;
    }
    const sizesJob = jobBar();
    const moveJob = jobBar();

    // ---------------------------------------------------------------- the verdict

    function renderStatus() {
      const parts = [];
      if (info.problems.length) {
        parts.push(ui.banner({ kind: "bad", title: t("Launch is not possible"),
          text: h("ul", { class: "in-list" }, info.problems.map((text) => h("li", {}, text))) }));
      } else {
        parts.push(ui.banner({ kind: "ok", title: t("Installation is fine"),
          text: t`The game was found, the data folder is available. Profile: ${info.profile.name || "—"}.`,
          actions: ui.button({ label: t("To launch"), icon: "play", size: "s", onClick: () => ctx.go("home") }) }));
      }
      if (info.warnings.length) {
        parts.push(ui.banner({ kind: "warn", title: t("Please note"),
          text: h("ul", { class: "in-list" }, info.warnings.map((text) => h("li", {}, text))) }));
      }
      const format = info.format;
      if (format && format.error) {
        parts.push(ui.banner({ kind: "warn", title: t("Settings format"), text: format.error }));
      } else if (format && format.backup) {
        parts.push(ui.banner({ kind: "info", title: t`Settings converted to format ${format.format}`,
          text: t`The previous files were copied to ${format.backup}. ${fmt.list(format.done || [])}` }));
      }
      if (info.game_running) {
        parts.push(ui.banner({ kind: "info", title: t("Game running"),
          text: t("The data folder cannot be changed or moved while the game is running.") }));
      }
      statusBox.replaceChildren(...parts);
    }

    // ---------------------------------------------------------------- the game folder

    async function pick(what) {
      const answer = await api.post("/api/appearance/pick-folder", { what });
      if (answer.chosen) {
        ctx.toast(what === "game_dir" ? t("Game folder saved.") : t("Data folder saved."), "ok");
      }
      await load();
    }

    async function openFolder(what) {
      const answer = await api.post("/api/maintenance/open", { what });
      if (answer.preview) {
        ctx.toast(t(1)`Preview mode: ${answer.would_open} would have opened`, "info");
      }
    }

    function renderGame() {
      const game = info.game;
      const version = game.version;
      const rows = [
        [t("Folder"), game.path ? h("span", { class: "mono selectable" }, game.path) : t("not selected")],
        [t("Executable"), game.ok ? ui.chip({ label: t`${game.exe} present`, tone: "ok", icon: "check" })
          : ui.chip({ label: t`no ${game.exe}`, tone: "bad", icon: "x" })],
      ];
      if (version) {
        rows.push([t("Package version"), h("span", {}, version.verdict),
          version.matched ? null : fmt.list([
            version.missing.length ? t`missing: ${version.missing.slice(0, 3).join(", ")}${version.missing_count > 3 ? "…" : ""}` : null,
            version.wrong_size.length ? t`different size: ${version.wrong_size.slice(0, 3).join(", ")}` : null])]);
      } else if (game.ok) {
        rows.push([t("Package version"), t("this copy has no package manifest (game/xbox-*.json): nothing to compare against")]);
      }
      if (game.identity_version) {
        rows.push([t("Version in MicrosoftGame.Config"), game.identity_version]);
      }
      if (game.disk) {
        rows.push([t("Drive"), t`${game.disk.drive} — ${fmt.num(game.disk.free_gb, 1)} GB free of `
          + t`${fmt.num(game.disk.total_gb, 0)} GB`]);
      }
      gameBox.replaceChildren(ui.card({
        title: t("Game folder"), icon: "folder", tone: game.ok ? null : "bad",
        subtitle: t("The folder of the Xbox Series copy of the game that holds game_scarlett_master.exe. The launcher only reads it."),
        footer: ui.row(
          ui.button({ label: t("Choose…"), icon: "folder", size: "s", disabled: !info.can_pick,
            title: info.can_pick ? null : t("The folder picker does not open in preview mode"),
            onClick: () => pick("game_dir") }),
          game.ok ? ui.button({ label: t("Open"), icon: "external", size: "s", kind: "ghost",
            onClick: () => openFolder("game") }) : null),
      }, game.problem ? ui.banner({ kind: "bad", text: game.problem }) : null, ui.kv(rows)));
    }

    // ---------------------------------------------------------------- the data folder

    async function moveData() {
      const yes = await ctx.confirm({
        title: t("Move the data folder?"),
        text: t`The shader cache, pipelines and saves from ${info.data.path} will move to the folder you choose `
          + t("(empty or new). On another drive the files are copied and verified, and the old folder is renamed ")
          + t("to \".old-<time>\" next to itself — nothing is deleted. The game must be closed meanwhile."),
        confirmLabel: t("Choose a new folder"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/install/move-data", { confirm: true });
      if (!answer.chosen) {
        return;
      }
      const job = await moveJob.follow(answer.job);
      if (job.state === "done") {
        const result = job.result || {};
        ctx.toast(result.old_kept ? t`Moved to ${result.moved_to}. Old folder: ${result.old_kept}`
          : t`Moved to ${result.moved_to}.`, "ok");
      }
      await load();
    }

    function renderData() {
      const data = info.data;
      const rows = [
        [t("Folder"), h("span", { class: "mono selectable" }, data.path),
          data.set ? null : t("the launch script's default (none chosen)")],
        [t("Shader and pipeline cache"), h("span", { class: "mono" }, "cache-2"), "LEONIDA_CACHE_DIR"],
        [t("Saves"), h("span", { class: "mono" }, "data"), "LEONIDA_DATA_DIR"],
      ];
      if (data.disk) {
        rows.push([t("Drive"), t`${data.disk.drive} — ${fmt.num(data.disk.free_gb, 1)} GB free of `
          + t`${fmt.num(data.disk.total_gb, 0)} GB`]);
      }
      const busy = info.game_running;
      dataBox.replaceChildren(ui.card({
        title: t("Data folder (-Data)"), icon: "save", tone: data.problem ? "bad" : null,
        subtitle: t("The runtime writes translated shaders, built pipelines (PSO) and saves here."),
        footer: ui.row(
          ui.button({ label: t("Choose…"), icon: "folder", size: "s", disabled: !info.can_pick || busy,
            onClick: () => pick("data_dir") }),
          ui.button({ label: t("Move…"), icon: "swap", size: "s", kind: "ghost", disabled: !info.can_pick || busy,
            onClick: moveData }),
          ui.button({ label: t("Open"), icon: "external", size: "s", kind: "ghost", onClick: () => openFolder("data") })),
      }, data.problem ? ui.banner({ kind: "bad", text: data.problem }) : null, ui.kv(rows), moveJob));
    }

    // ---------------------------------------------------------------- the builds

    function renderBuilds() {
      const b = info.builds;
      const row = (id, label) => ({ id, label, ...b[id] });
      const inUse = info.build_in_use;
      buildsBox.replaceChildren(ui.card({
        title: t("Runtime builds (leonida.exe)"), icon: "package",
        subtitle: t("play is for playing (no extra checks), diag has diagnostics. The build is chosen on the \"Graphics\" page; ")
          + t("the \"RTX-optimized\" profile always launches play, like Play-VIctory.cmd."),
      }, ui.table({
        dense: true,
        columns: [
          { key: "label", label: t("Build"), render: (r) => ui.row(h("strong", {}, r.label),
            inUse === r.id ? ui.chip({ label: t("in use"), tone: "accent" }) : null) },
          { key: "exe", label: t("File"), render: (r) => (r.exe ? ui.chip({ label: t("present", 1), tone: "ok" })
            : ui.chip({ label: t("no"), tone: inUse === r.id ? "bad" : null })) },
          { key: "size_mb", label: t("Size"), align: "right", render: (r) => (r.exe ? t`${fmt.num(r.size_mb, 1)} MB` : "—") },
          { key: "built_at", label: t("Built"), render: (r) => (r.built_at ? fmt.date(r.built_at * 1000) : "—") },
          { key: "features", label: t("Features"), mono: true, render: (r) => r.features || "—" },
        ],
        rows: [row("play", "play"), row("diag", "diag")],
      }), ui.kv([
        ["DLSS SDK (nvngx_dlss.dll)", b.dlss_sdk ? t("present", 1) : t("missing: DLSS will not be available in the build")],
        [t("Streamline (DLSS frame generation)"), b.streamline ? t("present", 1) : t("no")],
        ["D3D12 Agility (D3D12Core.dll)", b.agility ? t("present next to the build") : t("missing (needed only on Windows 10)")],
      ])));
    }

    // ---------------------------------------------------------------- Play-VIctory.cmd

    async function useReference() {
      await api.post("/api/config/profile", { id: "rtx3060-next" });
      ctx.toast(t("\"RTX-optimized\" profile selected."), "ok");
      await load();
    }

    function renderOwner() {
      const owner = info.owner;
      if (!owner || !owner.found) {
        ownerBox.replaceChildren();
        return;
      }
      const body = [ui.kv([[t("File"), h("span", { class: "mono selectable" }, owner.path)]])];
      if (owner.error) {
        body.push(ui.banner({ kind: "warn", text: t`Could not compare: ${owner.error}.` }));
      } else if (owner.same) {
        body.push(ui.banner({ kind: "ok", title: t("Matches"),
          text: t("The \"RTX-optimized\" profile runs scripts\\play-d3d12.ps1 with the same switches as this file.") }));
      } else {
        body.push(ui.banner({ kind: "warn", title: t("There are differences"),
          text: t("Switches the profile passes differently from Play-VIctory.cmd:") }), ui.table({
          dense: true,
          columns: [
            { key: "switch", label: t("Switch"), mono: true },
            { key: "owner", label: "Play-VIctory.cmd", mono: true, render: (r) => showValue(r.owner) },
            { key: "launcher", label: t("Launcher"), mono: true, render: (r) => showValue(r.launcher) },
          ],
          rows: owner.differences,
        }));
      }
      const selected = info.profile.id === "rtx3060-next";
      ownerBox.replaceChildren(ui.card({
        title: t("Your launch: Play-VIctory.cmd"), icon: "terminal",
        subtitle: t("Found next to the game folder. The launcher compares it with the command of the \"RTX-optimized\" profile."),
        actions: selected ? ui.chip({ label: t("profile selected"), tone: "ok", icon: "check" })
          : ui.button({ label: t("Select this profile"), icon: "check", size: "s", onClick: useReference }),
      }, ...body));
    }

    function showValue(value) {
      if (value === true) {
        return t("(switch)");
      }
      return value === null || value === undefined ? "—" : String(value);
    }

    // ---------------------------------------------------------------- folders

    async function countSizes() {
      const answer = await api.post("/api/install/cache-sizes", {});
      const job = await sizesJob.follow(answer.job);
      if (job.state === "done") {
        sizes = job.result || {};
        renderFolders();
      }
    }

    async function oldCache() {
      const yes = await ctx.confirm({
        title: t("Quarantine the old cache?"),
        text: t("The cache\\ folder is the renderer's cache from before its change; the runtime reads only cache-2\\. It will be moved to ")
          + t("cache-quarantine\\ (not deleted): you can delete it later on the \"Storage\" page."),
        confirmLabel: t("Move"),
      });
      if (!yes) {
        return;
      }
      const answer = await api.post("/api/install/old-cache", { confirm: true });
      if (answer.job) {
        await sizesJob.follow(answer.job);
      } else if (answer.preview) {
        ctx.toast(t("Preview mode: nothing was moved."), "info");
      }
      await load();
    }

    function sizeOf(id) {
      const found = sizes && sizes[id];
      if (!sizes) {
        return "—";
      }
      return found ? t`${fmt.num(found.gb, 1)} GB · ${fmt.count(found.files, ...pl("file|files"))}` : t("no");
    }

    function renderFolders() {
      const oldExists = info.folders.some((f) => f.id === "old_cache" && f.exists);
      const kindText = { nvme: "NVMe", ssd: "SSD", hdd: "HDD" };
      foldersBox.replaceChildren(ui.card({
        title: t("Launch folders"), icon: "folder",
        subtitle: t("The launcher only shows the NVIDIA driver cache: it is shared by all games and cleaned by the driver itself."),
        actions: ui.row(
          ui.button({ label: t("Calculate sizes"), icon: "chart", size: "s", onClick: countSizes }),
          oldExists ? ui.button({ label: t("Remove old cache"), icon: "archive", size: "s", kind: "ghost",
            disabled: info.game_running, onClick: oldCache }) : null),
      }, sizesJob, ui.table({
        dense: true,
        columns: [
          { key: "label", label: t("What"), render: (r) => h("div", {}, h("strong", {}, r.label),
            h("div", { class: "muted in-note" }, r.note)) },
          { key: "path", label: t("Path"), mono: true, render: (r) => h("span", { class: "selectable" }, fmt.path(r.path, 56)) },
          { key: "drive", label: t("Drive"), render: (r) => fmt.list([r.drive, kindText[r.kind] || null]) || "—" },
          { key: "free_gb", label: t("Free"), align: "right",
            render: (r) => (Number.isFinite(r.free_gb) ? t`${fmt.num(r.free_gb, 1)} GB` : "—") },
          { key: "size", label: t("Used"), align: "right",
            render: (r) => (["cache", "pipelines", "old_cache", "quarantine", "saves"].includes(r.id) ? sizeOf(r.id) : "") },
          { key: "open", label: "", render: (r) => (r.exists ? ui.button({ label: t("Open"), icon: "external",
            size: "s", kind: "ghost", onClick: () => openFolder(r.open) }) : h("span", { class: "muted" }, t("no"))) },
        ],
        rows: info.folders,
      })));
    }

    // ---------------------------------------------------------------- detection

    async function detect() {
      const found = await api.post("/api/install/detect", {});
      renderDetected(found);
    }

    async function use(what, index) {
      info = await api.post("/api/install/use", { what, index });
      ctx.toast(what === "game_dir" ? t("Game folder selected.") : t("Data folder selected."), "ok");
      render();
    }

    function renderDetected(found) {
      if (!found) {
        detectBox.replaceChildren();
        return;
      }
      const gameRows = found.game_dir.map((g, index) => ({ ...g, index }));
      const dataRows = found.data_dir.map((d, index) => ({ ...d, index }));
      const current = (path, what) => (info && (what === "game_dir" ? info.game.path : info.data.path) || "")
        .toLowerCase() === String(path).toLowerCase();
      detectBox.replaceChildren(ui.card({
        title: t("Found on drives"), icon: "search",
        subtitle: t("Drive roots were looked through one level deep (folders with the words gta, leonida, victory, vice), ")
          + t("XboxGames, the variables VICTORY_GAME_DIR and LEONIDA_GAME_DIR. Whole drives are not walked."),
      }, h("h3", { class: "in-h" }, t("Game folders")), ui.table({
        dense: true, empty: t("No folder with game_scarlett_master.exe was found: choose it by hand."),
        columns: [
          { key: "path", label: t("Path"), mono: true },
          { key: "source", label: t("Where found") },
          { key: "exe", label: t("Executable"), render: (r) => (r.exe ? ui.chip({ label: t("present", 1), tone: "ok" })
            : ui.chip({ label: t("no"), tone: "bad" })) },
          { key: "use", label: "", render: (r) => (current(r.path, "game_dir") ? ui.chip({ label: t("selected") })
            : r.exe ? ui.button({ label: t("Use"), size: "s", onClick: () => use("game_dir", r.index) }) : null) },
        ],
        rows: gameRows,
      }), h("h3", { class: "in-h" }, t("Data folders")), ui.table({
        dense: true, empty: t("No data folders were found."),
        columns: [
          { key: "path", label: t("Path"), mono: true },
          { key: "source", label: t("Where found") },
          { key: "cache", label: t("Contents"), render: (r) => fmt.list([r.cache ? t("cache (cache-2)") : null,
            r.saves ? t("saves (data)") : null]) || (r.exists ? t("empty") : t("not created yet")) },
          { key: "use", label: "", render: (r) => (current(r.path, "data_dir") ? ui.chip({ label: t("selected") })
            : ui.button({ label: t("Use"), size: "s", disabled: info && info.game_running,
              onClick: () => use("data_dir", r.index) })) },
        ],
        rows: dataRows,
      })));
    }

    function render() {
      renderStatus();
      renderGame();
      renderData();
      renderOwner();
      renderBuilds();
      renderFolders();
      renderDetected(info.detected);
    }

    // The folders, the profile and the builds change from other pages too: read again, once per burst of changes.
    let reloadTimer = null;
    ctx.on("changed", (data) => {
      const module = data && data.module;
      if (module && !["install", "config", "appearance", "maintenance"].includes(module)) {
        return;
      }
      clearTimeout(reloadTimer);
      reloadTimer = setTimeout(() => load(), 400);
    });
    await load();
    return () => clearTimeout(reloadTimer);
  },
};
