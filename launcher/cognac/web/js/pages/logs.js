// Cognac Launcher — page "Журналы" (owner: TOOLS).
// The launches' logs, newest first, each with the verdict of its run when that is known; the end of a log with its last
// error line; and the line of the last error of this session's output. With a Cognac package as the active runtime they
// are its own (logs\play.log, prewarm.log and the named sessions of logs\runs); else the ones the other project's start
// script writes into %LOCALAPPDATA%\Leonida\logs (play-*.log). Read only: nothing is deleted here.
// Backend: backend/maintenance.py, GET /api/maintenance/logs, /logs/tail, /logs/last-error, POST /api/maintenance/open.

import { t, pl } from "../i18n.js";

const TAIL_CHOICES = [200, 1000, 5000];

export default {
  id: "logs",
  title: t("Logs"),
  icon: "list",
  order: 65,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let list = null;
    let chosen = null;
    let count = TAIL_CHOICES[0];
    let onlyErrors = false;

    const openFolderBtn = ui.button({ label: t("Open folder"), icon: "folder", onClick: () => open({ what: "logs" }) });
    const reloadBtn = ui.button({ label: t("Reload"), icon: "refresh", kind: "primary", onClick: () => loadList() });
    el.append(ui.pageHeader({
      title: t("Logs"),
      subtitle: t("Logs of launches written by the launch script: what happened at start, how the game ended and where ")
        + t("an error happened."),
      actions: ui.row(openFolderBtn, reloadBtn),
    }));
    const lastErrorBox = h("div");
    const listBox = h("div", {}, ui.skeleton({ height: "8rem" }));
    const viewer = ui.logView({ lines: [], empty: t("Choose a log in the list."), max: 6000 });
    const viewerHead = h("div", { class: "lg-head" });
    const viewerCard = ui.card({ title: t("Contents"), icon: "file" }, viewerHead, viewer);
    el.append(lastErrorBox, h("div", { class: "grid lg-two" }, listBox, viewerCard));

    async function open(body) {
      const answer = await api.post("/api/maintenance/open", body);
      if (answer.preview) {
        ctx.toast(t(2)`Preview mode: ${answer.would_open} would have opened`, "info");
      }
    }

    async function loadLastError() {
      try {
        const found = await api.get("/api/maintenance/logs/last-error", null, { signal: ctx.signal });
        lastErrorBox.replaceChildren(found && found.line ? ui.banner({ kind: "bad",
          title: found.source === "output" ? t("Last error in the launcher's output") : t("Last error of the previous launch"),
          text: h("span", { class: "mono selectable" }, found.line) }) : "");
      } catch (err) {
        if (!err.aborted) {
          lastErrorBox.replaceChildren();
        }
      }
    }

    async function loadList() {
      try {
        list = await api.get("/api/maintenance/logs", null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          listBox.replaceChildren(ui.banner({ kind: "bad", title: t("The log list was not received"), text: err.message }));
        }
        return;
      }
      renderList();
      loadLastError();
      if (!chosen && list.logs.length) {
        show(list.logs[0].id);
      }
    }

    function renderList() {
      const card = ui.card({
        title: t("Launches"), icon: "list",
        subtitle: list.package
          ? t`${fmt.path(list.folder, 60)} · play.log is written anew at every launch, the named sessions stay in runs`
          : t`${fmt.path(list.folder, 60)} · the last ${list.kept} are kept (the script deletes old ones itself)`,
      }, list.exists ? ui.table({
        dense: true, empty: t("No logs yet: they will appear after the first launch."),
        onRowClick: (row) => show(row.id),
        columns: [
          { key: "name", label: t("Log"), mono: true, render: (r) => h("span", { class: r.id === chosen ? "lg-on" : "" },
            r.name, r.kept ? ` · ${t("kept", 1)}` : "") },
          { key: "modified", label: t("When"), render: (r) => fmt.date(r.modified) },
          { key: "bytes", label: t("Size"), align: "right", render: (r) => fmt.bytes(r.bytes) },
          { key: "run", label: t("Result"), render: (r) => (r.run ? ui.chip({ label: r.run.verdict_text || r.run.verdict || "—",
            tone: r.run.tone || null }) : "") },
        ],
        rows: list.logs,
      }) : ui.emptyState({ compact: true, icon: "folder", title: t("There is no log folder yet"),
        text: t("It will appear after the first game launch.") }));
      listBox.replaceChildren(card);
    }

    async function show(id) {
      chosen = id;
      if (list) {
        renderList();
      }
      let tail;
      try {
        tail = await api.get("/api/maintenance/logs/tail", { id, lines: String(count) }, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          ctx.toast(err.message, "bad");
        }
        return;
      }
      if (chosen !== id) {
        return;
      }
      const lines = onlyErrors
        ? tail.lines.filter((line) => /\b(error|fatal|panic|failed|exception|warn(ing)?)\b|ошибк/i.test(line))
        : tail.lines;
      viewer.setLines(lines);
      const head = ui.row(
        h("strong", { class: "mono" }, tail.name),
        h("span", { class: "muted" }, `${fmt.date(tail.modified)} · ${fmt.bytes(tail.bytes)}`
          + (tail.partial ? t` · last ${fmt.count(tail.lines.length, ...pl("line|lines"))}` : "")),
        ui.segmented({ ariaLabel: t("How many lines"), size: "s", value: String(count),
          options: TAIL_CHOICES.map((n) => ({ value: String(n), label: String(n) })),
          onChange: (next) => {
            count = Number(next);
            show(id);
          } }),
        ui.toggle({ label: t("Errors and warnings only"), checked: onlyErrors, onChange: (on) => {
          onlyErrors = on;
          show(id);
        } }),
        ui.button({ label: t("Open in editor"), icon: "external", size: "s", kind: "ghost",
          onClick: () => open({ what: "log", id }) }),
      );
      viewerHead.replaceChildren(head, ...(tail.error_line ? [ui.banner({ kind: "bad", title: t("Last error in the log"),
        text: h("span", { class: "mono selectable" }, tail.error_line) })] : []));
    }

    let timer = null;
    ctx.on("run", () => {
      // A start that ended has written its log: the list grows.
      clearTimeout(timer);
      timer = setTimeout(() => loadList(), 1500);
    });
    await loadList();
    return () => clearTimeout(timer);
  },
};
