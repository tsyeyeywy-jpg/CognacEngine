import {t as localText} from "../i18n.js";
// Cognac Launcher — page localText("Tuning").
// This PC as backend/machine.py reads it (every adapter, the one a calculation is for, the one the runtime really
// used; processor, memory, monitor, drives; what the active runtime can do), a configuration named by hand, the
// player's wish (goal, output, frame cap), the plan as changes old → new with reasons, and the launch check: what
// the page shows, what the file holds and what a start gives the runtime. Nothing here starts the game.
// Backend: GET /api/tuning/state, /api/tuning/launch-check; POST /api/tuning/wish, /manual, /select, /apply, /undo,
// /save-profile, /profile/apply, /profile/delete (backend/tuning.py). The texts are Russian, as the Cognac pages are.

const NONE = "__none";          // «My GPU is missing»
const STATE_TONE = { yes: "ok", no: "bad", unknown: "warn" };

export default {
  id: "tuning",
  title: localText("Tuning"),
  icon: "target",
  order: 18,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let data = null;
    let unticked = new Set();       // changes of the plan the player does not want
    let check = null;
    let drawSwitches = null;
    const body = h("div", { class: "stack tu-body" }, ui.skeleton({ height: "14rem" }));
    const switchBox = h("div");
    el.append(ui.pageHeader({
      title: localText("Tuning"),
      subtitle: localText("Graphics settings for this equipment and your goal: what will change, why, and what will actually come to the game."),
      actions: ui.button({ label: localText("Update the data"), icon: "refresh", onClick: () => load(true) }),
    }), body);

    const gb = (value, digits = 0) => (Number.isFinite(value) ? `${fmt.num(value, digits)} GB` : null);
    const mbAsGb = (value) => (Number.isFinite(value) ? `${fmt.num(value / 1024, 1)} GB` : null);

    async function load(refresh) {
      try {
        data = await api.get("/api/tuning/state", refresh ? { refresh: 1 } : null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          body.replaceChildren(ui.banner({ kind: "bad", title: localText("Data not received"), text: err.message }));
        }
        return;
      }
      render();
    }

    async function post(action, payload) {
      data = await api.post(`/api/tuning/${action}`, payload);
      check = null;
      render();
    }

    // ---------------------------------------------------------------- the detected hardware

    function hardwareCard(pc) {
      const a = pc.adapter;
      const used = pc.used || {};
      const adapters = pc.adapters || [];
      const pick = adapters.length > 1 ? ui.select({
        ariaLabel: localText("Video card for selection"), value: pc.selected, block: true,
        options: adapters.map((x) => ({ value: x.id, label: `${x.name} · ${x.kind_name}${x.vram_gb ? ` · ${x.vram_gb} GB` : ""}` })),
        onChange: (id) => post("select", { adapter: id }),
      }) : null;
      const screens = pc.displays || [];
      const screenPick = screens.length > 1 ? ui.select({
        ariaLabel: localText("Monitor"), value: pc.display ? pc.display.device : null,
        options: screens.map((s) => ({ value: s.device, label: `${s.monitor || s.device} · ${s.width}×${s.height}, ${s.refresh_hz} Hz` })),
        onChange: (device) => post("select", { display: device }),
      }) : null;
      const sameCard = used.known && a && (used.matches || []).includes(a.id);
      const drive = (d) => (d ? [d.path ? fmt.path(d.path, 46) : null, Number.isFinite(d.free_gb)
        ? `freely ${fmt.num(d.free_gb, 1)} of ${fmt.num(d.total_gb, 0)} GB` : localText("no data")] : [null, localText("folder unset")]);
      const game = drive(pc.drives && pc.drives.game);
      const cache = drive(pc.drives && pc.drives.cache);
      const rows = a ? [
        [localText("Video card"), pick || a.name, `${a.vendor_name} · ${a.kind_name} · ${a.class_name}`],
        [localText("Own video memory"), a.vram_gb !== null && a.vram_gb !== undefined ? `${fmt.num(a.vram_gb, a.vram_gb < 2 ? 1 : 0)} GB`
          : null, a.vram_source ? { nvml: localText("posture NVML"), dxgi: localText("posture DXGI (DedicatedVideoMemory)"), registry: "register-based" }[a.vram_source] : "undefined"],
        [localText("Total memory system"), mbAsGb(a.shared_mb), a.shared_mb ? localText("RAM memory available to the adapter: video memory is not counted") : null],
        [localText("Driver"), a.driver, a.driver_windows && a.driver_windows !== a.driver ? `Windows: ${a.driver_windows}` : null],
        [localText("Identifier"), h("span", { class: "mono" }, a.id), a.luid ? `LUID ${a.luid}` : null],
      ] : [[localText("Video card"), null, localText("Windows I didn’t report any hardware adapters")]];
      rows.push(
        [localText("The latest launch adapter"), used.known ? used.name : "unknown",
          used.known ? `${sameCard ? "matched" : localText("Not the one for whom the selection is made")}${used.when ? ` · ${fmt.date(used.when)}` : ""}`
            : used.why],
        [localText("Processor"), pc.cpu.name, Number.isFinite(pc.cpu.cores) ? `${pc.cpu.cores} cores, ${pc.cpu.threads} threads`
          : (Number.isFinite(pc.cpu.threads) ? `${pc.cpu.threads} threads` : null)],
        [localText("Operational memory"), gb(pc.ram.installed_gb), Number.isFinite(pc.ram.free_gb) ? `freely ${fmt.num(pc.ram.free_gb, 1)} GB` : null],
        [localText("Monitor"), screenPick || (pc.display ? `${pc.display.width}×${pc.display.height}, ${pc.display.refresh_hz} Hz` : null),
          pc.display ? (pc.display.monitor || pc.display.device) : "vaguely"],
        [localText("Disc game"), game[1], game[0]],
        [localText("Cache disc"), cache[1], cache[0]],
      );
      const checks = ui.table({
        dense: true,
        columns: [
          { key: "label", label: localText("Verification") },
          { key: "state", label: localText("Status"), render: (r) => ui.chip({ label: r.state_text, tone: STATE_TONE[r.state] }) },
          { key: "text", label: localText("What do we know?"), render: (r) => h("span", {}, r.text,
            r.manual ? h("span", { class: "muted" }, localText(" Select manually below.")) : null) },
        ],
        rows: pc.checks || [],
      });
      return ui.card({ title: localText("Hardware"), icon: "cpu",
        subtitle: { fixture: localText("Test data"), dxgi: localText("Read through DXGI, Direct3D 12 and NVML"), registry: localText("From the registry Windows: survey DXGI I haven’t answered yet"),
          none: localText("Equipment unread") }[pc.source] },
      ui.kv(rows), (pc.notes || []).map((text) => h("p", { class: "muted" }, text)),
      h("h3", { class: "tu-sub" }, localText("Opportunities in Active Rentime")), checks);
    }

    // ---------------------------------------------------------------- a configuration named by hand

    function manualCard(manual) {
      const lists = manual.lists;
      const send = (change) => {
        const next = { enabled: manual.enabled, card: manual.card || "", class: manual.class || "unknown",
          vram_gb: manual.vram_gb, cpu: manual.cpu || "", ram_gb: manual.ram_gb, ...change };
        return post("manual", next);
      };
      const card = lists.cards.find((c) => c.value === manual.card);
      const vramList = card ? card.vram : lists.vram;
      const controls = [
        ui.field({ label: localText("Video card"), hint: localText("If your card is not on the list, select «My GPU is missing» and enter its class and memory."),
          control: ui.select({ value: manual.card || NONE, disabled: !manual.enabled, block: true,
            options: [{ value: NONE, label: localText("My GPU is missing") }, ...lists.cards.map((c) => ({ value: c.value, label: c.label }))],
            onChange: (value) => send(value === NONE ? { card: "", vram_gb: null } : { card: value, vram_gb: null }) }) }),
        card ? null : ui.field({ label: localText("Video card class"), control: ui.select({ value: manual.class || "unknown", disabled: !manual.enabled,
          options: lists.classes, onChange: (value) => send({ class: value }) }) }),
        ui.field({ label: localText("Own video memory"), hint: localText("The memory of the card itself. The total memory of the system is not included."),
          control: ui.select({ value: manual.vram_gb === null || manual.vram_gb === undefined ? "" : String(manual.vram_gb),
            disabled: !manual.enabled || (!card && ["integrated", "unknown"].includes(manual.class || "unknown")), placeholder: localText("not specified"),
            options: vramList.map((v) => ({ value: String(v), label: `${v} GB` })), onChange: (value) => send({ vram_gb: Number(value) }) }) }),
        ui.field({ label: localText("Processor"), control: ui.select({ value: manual.cpu || "", disabled: !manual.enabled, placeholder: "determinedly",
          options: lists.cpu, onChange: (value) => send({ cpu: value }) }) }),
        ui.field({ label: localText("Operational memory"), control: ui.select({ value: manual.ram_gb ? String(manual.ram_gb) : "", disabled: !manual.enabled,
          placeholder: "determinedly", options: lists.ram.map((v) => ({ value: String(v), label: `${v} GB` })),
          onChange: (value) => send({ ram_gb: Number(value) }) }) }),
      ];
      return ui.card({ title: localText("Manual selection"), icon: "edit",
        subtitle: localText("It’s going to be calculated for that configuration, and the diagnostics above will continue to show the actual hardware."),
        actions: ui.toggle({ checked: manual.enabled, label: localText("Counting for another configuration"), onChange: (on) => send({ enabled: on }) }) },
      ...controls);
    }

    // ---------------------------------------------------------------- the wish

    function wishCard(wish) {
      return ui.card({ title: localText("Purpose"), icon: "target" },
        ui.field({ label: localText("More important"), hint: localText("«Smoothness» and «Balanced» scale down; The output resolution remains yours."),
          control: ui.segmented({ value: wish.goal, options: wish.goals, onChange: (goal) => post("wish", { goal }) }) }),
        ui.field({ label: localText("Resolution"), hint: localText("The size of the picture you see on the output doesn’t change the size of the image."),
          control: ui.segmented({ value: wish.target, options: wish.targets, onChange: (target) => post("wish", { target }) }) }),
        ui.field({ label: localText("Desirable limit FPS"), hint: localText("It is a goal, not a promise, not a freeze."),
          control: ui.select({ value: wish.fps_cap === null ? "" : String(wish.fps_cap), placeholder: "not-assigned",
            options: wish.caps.map((c) => ({ value: String(c.value), label: `${c.label} FPS` })),
            onChange: (value) => post("wish", { fps_cap: Number(value) }) }) }));
    }

    // ---------------------------------------------------------------- the plan

    async function apply() {
      const keys = data.plan.changes.filter((c) => !unticked.has(c.key)).map((c) => c.key);
      const picked = data.plan.changes.filter((c) => keys.includes(c.key));
      if (!picked.length) {
        ctx.toast("Not a single line marked.", "warn");
        return;
      }
      const yes = await ctx.confirm({ title: localText("Apply the selected settings?"),
        text: `${data.plan.label}. ${data.plan.restart_note} The previous values will remain: the button will return them «Return the previous settings».`,
        items: picked.map((c) => `${c.label}: ${c.old_text} → ${c.new_text}`), confirmLabel: localText("Apply") });
      if (yes) {
        await post("apply", { confirm: true, keys });
        unticked = new Set();
        ctx.toast("Settings saved: will work from the next launch.", "ok");
        if (drawSwitches) {
          drawSwitches();
        }
      }
    }

    async function saveProfile() {
      const box = ui.input({ value: `${data.plan.goal_name} ${data.plan.output_name}`, maxLength: 40, ariaLabel: localText("Profile name"), block: true });
      const ok = await ui.modal({ title: localText("Save as a profile"), icon: "save", body: h("div", { class: "stack" },
        h("p", { class: "muted" }, localText("It saves the values from the selection, not the current settings of the game.")), box),
      actions: [{ label: localText("Cancellation"), value: false }, { label: localText("Save"), kind: "primary", value: true, autofocus: true }] }).open();
      if (ok) {
        await post("save-profile", { name: (box.control || box).value });
        ctx.toast("Profile saved.", "ok");
      }
    }

    async function undo() {
      const u = data.undo;
      const yes = await ctx.confirm({ title: localText("Return the previous settings?"), text: localText("The values that were before the last application will return."),
        items: u.changes.map((c) => `${c.label}: ${c.now_text} → ${c.back_text}`), confirmLabel: localText("Return") });
      if (yes) {
        await post("undo", { confirm: true });
        ctx.toast("Previous settings returned.", "ok");
        if (drawSwitches) {
          drawSwitches();
        }
      }
    }

    function planCard(plan) {
      const parts = [];
      if (plan.prompt) {
        parts.push(ui.banner({ kind: "warn", title: localText("Configure the configuration"), text: plan.prompt }));
      }
      if (plan.warnings.length) {
        parts.push(ui.banner({ kind: "warn", title: localText("Pay attention"),
          text: h("ul", { class: "tu-list" }, plan.warnings.map((text) => h("li", {}, text))) }));
      }
      parts.push(h("ul", { class: "tu-list muted" }, plan.reasons.map((r) => h("li", { class: r.tone ? `tu-tone-${r.tone}` : "" }, r.text))));
      if (plan.changes.length) {
        parts.push(ui.table({
          dense: true,
          columns: [
            { key: "take", label: "", width: "2.5rem", render: (r) => h("input", { type: "checkbox", checked: !unticked.has(r.key),
              "aria-label": `Apply: ${r.label}`, onChange: (e) => { if (e.target.checked) { unticked.delete(r.key); } else { unticked.add(r.key); } } }) },
            { key: "label", label: localText("Parameter"), render: (r) => h("span", {}, r.label,
              r.restart ? h("span", { class: "tu-restart", title: localText("Acting after restarting the game") }, " ⟳") : null) },
            { key: "old_text", label: localText("Now") },
            { key: "new_text", label: localText("Stanet"), render: (r) => h("strong", {}, r.new_text) },
            { key: "why", label: localText("Why?"), render: (r) => h("span", { class: "muted" }, r.why || "") },
          ],
          rows: plan.changes,
        }));
        parts.push(h("p", { class: "muted" }, `⟳ ${plan.restart_note}${data.game_running ? localText(" The game is now running: you will see changes after the restart.") : ""}`));
      } else {
        parts.push(ui.emptyState({ compact: true, icon: "check-circle", title: localText("Nothing to change"),
          text: localText("The settings of the game already coincide with the selection for this purpose.") }));
      }
      const m = data.measured;
      parts.push(ui.grid({ min: "16rem" },
        ui.stat({ label: localText("Frame limit"), value: String(plan.fps_cap.value), unit: localText("FPS"), hint: localText("limiting above, not the result") }),
        ui.stat({ label: localText("Measurement"), value: m.available ? fmt.fps(m.fps) : null, unit: localText("FPS"), why: m.text,
          hint: m.available ? `${m.profile || ""}${m.when ? ` · ${fmt.date(m.when)}` : ""}${m.frame_generation ? localText(" · basic FPS, generationless") : ""}` : null }),
        ui.stat({ label: localText("Output and render"), value: `${plan.output_name}`, hint: plan.render ? `renderer ${plan.render.replace("x", "×")}` : "render", plain: true })));
      parts.push(ui.row(
        ui.button({ label: localText("Apply"), icon: "check", kind: "primary", disabled: !plan.changes.length, onClick: apply }),
        ui.button({ label: localText("Save as a profile"), icon: "save", onClick: saveProfile }),
        ui.button({ label: localText("Return the previous settings"), icon: "undo", disabled: !data.undo || data.undo.other_runtime || !data.undo.changes.length,
          title: data.undo ? (data.undo.other_runtime ? localText("Saved for another runtime") : "") : localText("Selection hasn’t applied anything yet"), onClick: undo })));
      if (!data.can_write) {
        parts.push(h("p", { class: "muted" }, localText("Viewing mode: «Apply» If you refuse, the game settings file will not change.")));
      }
      if (data.saved.length) {
        parts.push(h("h3", { class: "tu-sub" }, localText("Saved profiles")), ui.table({
          dense: true,
          columns: [
            { key: "name", label: localText("Profile") },
            { key: "summary", label: localText("Meanings"), render: (r) => h("span", { class: "muted" }, r.summary) },
            { key: "act", label: "", render: (r) => ui.row(
              ui.button({ label: localText("Apply"), size: "s", onClick: async () => {
                if (await ctx.confirm({ title: `Apply the profile «${r.name}»?`, text: `${r.summary}. ${data.plan.restart_note}`, confirmLabel: localText("Apply") })) {
                  await post("profile/apply", { name: r.name, confirm: true });
                } } }),
              ui.button({ label: localText("Delete"), size: "s", kind: "ghost", onClick: async () => {
                if (await ctx.confirm({ title: `Delete profile «${r.name}»?`, text: localText("Only the launcher recording is deleted; game settings do not change."), danger: true, confirmLabel: localText("Delete") })) {
                  await post("profile/delete", { name: r.name, confirm: true });
                } } })) },
          ],
          rows: data.saved,
        }));
      }
      const who = plan.adapter ? `${plan.adapter.name}${plan.by_hand ? localText(" (hand-written)") : ""}` : localText("Adapter undefined");
      return ui.card({ title: localText("What’s going to change?"), icon: "sliders", subtitle: `Calculation for: ${who}, ${plan.output_name}, goal «${plan.goal_name}».`,
        actions: ui.chip({ label: plan.label, tone: plan.measured_basis ? "ok" : (plan.basis === "general" ? "warn" : "accent") }) }, ...parts);
    }

    // ---------------------------------------------------------------- the launch check

    async function runCheck() {
      check = await api.get("/api/tuning/launch-check", null, { signal: ctx.signal });
      render();
    }

    function checkCard() {
      const parts = [h("p", { class: "muted" }, localText("Comparison of three places: what the page shows, what is written in cognac-settings.json and that the launch will transmit ")
        + localText("Cognac.exe. The game does not start: the team itself is shown."))];
      if (!check) {
        parts.push(ui.button({ label: localText("Check it out"), icon: "search", onClick: runCheck }));
      } else if (!check.active) {
        parts.push(ui.banner({ kind: "info", text: check.text }));
      } else {
        for (const p of check.problems) {
          parts.push(ui.banner({ kind: "bad", title: localText("Launch will stop"), text: `${p.text} ${p.fix || ""}` }));
        }
        parts.push(h("p", { class: "tu-effective" }, check.effective), h("p", { class: "muted" }, check.mode));
        const env = check.user_env;
        const overridden = Object.entries(env.overridden || {});
        const own = Object.entries(env.own || {});
        if (overridden.length || own.length || env.user_ps1) {
          parts.push(ui.banner({ kind: "info", title: localText("Yours user.env"),
            text: h("ul", { class: "tu-list" },
              overridden.map(([name, pair]) => h("li", {}, `${name}=${pair[0]} — When launched from the launcher, the profile wins: ${pair[1] === null || pair[1] === undefined ? "variable" : pair[1]}`)),
              own.map(([name, value]) => h("li", {}, `${name}=${value} — will remain in force: the launcher settings do not specify this variable`)),
              env.user_ps1 ? h("li", {}, localText("There’s one in the runtime file user.ps1: This is a script, you can’t read it beforehand; It is executed before the profile settings.")) : null) }));
        }
        parts.push(ui.table({
          dense: true,
          columns: [
            { key: "label", label: localText("Setting up") },
            { key: "page_text", label: localText("On the page") },
            { key: "file_text", label: localText("In the file"), render: (r) => h("span", { class: r.state === "differs" ? "tu-tone-bad" : "" }, r.file_text) },
            { key: "start", label: localText("At launch"), render: (r) => (r.start ? h("span", { class: "mono" }, r.start)
              : h("span", { class: "muted" }, r.why || "nontransmittable")) },
            { key: "last", label: localText("Last launch"), render: (r) => (r.last_state === null || r.last_state === undefined ? h("span", { class: "muted" }, "—")
              : h("span", { class: r.last_state === "ok" ? "tu-tone-ok" : "tu-tone-warn" }, r.last_state === "ok" ? "equally" : `was: ${r.last === null || r.last === undefined ? localText("not set") : r.last}`)) },
          ],
          rows: check.rows,
        }));
        if (check.options.length) {
          parts.push(h("p", { class: "muted" }, `In the game settings file (${check.preset}) lines will be added: ${check.options.join("; ")}.`));
        }
        for (const note of check.notes) {
          parts.push(h("p", { class: "muted" }, note));
        }
        const last = check.last;
        parts.push(h("p", {}, last ? `Last launch (${fmt.date(last.when)}): conclusion ${last.resolution ? last.resolution.replace("x", "×") : "written"}`
          + `${last.render ? `, renderer ${last.render.replace("x", "×")} (${last.upscaler})` : localText(", scaling in the journal is not noted")}`
          + ` · matched ${last.matches} of ${last.total} variable.` : localText("The log of the last run is not: compare with what received the runtime, while nothing with.")));
        if (check.command) {
          parts.push(h("h3", { class: "tu-sub" }, localText("Launch command (nothing starts))")), h("pre", { class: "mono selectable tu-command" }, check.command.map((word) => (/\s/.test(word) ? `"${word}"` : word)).join(" ")));
        }
        parts.push(ui.button({ label: localText("Check again"), icon: "refresh", size: "s", onClick: runCheck }));
      }
      return ui.card({ title: localText("Launch verification"), icon: "shield-check" }, ...parts);
    }

    // ---------------------------------------------------------------- the page

    function render() {
      const pc = data.pc;
      const parts = [];
      if (pc.fixture) {
        parts.push(ui.banner({ kind: "info", title: localText("Equipment test data"), text: `${pc.fixture.note}: ${pc.fixture.title}.` }));
      }
      // (What must be said before a start, a chosen upscaler without its library, is shown by the shell on every page.)
      parts.push(hardwareCard(pc));
      if (!data.active) {
        parts.push(ui.banner({ kind: "info", title: localText("Selection works for a runtime Cognac"),
          text: localText("Active Runtime is Not a Package Cognac. Equipment is shown and settings are selected on the page «Graphics»."),
          actions: ui.button({ label: localText("Select a runtime"), size: "s", onClick: () => ctx.go("settings") }) }));
        body.replaceChildren(...parts);
        return;
      }
      parts.push(h("div", { class: "grid tu-two" }, manualCard(data.manual), wishCard(data.wish)));
      parts.push(planCard(data.plan));
      parts.push(ui.card({ title: localText("Separate switches"), icon: "bolt",
        subtitle: localText("Frame generation, Reflex 2 Frame Warp and Neural Rendering The selection is not included: each is a separate solution.") }, switchBox));
      parts.push(checkCard());
      body.replaceChildren(...parts);
    }

    ctx.on("changed", (event) => {
      if (!event || !event.module || ["hardware", "runtimes", "tuning", "components"].includes(event.module)) {
        load(false);
      }
    });
    await load(false);
    try {
      const mod = await import("../cognac.js");
      drawSwitches = await mod.switches(switchBox, ctx, ["fg", "fg_gen", "mfg_unlocker", "frame_warp", "frame_warp_deg", "neural", "neural_scale"]);
    } catch (err) {
      ui.report(err);
    }
    return () => {};
  },
};
