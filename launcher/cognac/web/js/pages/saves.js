// Cognac Launcher — page "Сохранения" (owner: LIBRARY).
// The game's save containers as tools/leonida_saves.py reads them (backend/library.py), of the active Cognac package (its
// own data folder) or under the launcher's data folder for another runtime:
// the containers with size, date, version and what their bytes are; a backup of one or all (a ZIP in save-backups),
// restore from a backup (the current saves are backed up first), a copy under a new name, delete (moved to
// save-backups\deleted, never erased), export and import of one blob through the PC's own file dialog, and a
// read-only view of a blob's bytes. Every change is refused while the game runs (or this launcher prepares its
// shaders), and the page says so and greys it.

import { t, pl } from "../i18n.js";

const STATUS = {
  packed: { label: t("packed"), tone: "info" },
  plain: { label: t("open ASAV"), tone: "ok" },
  broken: { label: t("damaged"), tone: "bad" },
  unknown: { label: t("unknown format"), tone: null },
};

const BACKUP_KIND = {
  "before-restore": { label: t("before restore"), tone: "info" },
  "before-import": { label: t("before import"), tone: "info" },
  manual: { label: t("manual"), tone: null },
};

const FIELD_NAMES = {
  version: t("ASAV version"),
  asav_kind: t("View"),
  mode: t("Mode"),
  payload_offset: t("Body start"),
  time: t("Time (as recorded)"),
  title: t("Header"),
  slot: t("Slot"),
};

export default {
  id: "saves",
  title: t("Saves"),
  icon: "save",
  order: 50,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let data = null;
    // "running": the saves may not be changed now (library's busy: the game, or the shader preparation); "reason":
    // why ("prepare" is the shader preparation of this launcher, anything else a running game).
    const busyOf = (s) => Boolean(s && (s.busy !== undefined ? s.busy : s.game_running));
    let running = busyOf((ctx.state() || {}).library);
    let reason = ((ctx.state() || {}).library || {}).running_reason || null;
    const whyNot = () => (reason === "prepare" ? t("Shader preparation is running") : t("Game running"));

    const mono = (text) => h("span", { class: "mono selectable" }, text);
    const nameOf = (c) => c.display || c.name || c.folder;

    function kindLabel(blob) {
      if (!blob.present) {
        return t("no file");
      }
      if (blob.kind === "asav") {
        return blob.packed ? t("ASAV, packed") : t("ASAV, open");
      }
      if (blob.kind === "text") {
        return t("text");
      }
      return blob.packed ? t("packed", 1) : t("unknown format");
    }

    async function openFolder(what) {
      const answer = await api.post("/api/library/saves/open", { what });
      if (answer && answer.preview) {
        ctx.toast(t`Preview mode: the folder ${answer.would_open} would have opened`, "info");
      }
    }

    // ---- actions

    async function backup(id) {
      const answer = await api.post("/api/library/saves/backup", id ? { id } : {});
      await ctx.trackJob(answer.job);
      await load();
    }

    async function restore(b) {
      const names = b.containers.map((c) => c.name);
      const ok = await ctx.confirm({
        title: t("Restore from the backup?"),
        text: t`Backup "${b.name}" from ${fmt.date(b.modified)}. Saves that also exist now will be replaced `
          + t("by saves from it; the others will stay as they are.\n\nBefore that, all current saves will be copied ")
          + t("to save-backups (a before-restore copy), so the restore can be undone the same way."),
        items: names,
        danger: true,
        confirmLabel: t("Restore", 1),
        icon: "history",
      });
      if (!ok) {
        return;
      }
      const answer = await api.post("/api/library/saves/restore", { name: b.name, confirm: true });
      const job = await ctx.trackJob(answer.job);
      if (job.state === "done" && job.result && job.result.before) {
        ctx.toast(t`The saves from before the restore are in ${job.result.before}`, "info", { timeout: 8000 });
      }
      await load();
    }

    async function remove(c) {
      const ok = await ctx.confirm({
        title: t`Delete save "${nameOf(c)}"?`,
        text: t("Its folder will be moved to save-backups\\deleted: nothing is erased, and it can be brought back by hand."),
        items: [c.folder],
        danger: true,
        confirmLabel: t("Delete"),
        icon: "trash",
      });
      if (!ok) {
        return;
      }
      const answer = await api.post("/api/library/saves/delete", { id: c.id, confirm: true });
      ctx.toast(t`"${answer.name}" moved to ${answer.moved_to}`, "ok");
      await load();
    }

    async function duplicateDialog(c) {
      const base = String(c.name || c.folder).split("/").pop().replace(/[^A-Za-z0-9_.-]+/g, "_");
      const input = ui.input({ value: `${base}_copy`.slice(0, 200), mono: true, block: true, maxLength: 256 });
      const errorHost = h("div");
      let dialog = null;
      const create = async () => {
        errorHost.replaceChildren();
        try {
          const answer = await api.post("/api/library/saves/duplicate", { id: c.id, name: input.getValue().trim() });
          ctx.toast(t`Copy "${answer.name}" created`, "ok");
          return true;
        } catch (err) {
          errorHost.replaceChildren(ui.banner({ kind: "bad", text: err.message }));
          return false;
        }
      };
      dialog = ui.modal({
        title: t`Copy of "${nameOf(c)}"`,
        icon: "copy",
        body: [
          h("p", {}, t("The copy gets its own folder and a manifest with the new name. The original save does not change.")),
          ui.field({ label: t("Copy name"), hint: t("Latin letters, digits, \"_\", \".\" and \"-\"; no spaces, \"/\" or \"..\"."),
            control: input, stack: true }),
          errorHost,
        ],
        actions: [
          { label: t("Cancel", 1), kind: "ghost", value: false },
          { label: t("Create copy"), kind: "primary", icon: "copy", value: true, onClick: create },
        ],
      });
      dialog.el.classList.add("page-saves-dialog");
      input.control.addEventListener("keydown", async (event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          if (await create()) {
            dialog.close(true);
          }
        }
      });
      const opened = dialog.open();
      input.control.focus();
      input.control.select();
      if (await opened) {
        await load();
      }
    }

    async function exportBlob(c, b) {
      const answer = await api.post("/api/library/saves/export", { id: c.id, index: b.index });
      if (!answer.cancelled) {
        ctx.toast(t`Block "${b.name}" saved: ${answer.saved}`, "ok", { timeout: 8000 });
      }
    }

    async function importBlob(c, b, details) {
      const ok = await ctx.confirm({
        title: t`Replace block "${b.name}"?`,
        text: t`First the launcher makes a backup "${nameOf(c)}", then writes the chosen file as a new version `
          + t`v${(c.highest || c.version || 0) + 1}; the old version stays next to it.\n\nThe header block does not change. `
          + t("If the new block's size is different, the header will not match it and the game may reject the save."),
        danger: true,
        confirmLabel: t("Choose file…"),
        icon: "upload",
      });
      if (!ok) {
        return;
      }
      const answer = await api.post("/api/library/saves/import", { id: c.id, index: b.index, confirm: true });
      if (answer.cancelled) {
        return;
      }
      ctx.toast(t`Written as v${answer.version}. Copy before the replacement: ${answer.backup}`, "ok", { timeout: 8000 });
      if (answer.size_changed) {
        ctx.toast(t("The block size changed, but the save header is the same: the game may not accept it."), "warn",
          { timeout: 10000 });
      }
      if (details) {
        details.close(true);
      }
      await load();
    }

    async function viewBlob(c, b) {
      const view = await api.get("/api/library/saves/blob", { id: c.id, index: b.index });
      const fields = Object.entries(view.fields || {}).filter(([key]) => FIELD_NAMES[key])
        .map(([key, value]) => [FIELD_NAMES[key], value === null || value === undefined || value === "" ? null
          : (key === "title" || key === "slot" ? mono(String(value)) : String(value))]);
      const body = [
        ui.banner({ kind: view.packed ? "warn" : "info", title: view.packed ? t("Packed: view only") : t("View only"),
          text: view.explanation }),
        ui.kv([
          [t("Size"), fmt.bytes(view.size)],
          [t("Entropy"), t`${fmt.num(view.payload_entropy ?? view.entropy, 2)} of 8 bits per byte`,
            view.whole ? null : t("over the first 64 MB")],
          ...fields,
        ]),
        h("h3", { class: "saves-dialog__h" }, view.size > 4096 ? t("First 4 KB") : t("Bytes")),
        h("pre", { class: "saves-dialog__hex selectable", tabindex: "0", "aria-label": t("Block bytes") }, view.hexdump),
      ];
      if (view.strings && view.strings.length) {
        body.push(h("h3", { class: "saves-dialog__h" }, t`Strings (${view.strings.length})`));
        body.push(h("pre", { class: "saves-dialog__hex saves-dialog__strings selectable", tabindex: "0" },
          view.strings.join("\n")));
      }
      const dialog = ui.modal({
        title: `${view.container}: ${view.blob}`,
        icon: "file-text",
        size: "xl",
        body,
        actions: [{ label: t("Close"), kind: "primary", value: true, autofocus: true }],
      });
      dialog.el.classList.add("page-saves-dialog");
      await dialog.open();
    }

    function openDetails(c) {
      let dialog = null;
      const blobs = c.blobs.map((b) => ui.card({
        tile: true,
        title: b.name,
        subtitle: `${fmt.bytes(b.size)} · ${kindLabel(b)}`,
        icon: b.packed ? "lock" : "file",
        tone: b.present ? null : "bad",
        actions: h("div", { class: "row" },
          ui.button({ label: t("Bytes"), icon: "eye", kind: "ghost", size: "s", disabled: !b.present,
            onClick: () => viewBlob(c, b) }),
          ui.button({ label: t("Export…"), icon: "download", size: "s", disabled: running || !b.present,
            title: running ? whyNot() : t("Save a copy of the block to a file"), onClick: () => exportBlob(c, b) }),
          ui.button({ label: t("Import…"), icon: "upload", size: "s", disabled: running || !b.present || !c.version,
            title: running ? whyNot() : t("Replace the block with your own file (with a backup)"),
            onClick: () => importBlob(c, b, dialog) })),
      },
      b.entropy !== null && b.entropy !== undefined
        ? h("p", { class: "muted" }, t`Entropy ${fmt.num(b.payload_entropy ?? b.entropy, 2)} of 8 bits per byte `
          + t("(over the first megabyte): ") + (b.packed ? t("compressed or encrypted.") : t("does not look compressed."))) : null));
      const status = STATUS[c.status] || STATUS.unknown;
      dialog = ui.modal({
        title: nameOf(c),
        icon: "save",
        size: "l",
        body: [
          ui.kv([
            [t("Container name"), c.name ? mono(c.name) : null],
            [t("Display name"), c.display && c.display !== c.name ? c.display : null,
              c.display && c.display !== c.name ? null : t("same as the name")],
            [t("Folder"), mono(c.folder)],
            [t("User and configuration"), mono(`${c.user} / ${c.config}`)],
            [t("Version"), c.version ? `v${c.version}` : null, c.highest && c.highest !== c.version
              ? t`there is also v${c.highest}: it cannot be read or is incomplete` : null],
            [t("Size"), fmt.bytes(c.size)],
            [t("Modified"), c.modified ? `${fmt.date(c.modified)} (${fmt.ago(c.modified)})` : null],
            [t("State"), h("span", {}, ui.badge(status.label, status.tone), " ", c.note)],
          ]),
          running ? ui.banner({ kind: "warn", text: reason === "prepare"
            ? t("Shader preparation is running: export and import will come back when it finishes.")
            : t("The game is running: export and import will come back when it closes.") })
            : null,
          h("h3", { class: "saves-dialog__h" }, t`Blocks (${c.blobs.length})`),
          blobs.length ? h("div", { class: "stack saves-dialog__blobs" }, blobs)
            : ui.emptyState({ compact: true, icon: "file", text: t("The manifest has no blocks.") }),
        ],
        actions: [{ label: t("Close"), kind: "primary", value: true, autofocus: true }],
      });
      dialog.el.classList.add("page-saves-dialog");
      return dialog.open();
    }

    // ---- the page

    async function importSaves(kind, id) {
      const plan = await api.post("/api/library/saves/preview", id ? { kind, id } : { kind });
      if (plan.cancelled) return;
      const message = h("div", { "aria-live": "polite" });
      const choices = plan.slots.map((slot) => {
        const story = slot.name.startsWith("SARC");
        const title = story ? slot.title || slot.name
          : slot.name === "Player" ? t("Player profile") : t("Game settings");
        const check = ui.toggle({ checked: story && !slot.replaces, ariaLabel: title, onChange: update });
        const info = [slot.name, slot.saved ? fmt.date(slot.saved) : "", fmt.bytes(slot.size)].filter(Boolean);
        const row = h("div", { class: "saves-import-row" },
          check, h("div", { class: "saves-name" }, h("strong", {}, title),
            h("span", { class: "saves-name__sub" }, info.join(" · "))),
          slot.replaces ? ui.badge(t("Replace"), "warn") : ui.badge(t("New slot"), "ok"));
        return { slot, check, row };
      });
      const selected = () => choices.filter((entry) => entry.check.getValue());
      function update() {
        const rows = selected();
        submit.setDisabled(!rows.length || running);
        message.replaceChildren(rows.some(({slot}) => slot.replaces)
          ? ui.banner({ kind: "warn", text: t("Existing slots will be backed up before replacement.") })
          : h("span", { class: "muted" }, t("Only selected saves will be copied.")));
      }
      const dialog = ui.modal({
        title: t("Import saves"), icon: "upload", class: "page-saves-dialog",
        body: [mono(plan.source), h("div", {}, choices.map(({row}) => row)), message],
        actions: [{ label: t("Cancel", 1), kind: "ghost", value: false },
          { label: t("Import selected"), icon: "upload", kind: "primary", value: true }],
      });
      const submit = dialog.el.querySelector(".modal__footer button:last-child");
      update();
      if (!await dialog.open()) return;
      const result = await api.post("/api/library/saves/transfer", {
        token: plan.token, names: selected().map(({slot}) => slot.name), confirm: true,
      });
      ctx.toast(t`Imported saves: ${result.imported.join(", ")}`, "ok");
      if (result.backup) ctx.toast(t`Backup: ${result.backup}`, "info", {timeout: 8000});
      await load();
    }

    const importFolder = ui.button({ label: t("From folder"), icon: "folder-open", kind: "primary",
      onClick: () => importSaves("folder") });
    const importZip = ui.button({ label: t("ZIP or file"), icon: "upload", onClick: () => importSaves("file") });
    // Other builds on this PC, found by the launcher in the usual places. The page only knows a build's short id.
    const buildsHost = h("div", { class: "saves-builds", "aria-live": "polite" });
    let buildButtons = [];
    async function findBuilds() {
      const note = (text) => h("span", { class: "muted" }, text);
      buildButtons = [];
      buildsHost.replaceChildren(note(t("Looking for other builds…")));
      try {
        const { builds } = await api.get("/api/library/saves/builds");
        const again = ui.button({ label: t("Search again"), icon: "refresh", kind: "ghost", size: "s", onClick: findBuilds });
        buildsHost.replaceChildren(...(builds.length ? builds.map((build) => {
          const choose = ui.button({ label: t("Choose saves"), icon: "upload", size: "s", disabled: running,
            onClick: () => importSaves("build", build.id) });
          buildButtons.push(choose);
          const info = [t`Story saves: ${build.slots}`, build.saved ? fmt.date(build.saved) : "", build.folder];
          return h("div", { class: "saves-build" },
            h("div", { class: "saves-name" }, h("strong", {}, build.name),
              h("span", { class: "saves-name__sub" }, info.filter(Boolean).join(" · "))), choose);
        }) : [note(t("No other builds with saves found. Choose a folder or a ZIP."))]), again);
      } catch {
        buildsHost.replaceChildren(note(t("Could not search for builds. Choose a folder or a ZIP.")));
      }
    }
    const backupAll = ui.button({ label: t("Back up all"), icon: "archive",
      onClick: () => backup("") });
    el.append(ui.pageHeader({
      title: t("Saves"),
      subtitle: t("The game's saves in the data folder: backups, restore and copies under another name. Nothing ")
        + t("is erased: what is deleted goes to save-backups\\deleted."),
      actions: [ui.button({ label: t("Open backups folder"), icon: "folder-open", onClick: () => openFolder("backups") }),
        backupAll],
    }));
    const runningHost = h("div", { class: "saves-running" });
    const statCount = ui.stat({ label: t("Saves", 1), icon: "save", why: t("The list has not been read yet") });
    const statSize = ui.stat({ label: t("Take up"), icon: "hard-drive", why: t("The list has not been read yet") });
    const statNewest = ui.stat({ label: t("Last change"), icon: "clock", why: t("The list has not been read yet") });
    const statBackups = ui.stat({ label: t("Backups"), icon: "archive", why: t("The list has not been read yet") });
    const savesHost = h("div", {}, ui.skeleton({ height: "10rem" }));
    const backupsHost = h("div", {}, ui.skeleton({ lines: 3 }));
    const deletedNote = h("p", { class: "saves-deleted muted", hidden: true });
    const pathsHost = h("div");

    const savesTable = ui.table({
      caption: t("Saves"),
      sort: { key: "modified", dir: "desc" },
      onRowClick: (c) => openDetails(c),
      columns: [
        { key: "name", label: t("Save", 1), sortable: true, sortValue: (c) => nameOf(c).toLowerCase(),
          render: (c) => h("div", { class: "saves-name" },
            h("span", { class: "saves-name__title" }, nameOf(c)),
            h("span", { class: "saves-name__sub mono" }, c.name && c.display && c.display !== c.name ? c.name
              : c.folder)) },
        { key: "size", label: t("Size"), align: "right", nowrap: true, sortable: true, render: (c) => fmt.bytes(c.size) },
        { key: "modified", label: t("Modified"), nowrap: true, sortable: true, sortValue: (c) => c.modified || 0,
          render: (c) => (c.modified ? h("span", { title: fmt.ago(c.modified) }, fmt.date(c.modified)) : null) },
        { key: "version", label: t("Version"), nowrap: true, mono: true, sortable: true, sortValue: (c) => c.version || 0,
          render: (c) => (c.version ? `v${c.version}` : null) },
        { key: "status", label: t("Format"), sortable: true, render: (c) => {
          const status = STATUS[c.status] || STATUS.unknown;
          return h("span", { title: c.note }, ui.badge(status.label, status.tone));
        } },
        { key: "actions", label: "", align: "right", render: (c) => h("div", { class: "table__actions" },
          ui.iconButton({ icon: "eye", label: t("Details and blocks"), onClick: () => openDetails(c) }),
          ui.iconButton({ icon: "archive", label: running ? t`Backup: ${whyNot().toLowerCase()}`
            : t("Back up this save"), disabled: running, onClick: () => backup(c.id) }),
          ui.iconButton({ icon: "copy", label: running ? t`Duplicate: ${whyNot().toLowerCase()}`
            : t("Duplicate under a new name"), disabled: running || !c.version, onClick: () => duplicateDialog(c) }),
          ui.iconButton({ icon: "trash", label: running ? t`Delete: ${whyNot().toLowerCase()}`
            : t("Delete (to save-backups\\deleted)"), kind: "danger", disabled: running, onClick: () => remove(c) })) },
      ],
    });

    const backupsTable = ui.table({
      caption: t("Backups", 1),
      sort: { key: "modified", dir: "desc" },
      columns: [
        { key: "name", label: t("File"), mono: true, sortable: true },
        { key: "modified", label: t("Written"), nowrap: true, sortable: true,
          render: (b) => h("span", { title: fmt.ago(b.modified) }, fmt.date(b.modified)) },
        { key: "size", label: t("Size"), align: "right", nowrap: true, sortable: true, render: (b) => fmt.bytes(b.size) },
        { key: "containers", label: t("What is inside"), sortValue: (b) => b.containers.length, sortable: true,
          render: (b) => {
            if (b.error) {
              return h("span", { class: "text-bad" }, b.error);
            }
            const names = b.containers.map((c) => c.name);
            const shown = names.slice(0, 3);
            return h("span", { title: names.join(", ") }, names.length > 3
              ? t`${shown.join(", ")} and ${names.length - 3} more` : fmt.list(shown));
          } },
        { key: "kind", label: t("When"), render: (b) => {
          const kind = BACKUP_KIND[b.kind] || BACKUP_KIND.manual;
          return ui.badge(kind.label, kind.tone);
        } },
        { key: "restore", label: "", align: "right", render: (b) => ui.button({
          label: t("Restore", 1), icon: "history", size: "s", disabled: running || Boolean(b.error) || !b.containers.length,
          title: running ? whyNot() : b.error || t`Restore the saves from ${b.name}`, onClick: () => restore(b) }) },
      ],
    });

    el.append(
      runningHost,
      ui.section({ title: t("Import saves"),
        description: t("Choose another installation, a saves folder, a slot or a ZIP. Review slots before copying."),
        actions: [importFolder, importZip] }, buildsHost),
      ui.grid({ min: "13rem", class: "saves-stats" }, statCount, statSize, statNewest, statBackups),
      ui.section({
        title: t("Saves"),
        description: t("The launcher does not decode or edit packed (compressed or encrypted) saves; ")
          + t("copying, restoring and export work with any. A row opens the save's blocks."),
        actions: [
          ui.iconButton({ icon: "refresh", label: t("Re-read saves"), onClick: () => load() }),
          ui.button({ label: t("Saves folder"), icon: "folder", kind: "ghost", size: "s",
            onClick: () => openFolder("saves") }),
        ],
      }, ui.card({ flush: true, class: "saves-card" }, savesHost)),
      ui.section({
        title: t("Backups", 1),
        description: t("ZIP archives in save-backups. A restore first copies the current saves."),
      }, ui.card({ flush: true, class: "saves-card" }, backupsHost), deletedNote),
      pathsHost,
    );

    function renderRunning() {
      runningHost.replaceChildren(...(running ? [ui.banner({
        kind: "warn",
        title: whyNot(),
        text: reason === "prepare"
          ? t("While the launcher is preparing shaders, saves do not change: backup, restore, duplication, ")
            + t("deletion, export and import are not available. The buttons will come back by themselves when the preparation finishes.")
          : t("While it is running, saves do not change: backup, restore, duplication, deletion, ")
            + t("export and import are not available. Close the game — the buttons will come back by themselves."),
      })] : []));
      backupAll.setDisabled(running || !(data && data.containers.length));
      importFolder.setDisabled(running);
      importZip.setDisabled(running);
      buildButtons.forEach((button) => button.setDisabled(running));
      backupAll.title = running ? whyNot() : "";
    }

    function render() {
      renderRunning();
      const containers = data.containers;
      const broken = containers.filter((c) => c.status === "broken").length;
      statCount.set({ value: containers.length, why: null,
        hint: broken ? t`of them damaged: ${broken}` : (containers.length
          ? t("containers in the data folder") : t("the game has not saved yet")) });
      const [sizeValue, sizeUnit] = fmt.bytes(data.total_size).split(" ");
      statSize.set({ value: containers.length ? sizeValue : null, unit: sizeUnit, why: t("No saves") });
      statNewest.set({ value: data.newest ? fmt.date(data.newest) : null, hint: data.newest ? fmt.ago(data.newest) : null,
        why: t("No saves") });
      const backupsSize = data.backups.reduce((sum, b) => sum + (b.size || 0), 0);
      statBackups.set({ value: data.backups.length, why: null,
        hint: data.backups.length ? t`${fmt.bytes(backupsSize)} in total` : t("no backups made yet") });

      if (!containers.length) {
        savesHost.replaceChildren(ui.emptyState({
          icon: "save",
          title: t("No saves yet"),
          text: t`They will appear in ${data.root} after the first save in the game.`,
        }));
      } else {
        savesTable.setRows(containers);
        if (savesTable.parentNode !== savesHost) {
          savesHost.replaceChildren(savesTable);
        }
      }
      if (!data.backups.length) {
        backupsHost.replaceChildren(ui.emptyState({
          icon: "archive",
          compact: true,
          title: t("No backups"),
          text: containers.length ? t("\"Back up all\" will write a ZIP with all saves to save-backups.")
            : t("Nothing to copy yet."),
        }));
      } else {
        backupsTable.setRows(data.backups);
        if (backupsTable.parentNode !== backupsHost) {
          backupsHost.replaceChildren(backupsTable);
        }
      }
      deletedNote.hidden = !data.deleted;
      deletedNote.textContent = data.deleted
        ? t`In save-backups\\deleted: ${fmt.count(data.deleted, ...pl("deleted save|deleted saves"))}. To bring one back, move its folder back and remove the date at the start of its name.`
        : "";
      pathsHost.replaceChildren(ui.section({ title: t("Where they are") }, ui.card({},
        ui.kv([
          [t("Data folder"), mono(data.data_dir), data.package ? t("the active Cognac package keeps its saves in its own folder")
            : t("set in the launcher settings")],
          [t("Saves"), mono(data.root), data.root_exists ? null : t("the folder does not exist yet")],
          [t("Backups", 1), mono(data.backups_dir)],
        ], { stack: true }))));
    }

    async function load() {
      try {
        data = await api.get("/api/library/saves/list", null, { signal: ctx.signal });
      } catch (err) {
        if (err.aborted) {
          return;
        }
        if (!data) {
          savesHost.replaceChildren(ui.banner({ kind: "bad", title: t("Saves were not read"), text: err.message,
            actions: ui.button({ label: t("Retry"), icon: "refresh", size: "s", onClick: () => load() }) }));
          backupsHost.replaceChildren();
          return;
        }
        throw err;
      }
      running = busyOf(data);
      reason = data.running_reason || null;
      render();
    }

    /** `next`: the library's answer of whether the saves may be changed ({busy, game_running, running_reason}). */
    function setRunning(next) {
      const busy = busyOf(next);
      const why = (next && next.running_reason) || null;
      if (busy === running && why === reason) {
        return;
      }
      running = busy;
      reason = why;
      if (data) {
        render();
      } else {
        renderRunning();
      }
    }

    const askStatus = () => api.get("/api/library/status", null, { signal: ctx.signal }).then(setRunning, () => {});
    ctx.on("state", (state) => setRunning(state && state.library));
    ctx.on("run", (run) => {
      if (run && run.busy) {
        setRunning({ busy: true, running_reason: run.kind === "prepare" ? "prepare" : "runner" });
      } else {
        askStatus();
      }
    });
    // A game started elsewhere (the first launcher, a script, leonida.exe itself) sends no event: the library looks
    // at its status file and the process list.
    ctx.every(4000, askStatus);

    renderRunning();
    load();
    findBuilds();
    return () => {};
  },
};
