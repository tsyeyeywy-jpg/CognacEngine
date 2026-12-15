// Cognac Launcher — page "Моды" (owner: LIBRARY).
// The mods folder's mods/<folder>/mod.json as tools/leonida_mods.py reads them (backend/library.py): a card per mod
// with its switch, the conflicts between enabled mods, the manifests that do not read, a check of the files the
// manifests name, and the two guides served by the launcher (docs/lua-modding.md, docs/modding.md) in a dialog.
// With a Cognac package as the active runtime (data.plugins) the page lists what Cognac.exe loads instead: the .dll and
// .asi files of its mods folder. It reads no mod.json, so none of the cards above is shown then.
// What the other project's runtime does with a mod is said as it is: leonida.exe runs the Lua scripts; model swaps and the
// camera section are the format of the gta6rt runtime and are not applied by leonida.exe.

import { t, pl } from "../i18n.js";

const KIND_ICON = { lua: "code", swaps: "swap", camera: "eye" };

/** Inline Markdown of the guides as nodes: `code`, **strong**, [text](link) shown as its text. Never HTML. */
function inline(h, text) {
  const out = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\(([^)\s]+)\)/g;
  let last = 0;
  let m = re.exec(text);
  while (m) {
    if (m.index > last) {
      out.push(text.slice(last, m.index));
    }
    if (m[1] !== undefined) {
      out.push(h("code", { class: "mods-doc__code" }, m[1]));
    } else if (m[2] !== undefined) {
      out.push(h("strong", {}, m[2]));
    } else {
      out.push(h("span", { class: "mods-doc__ref", title: m[4] }, m[3]));
    }
    last = re.lastIndex;
    m = re.exec(text);
  }
  if (last < text.length) {
    out.push(text.slice(last));
  }
  return out;
}

function docTable(h, rows) {
  const cells = (line) => line.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
  const body = rows.filter((line) => !/^\s*\|(\s*:?-{2,}:?\s*\|)+\s*$/.test(line)).map(cells);
  const [head = [], ...rest] = body;
  return h("div", { class: "table-wrap mods-doc__table" },
    h("table", { class: "table table--dense" },
      h("thead", {}, h("tr", {}, head.map((c) => h("th", { scope: "col" }, inline(h, c))))),
      h("tbody", {}, rest.map((r) => h("tr", {}, r.map((c) => h("td", {}, inline(h, c))))))));
}

/** A guide's Markdown as nodes (headings, paragraphs, lists, code blocks, tables): text is always text. */
function renderDoc(h, text) {
  const root = h("div", { class: "mods-doc selectable" });
  const lines = String(text || "").replace(/\r\n?/g, "\n").split("\n");
  let para = [];
  let list = null;
  const flush = () => {
    if (para.length) {
      root.append(h("p", { class: "mods-doc__p" }, inline(h, para.join(" "))));
      para = [];
    }
  };
  for (let i = 0; i < lines.length;) {
    const line = lines[i];
    if (/^\s*```/.test(line)) {
      flush();
      list = null;
      const code = [];
      i += 1;
      while (i < lines.length && !/^\s*```/.test(lines[i])) {
        code.push(lines[i]);
        i += 1;
      }
      i += 1;
      root.append(h("pre", { class: "mods-doc__pre" }, code.join("\n")));
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      flush();
      list = null;
      const level = heading[1].length <= 1 ? 3 : heading[1].length === 2 ? 4 : 5;
      root.append(h(`h${level}`, { class: "mods-doc__h" }, inline(h, heading[2])));
      i += 1;
      continue;
    }
    if (/^\s*\|/.test(line)) {
      flush();
      list = null;
      const rows = [];
      while (i < lines.length && /^\s*\|/.test(lines[i])) {
        rows.push(lines[i]);
        i += 1;
      }
      root.append(docTable(h, rows));
      continue;
    }
    const item = /^\s*([-*]|\d+\.)\s+(.*)$/.exec(line);
    if (item && !(list && /^\s{4,}/.test(line))) {
      flush();
      const ordered = /\d/.test(item[1]);
      if (!list || list.ordered !== ordered) {
        list = { el: h(ordered ? "ol" : "ul", { class: ["mods-doc__list", ordered && "is-ordered"] }), ordered };
        root.append(list.el);
      }
      list.last = h("li", {}, inline(h, item[2]));
      list.el.append(list.last);
      i += 1;
      continue;
    }
    if (!line.trim()) {
      flush();
      list = null;
      i += 1;
      continue;
    }
    if (list && /^\s+\S/.test(line)) {
      list.last.append(" ", ...inline(h, line.trim()));
      i += 1;
      continue;
    }
    list = null;
    para.push(line.trim());
    i += 1;
  }
  flush();
  return root;
}

export default {
  id: "mods",
  title: t("Mods"),
  icon: "puzzle",
  order: 40,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let data = null;
    let filter = "all";
    let query = "";
    let check = null;

    const mono = (text) => h("span", { class: "mono selectable" }, text);

    async function openFolder(folder) {
      const answer = await api.post("/api/library/mods/open", folder ? { folder } : {});
      if (answer && answer.preview) {
        ctx.toast(t`Preview mode: the folder ${answer.would_open} would have opened`, "info");
      }
    }

    async function openGuide(doc) {
      const guide = await api.get("/api/library/mods/guide", { doc });
      const dialog = ui.modal({
        title: guide.title,
        icon: "book",
        size: "xl",
        body: [
          h("p", { class: "muted" }, t`The file ${guide.file} from the project folder. The project's documentation is in English.`),
          renderDoc(h, guide.text),
        ],
        actions: [{ label: t("Close"), kind: "primary", value: true, autofocus: true }],
      });
      dialog.el.classList.add("page-mods-dialog");
      await dialog.open();
    }

    const checkButton = ui.button({
      label: t("Check mods"),
      icon: "shield-check",
      kind: "primary",
      onClick: async () => {
        check = await api.get("/api/library/mods/check");
        await load();
      },
    });
    const header = ui.pageHeader({
      title: t("Mods"),
      subtitle: t("Mods from the mods folder: turn them on and off before launching. The runtime reads mod.json when the game ")
        + t("starts."),
      actions: [
        ui.button({ label: t("Open mods folder"), icon: "folder-open", onClick: () => openFolder("") }),
        checkButton,
      ],
    });

    const bannerHost = h("div", { class: "mods-banners" });
    const statTotal = ui.stat({ label: t("Installed"), icon: "package", why: t("The list has not been read yet") });
    const statOn = ui.stat({ label: t("Enabled"), icon: "check-circle", why: t("The list has not been read yet") });
    const statLua = ui.stat({ label: t("Lua mods enabled"), icon: "code", why: t("The list has not been read yet") });
    const statSwaps = ui.stat({ label: t("Model replacements"), icon: "swap", why: t("The list has not been read yet") });
    const listHost = h("div", { class: "mods-list" }, ui.skeleton({ height: "12rem" }));
    const filterSeg = ui.segmented({
      size: "s",
      ariaLabel: t("Which mods to show"),
      value: filter,
      options: [{ value: "all", label: t("All") }, { value: "on", label: t("Enabled", 1) }, { value: "off", label: t("Disabled") }],
      onChange: (value) => {
        filter = value;
        renderList();
      },
    });
    const search = ui.input({
      placeholder: t("Search by name or folder"),
      icon: "search",
      ariaLabel: t("Search mods"),
      onInput: (value) => {
        query = value.trim().toLowerCase();
        renderList();
      },
    });
    const tools = h("div", { class: "mods-tools" }, filterSeg, search);
    const infoHost = h("div");

    const manifests = [
      bannerHost,
      ui.grid({ min: "13rem", class: "mods-stats" }, statTotal, statOn, statLua, statSwaps),
      ui.section({
        title: t("Installed mods"),
        actions: ui.iconButton({ icon: "refresh", label: t("Re-read the mods folder"), onClick: () => load() }),
      }, tools, listHost),
      infoHost,
    ];
    const pluginsHost = h("div", { class: "stack", hidden: true });
    el.append(header, pluginsHost, ...manifests);

    /** A Cognac package: the files Cognac.exe loads when the game starts. */
    function renderPlugins() {
      const { plugins } = data;
      for (const part of manifests) {
        part.hidden = Boolean(plugins);
      }
      pluginsHost.hidden = !plugins;
      checkButton.hidden = Boolean(plugins);
      if (!plugins) {
        return false;
      }
      header.querySelector(".page-header__subtitle").textContent = t("Cognac.exe loads the .dll and .asi files of its mods folder when the game starts.");
      const parts = [];
      if (!plugins.on) {
        parts.push(ui.banner({ kind: "info", title: t("Loading of mods is off"),
          text: t("The switch \"Mods\" on the \"Graphics\" page is off: Cognac loads none of these files."),
          actions: ui.button({ label: t("Open \"Graphics\""), icon: "sliders", size: "s", onClick: () => ctx.go("graphics") }) }));
      }
      parts.push(ui.card({ title: t("Files Cognac loads"), icon: "puzzle", flush: true },
        plugins.files.length ? ui.table({
          dense: true, rows: plugins.files,
          columns: [
            { key: "name", label: t("File"), mono: true },
            { key: "folder", label: t("Folder"), render: (r) => h("span", { class: "mono", title: r.folder }, fmt.path(r.folder, 56)) },
            { key: "bytes", label: t("Size"), align: "right", nowrap: true, render: (r) => fmt.bytes(r.bytes) },
            { key: "modified", label: t("Modified", 1), nowrap: true, render: (r) => fmt.date(r.modified) },
          ],
        }) : ui.emptyState({ icon: "puzzle", title: t("No mods yet"),
          text: t`Put the .dll or .asi file of a mod into ${plugins.folder}: Cognac loads it at the next launch.` })));
      parts.push(ui.card({ title: t("How mods work"), icon: "info" },
        h("p", { class: "mods-info__p" }, t("A .dll or .asi file runs inside the game with all its rights: take only files you trust. The launcher installs, changes and checks none of them.")),
        h("p", { class: "mods-info__p" }, t("Cognac does not read mods with a mod.json file (Lua scripts, model replacements): they are made for another runtime.")),
        data.counts.total ? h("p", { class: "mods-info__p muted" }, t`There are such mods in ${data.folder}: ${data.counts.total}. They are left as they are.`) : null));
      pluginsHost.replaceChildren(...parts);
      return true;
    }

    // ---- one mod

    function notesOf(mod) {
      const notes = [];
      if (mod.script && mod.script.problem) {
        notes.push({ tone: mod.enabled ? "bad" : "warn", text: mod.script.problem });
      }
      for (const pair of (data.conflicts || [])) {
        if (pair.winner === mod.folder) {
          notes.push({ tone: "warn", text: t`Overrides "${pair.overrides_name}": model ${pair.model}.` });
        } else if (pair.overrides === mod.folder) {
          notes.push({ tone: "warn", text: t`Overridden by mod "${pair.winner_name}": model ${pair.model}.` });
        }
      }
      for (const pair of (data.camera_conflicts || [])) {
        if (pair.winner === mod.folder) {
          notes.push({ tone: "warn", text: t`The camera overrides "${pair.overrides_name}".` });
        } else if (pair.overrides === mod.folder) {
          notes.push({ tone: "warn", text: t`The camera is overridden by "${pair.winner_name}".` });
        }
      }
      for (const warning of mod.warnings) {
        notes.push({ tone: "warn", text: warning });
      }
      if (!mod.script && (mod.swap_count || mod.camera)) {
        notes.push({ tone: "info", text: t("Model replacements and the camera are read only by the gta6rt runtime; leonida.exe runs ")
          + t("only the Lua scripts of mods.") });
      }
      return notes;
    }

    function chipsOf(mod) {
      const chips = [];
      if (mod.script) {
        chips.push(ui.chip({ label: `Lua: ${mod.script.path || "?"}`, icon: "code",
          tone: mod.script.problem ? "bad" : "info", title: t("The script the runtime will run") }));
      }
      if (mod.swap_count) {
        chips.push(ui.chip({ label: t`Model replacements: ${mod.swap_count}`, icon: "swap" }));
      }
      if (mod.camera) {
        chips.push(ui.chip({ label: mod.camera.view_mode === "first_person" ? t("Camera: first person")
          : t("Camera: as in the game"), icon: "eye" }));
      }
      if (mod.game_version) {
        chips.push(ui.chip({ label: t`Game ${mod.game_version}`, title: t("The game version the mod was made for") }));
      }
      if (mod.version) {
        chips.push(ui.chip({ label: t`Version ${mod.version}` }));
      }
      if (mod.author) {
        chips.push(ui.chip({ label: mod.author, icon: "user", title: t("Author") }));
      }
      return chips;
    }

    async function setEnabled(mod, on) {
      const answer = await api.post("/api/library/mods/enable", { folder: mod.folder, enabled: on });
      ctx.toast(`${answer.mod.name}: ${answer.mod.enabled ? t("enabled") : t("disabled")}`, "ok", { timeout: 2500 });
      await load({ keepFocus: mod.folder });
    }

    function modCard(mod) {
      const toggle = ui.toggle({
        checked: mod.enabled,
        ariaLabel: t`Mod "${mod.name}"`,
        onChange: (on) => setEnabled(mod, on),
      });
      const notes = notesOf(mod);
      const bad = notes.some((n) => n.tone === "bad");
      const warn = notes.some((n) => n.tone === "warn");
      const card = ui.card({
        title: mod.name,
        subtitle: mod.folder,
        icon: KIND_ICON[mod.kinds[0]] || "puzzle",
        tone: bad ? "bad" : warn ? "warn" : null,
        class: "mods-card",
        actions: toggle,
        footer: h("div", { class: "mods-card__foot" },
          h("span", { class: "mods-card__state", "data-on": mod.enabled ? "true" : "false" },
            mod.enabled ? t("Enabled", 2) : t("Disabled", 1)),
          ui.button({ label: t("Details"), icon: "chevron-right", kind: "ghost", size: "s",
            onClick: () => openDetails(mod) })),
      },
      mod.description ? h("p", { class: "mods-card__desc" }, mod.description) : null,
      h("div", { class: "mods-card__chips" }, chipsOf(mod)),
      notes.length ? h("ul", { class: "mods-card__notes" }, notes.map((n) => h("li", { "data-tone": n.tone },
        ctx.icon(n.tone === "info" ? "info" : "alert"), h("span", {}, n.text)))) : null);
      card.dataset.folder = mod.folder;
      card.dataset.enabled = mod.enabled ? "true" : "false";
      card.toggle = toggle;
      return card;
    }

    function openDetails(mod) {
      const body = [];
      if (mod.description) {
        body.push(h("p", {}, mod.description));
      }
      body.push(ui.kv([
        [t("Folder"), mono(mod.folder)],
        [t("Manifest"), mono(mod.manifest)],
        [t("State"), mod.enabled ? t("enabled") : t("disabled")],
        [t("Game version"), mod.game_version, mod.game_version ? null : t("not set in mod.json")],
        [t("Mod version"), mod.version],
        [t("Author"), mod.author],
      ]));
      if (mod.script) {
        body.push(h("h3", { class: "mods-detail__h" }, t("Lua script")));
        body.push(ui.kv([
          [t("File"), mono(mod.script.path || "—")],
          [t("Size"), mod.script.exists ? fmt.bytes(mod.script.size) : null, mod.script.exists ? null : t("no file")],
          [t("Check", 1), mod.script.problem || t("fine: the file exists, is not empty, is not over 1 MB")],
        ]));
      }
      if (mod.swaps.length) {
        body.push(h("h3", { class: "mods-detail__h" }, t("Model replacements")));
        body.push(h("p", { class: "muted" }, t("When the game asks for the \"From\" model, it gets \"To\". Only the ")
          + t("gta6rt runtime applies them, and only after the archetype lookup address is found (docs/modding.md).")));
        body.push(ui.table({
          dense: true,
          columns: [
            { key: "from", label: t("From"), mono: true },
            { key: "to", label: t("To"), mono: true },
            { key: "from_hash", label: t("\"From\" hash"), mono: true, nowrap: true },
            { key: "overrides", label: t("Overrides"), render: (s) => (s.overrides ? s.overrides : null) },
          ],
          rows: mod.swaps,
        }));
      }
      if (mod.camera) {
        body.push(h("h3", { class: "mods-detail__h" }, t("Camera")));
        body.push(ui.kv([
          [t("View"), mod.camera.view_mode === "first_person" ? t("first person") : t("as in the game")],
          [t("Mode value"), String(mod.camera.first_person_value)],
          [t("Contexts"), mod.camera.contexts.length ? mod.camera.contexts.join(", ") : t("all")],
          [t("Overrides"), mod.camera.overrides],
        ]));
      }
      const notes = notesOf(mod);
      if (notes.length) {
        body.push(h("h3", { class: "mods-detail__h" }, t("Notes")));
        body.push(h("ul", { class: "mods-detail__notes" }, notes.map((n) => h("li", { "data-tone": n.tone }, n.text))));
      }
      const dialog = ui.modal({
        title: mod.name,
        icon: KIND_ICON[mod.kinds[0]] || "puzzle",
        size: "l",
        body,
        actions: [
          { label: t("Open mod folder"), icon: "folder-open", onClick: async () => {
            await openFolder(mod.folder);
            return false;
          } },
          { label: t("Close"), kind: "primary", value: true, autofocus: true },
        ],
      });
      dialog.el.classList.add("page-mods-dialog");
      return dialog.open();
    }

    // ---- the page's parts

    function renderBanners() {
      const parts = [];
      const state = ctx.state() || {};
      const library = state.library || {};
      if (library.game_running) {
        parts.push(ui.banner({ kind: "info", title: t("Game running"),
          text: t("Changes take effect on the next launch. Lua mods can also be reloaded in game: F4, Mods, ")
            + "Reload Lua mods." }));
      } else if (library.running_reason === "prepare") {
        parts.push(ui.banner({ kind: "info", title: t("Shader preparation is running"),
          text: t("The game is not running yet: mod changes take effect when it starts.") }));
      }
      if (!data.runtime_reads_this && !data.passed_as_env) {
        parts.push(ui.banner({ kind: "warn", title: t("The runtime does not see this folder"),
          text: (data.runtime_folder
            ? t`Without the LEONIDA_MODS variable leonida.exe takes mods from ${data.runtime_folder}, not from ${data.folder}.`
            : t`Without the LEONIDA_MODS variable leonida.exe looks for a mods folder next to itself and above; ${data.folder} will `
              + t("not be found."))
            + (data.exists ? t(" The launcher cannot pass this path to the game: it contains \";\".") : t(" The folder does not exist yet: ")
              + t("when it appears, the launcher will pass it to the game itself.")) }));
      }
      if (data.errors.length) {
        parts.push(ui.banner({ kind: "bad",
          title: t`${fmt.count(data.errors.length, ...pl("manifest not read|manifests not read"))}: the runtime will skip these mods`,
          text: h("ul", { class: "mods-banner-list" }, data.errors.map((e) => h("li", {},
            e.folder ? h("strong", {}, `${e.folder}: `) : null, e.text))) }));
      }
      const pairs = [
        ...data.conflicts.map((p) => t`"${p.winner_name}" overrides "${p.overrides_name}": both change the model `
          + `${p.model}.`),
        ...data.camera_conflicts.map((p) => t`"${p.winner_name}" overrides "${p.overrides_name}": both set the camera.`),
      ];
      if (pairs.length) {
        parts.push(ui.banner({ kind: "warn",
          title: t`Conflict between enabled mods: ${fmt.count(pairs.length, ...pl("pair|pairs"))}`,
          text: h("div", {}, h("ul", { class: "mods-banner-list" }, pairs.map((t) => h("li", {}, t))),
            h("p", { class: "muted" }, t("Mods load in folder name order, the last one wins. Turn off ")
              + t("one mod of the pair to make it clear what will work."))) }));
      }
      if (check) {
        const when = fmt.time(check.checked_at);
        if (check.ok) {
          parts.push(ui.banner({ kind: "ok", title: t("Mods are fine"),
            text: t`Checked ${fmt.count(check.checked, ...pl("mod|mods"))} at ${when}: manifests read, `
              + t("scripts in place, no conflicts."), onClose: () => {
              check = null;
            } }));
        } else {
          parts.push(ui.banner({ kind: check.bad ? "bad" : "warn",
            title: t`Check at ${when}: ${fmt.count(check.problems.length, ...pl("note|notes"))}`,
            text: h("ul", { class: "mods-banner-list" }, check.problems.map((p) => h("li", { "data-tone": p.level },
              p.folder ? h("strong", {}, `${p.folder}: `) : null, p.text))),
            onClose: () => {
              check = null;
            } }));
        }
      }
      bannerHost.replaceChildren(...parts);
    }

    function renderStats() {
      const c = data.counts;
      statTotal.set({ value: c.total, hint: c.broken ? t`and ${fmt.count(c.broken, ...pl("folder|folders"))} with `
        + t("an error in mod.json") : t("folders with mod.json"), why: null });
      statOn.set({ value: c.enabled, hint: c.total ? t`of ${c.total}` : t("no mods"), why: null,
        tone: c.enabled ? "accent" : null });
      statLua.set({ value: c.lua_enabled, hint: c.lua ? t`of ${fmt.count(c.lua, ...pl("Lua mod|Lua mods"))}; `
        + t("leonida.exe runs them") : t("no Lua mods"), why: null });
      statSwaps.set({ value: c.swaps_active, hint: t("work only in gta6rt"), why: null });
    }

    function visibleMods() {
      return data.mods.filter((mod) => (filter === "all" || (filter === "on") === mod.enabled)
        && (!query || mod.name.toLowerCase().includes(query) || mod.folder.toLowerCase().includes(query)
          || (mod.description || "").toLowerCase().includes(query)));
    }

    function renderList(keepFocus) {
      tools.hidden = !data.mods.length;
      if (!data.mods.length) {
        listHost.replaceChildren(ui.card({}, ui.emptyState({
          icon: "puzzle",
          title: data.errors.length ? t("No mod was read") : t("No mods yet"),
          text: t`A mod is a folder with a mod.json file in ${data.folder}: mods\\<name>\\mod.json, with its main.lua next to it.`,
          action: ui.button({ label: t("Lua modding guide"), icon: "book", onClick: () => openGuide("lua") }),
        })));
        return;
      }
      const shown = visibleMods();
      if (!shown.length) {
        listHost.replaceChildren(ui.card({}, ui.emptyState({ compact: true, icon: "filter", title: t("Nothing found", 1),
          text: t("No mod matches this filter and search.") })));
        return;
      }
      const cards = shown.map(modCard);
      listHost.replaceChildren(ui.grid({ min: "22rem" }, cards));
      if (keepFocus) {
        const card = cards.find((c) => c.dataset.folder === keepFocus);
        if (card && card.toggle) {
          (card.toggle.control || card.toggle).focus({ preventScroll: true });
        }
      }
    }

    function renderInfo() {
      infoHost.replaceChildren(ui.section({ title: t("How mods work") },
        ui.grid({ min: "24rem" },
          ui.card({ title: t("Folder and files"), icon: "folder" },
            ui.kv([
              [t("Mods folder"), mono(data.folder), data.exists ? null : t("it does not exist yet: \"Open mods folder\" will create it")],
              [t("leonida.exe reads it"), data.runtime_reads_this || data.passed_as_env ? t("yes") : t("no"),
                data.passed_as_env ? t("the launcher passes it at launch: LEONIDA_MODS")
                  : (data.runtime_reads_this ? null : t("without LEONIDA_MODS it takes another folder"))],
            ], { stack: true }),
            h("pre", { class: "mods-sample", "aria-label": t("Example mod.json") },
              "mods\\my_mod\\\n  mod.json   {\"name\": \"My mod\", \"enabled\": true, \"script\": \"main.lua\"}\n"
              + "  main.lua")),
          ui.card({ title: t("What the runtime does"), icon: "info" },
            h("p", { class: "mods-info__p" }, t("leonida.exe runs the Lua scripts of enabled mods in a sandbox: ")
              + t("frame and key events, an overlay, pages in the F4 menu, checked reads and writes of game memory. ")
              + t("There is nothing network-related in the API.")),
            h("p", { class: "mods-info__p" }, t("Model replacements (archetype_swaps) and the camera are read by the gta6rt runtime; ")
              + t("the replacements work there once the archetype lookup address is found for this game version.")),
            h("p", { class: "mods-info__p muted" }, t("Lua mods are built and covered by tests, but not yet tried in a running ")
              + t("game (docs/lua-modding.md).")),
            h("div", { class: "row" },
              ui.button({ label: t("Lua modding guide"), icon: "book", onClick: () => openGuide("lua") }),
              ui.button({ label: t("mod.json format"), icon: "file-text", kind: "ghost", onClick: () => openGuide("format") }))))));
    }

    async function load({ keepFocus } = {}) {
      try {
        data = await api.get("/api/library/mods/list", null, { signal: ctx.signal });
      } catch (err) {
        if (err.aborted) {
          return;
        }
        if (!data) {
          listHost.replaceChildren(ui.banner({ kind: "bad", title: t("The mod list was not read"), text: err.message,
            actions: ui.button({ label: t("Retry"), icon: "refresh", size: "s", onClick: () => load() }) }));
          return;
        }
        throw err;
      }
      if (renderPlugins()) {
        return;
      }
      renderBanners();
      renderStats();
      renderList(keepFocus);
      renderInfo();
    }

    const runningKey = (state) => {
      const library = (state && state.library) || {};
      return `${Boolean(library.game_running)}|${library.running_reason || ""}`;
    };
    let runningBefore = runningKey(ctx.state());
    ctx.on("state", (state) => {
      const running = runningKey(state);
      if (data && !data.plugins && running !== runningBefore) {
        runningBefore = running;
        renderBanners();
      }
    });

    load();
    return () => {};
  },
};
