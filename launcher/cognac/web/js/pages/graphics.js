// Cognac Launcher — page "Графика" (owner: GRAPHICS).
// The performance profiles, every graphics option of the start (backend/config.py's schema), what a start would run
// ("Что будет запущено") and the start script's own dry run. Changes are saved at once; a control whose change the
// launcher refuses goes back by itself (ui.js) and the refusal is shown as a toast with the launcher's own words.

// The words of the start script's "@leonida picture" line (the values in words: ctx.fmt.picture).
import { t, pl } from "../i18n.js";

const DRY_KEYS = [
  ["console", t("Console")], ["output", t("Output")], ["render", t("Render")], ["scale", t("Render scale")],
  ["upscaler", t("Scaling")], ["dynamic", t("Dynamic resolution")], ["cap", t("Frame limit")],
  ["sharpen", t("Sharpness")], ["title", t("Game settings set")], ["anisotropy", t("Anisotropy")],
  ["raytracing", t("Ray tracing")], ["cushion_mb", t("Committed memory headroom")],
];

function capital(text) {
  return text ? text.charAt(0).toUpperCase() + text.slice(1) : text;
}

function cancelled() {
  // ui.report() ignores an error marked aborted: the control goes back without a toast.
  const err = new Error(t("Cancelled."));
  err.aborted = true;
  return err;
}

export default {
  id: "graphics",
  title: t("Graphics"),
  icon: "sliders",
  order: 20,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;

    const ve = await import("../cognac.js");
    const box = h("div");
    if (await ve.options(box, ctx)) {
      const device=h("span",{class:"device-caption"});
      el.append(ui.pageHeader({title:"Графика",subtitle:"Изменения вступят в силу при следующем запуске.",actions:[device]}),box);
      api.get("/api/runner/preflight",null,{signal:ctx.signal}).then(report=>{
        const gpu=report.facts?.gpus?.[0]?.name;
        if(gpu)device.replaceChildren(ui.icon("gpu"),gpu);
      }).catch(()=>{});
      return;
    }
    let schema = null;
    let state = null;
    let pending = 0;
    let reloadTimer = 0;
    let running = false;
    const fields = new Map();          // option id -> { option, field, control, signature }
    const profileCards = new Map();    // profile id -> refs

    // ---------------------------------------------------------------- the frame of the page

    const resetButton = ui.button({
      label: t("Reset"), icon: "undo", kind: "ghost",
      title: t("Restore the recommended profile and turn off diagnostics"),
      onClick: async () => {
        const ok = await ctx.confirm({
          title: t("Reset graphics settings?"),
          text: t("The recommended profile will be selected (for this graphics card or \"Performance\"); \"Custom ")
            + t("settings\" and diagnostics will be forgotten. The game and data folders do not change."),
          danger: true, confirmLabel: t("Reset"),
        });
        if (!ok) {
          return;
        }
        apply(await api.post("/api/config/reset", { confirm: true }));
        ctx.toast(t("Graphics settings reset."), "ok");
      },
    });
    const header = ui.pageHeader({
      title: t("Graphics"),
      subtitle: t("Performance profiles and the game's picture. Everything is saved at once and takes effect from the next launch."),
      actions: resetButton,
    });
    const envRow = h("div", { class: "gfx-env", "aria-label": t("What this PC has") });
    const banners = h("div", { class: "gfx-banners", "aria-live": "polite" });
    const body = h("div", { class: "gfx-body" }, ui.skeleton({ height: "14rem" }), ui.skeleton({ lines: 6 }));
    el.append(header, envRow, banners, body);

    // ---------------------------------------------------------------- loading

    async function load() {
      try {
        [schema, state] = await Promise.all([api.get("/api/config/schema"), api.get("/api/config/state")]);
      } catch (err) {
        body.replaceChildren(ui.banner({
          kind: "bad", title: t("Graphics settings did not load"), text: err.message,
          actions: ui.button({ label: t("Retry"), icon: "refresh", size: "s", onClick: () => load() }),
        }));
        return;
      }
      build();
      apply(state);
    }

    function scheduleReload() {
      clearTimeout(reloadTimer);
      reloadTimer = setTimeout(async () => {
        if (!schema) {
          return;
        }
        if (pending > 0) {
          scheduleReload();
          return;
        }
        try {
          apply(await api.get("/api/config/state"));
        } catch (err) {
          if (!err.aborted) {
            console.warn("graphics: state", err);
          }
        }
      }, 200);
    }

    async function saveOption(id, value, extra = {}) {
      pending += 1;
      try {
        const next = await api.post("/api/config/option", { id, value, ...extra });
        const before = state ? state.profile : null;
        apply(next);
        const notes = [];
        if (next.adjusted && next.adjusted.length) {
          notes.push(t`also changed: ${fmt.list(next.adjusted.map((a) => `${a.label} — ${a.value_label}`))}`);
        }
        if (before && before !== next.profile && next.profile === "custom") {
          notes.push(t("the profile is now \"Custom settings\""));
        }
        if (notes.length) {
          ctx.toast(notes.join("; ").replace(/^./, (c) => c.toUpperCase()) + ".", "info");
        }
        return next;
      } finally {
        pending -= 1;
      }
    }

    async function chooseProfile(id) {
      pending += 1;
      try {
        const next = await api.post("/api/config/profile", { id });
        apply(next);
        ctx.toast(t`Profile "${next.profile_name}" selected.`, "ok");
      } finally {
        pending -= 1;
      }
    }

    // ---------------------------------------------------------------- building (once)

    function build() {
      fields.clear();
      profileCards.clear();
      body.replaceChildren(buildProfiles(), buildSettings(), buildBar());
    }

    // ---- profiles

    function buildProfiles() {
      const grid = ui.grid({ min: "22rem", class: "gfx-profiles" });
      for (const profile of schema.profiles) {
        grid.append(buildProfileCard(profile));
      }
      return ui.section({
        title: t("Profiles"),
        description: t("A profile sets all the settings below. A profile's FPS is not promised: the card shows the last measurement ")
          + t("with it on this PC, scene frames only (cutscenes and menus do not count)."),
      }, grid, buildQuick());
    }

    function buildProfileCard(profile) {
      const selectedBadge = ui.badge(t("Selected"), "accent");
      const recommendBadge = ui.badge(t("Recommended for this graphics card"), "ok");
      const badges = h("div", { class: "gfx-profile__badges" }, selectedBadge, recommendBadge);
      const summary = h("ul", { class: "gfx-profile__sets", "aria-label": t("What the profile sets") });
      const stat = ui.stat({
        label: t("Last measurement"), unit: t("fps"), size: "l", tone: "gradient", value: null,
        why: t("Not played with this profile yet"),
      });
      const reference = profile.reference ? h("p", { class: "gfx-profile__reference" }, profile.reference.text) : null;
      // (The reference of another evening stands only until this PC has a measured run of the profile.)
      const capSlot = h("div", { class: "gfx-profile__variant" });
      const choose = ui.button({
        label: t("Select"), icon: "check", kind: "secondary", block: true,
        onClick: () => chooseProfile(profile.id),
      });
      const card = ui.card({
        title: profile.name, class: "gfx-profile", actions: null,
      },
      badges,
      h("p", { class: "gfx-profile__description" }, profile.description),
      summary, stat, reference, capSlot);
      card.dataset.profile = profile.id;
      card.body.append(h("div", { class: "gfx-profile__foot" }, choose));
      card.addEventListener("click", (event) => {
        if (event.target.closest("button, [role='radio'], [role='radiogroup'], a")) {
          return;
        }
        if (state && state.profile !== profile.id) {
          chooseProfile(profile.id).catch(ui.report);
        }
      });
      profileCards.set(profile.id, { profile, card, selectedBadge, recommendBadge, summary, stat, choose, capSlot,
        reference });
      return card;
    }

    function updateProfiles() {
      for (const [id, refs] of profileCards) {
        const selected = state.profile === id;
        // A profile made for one card (the RTX 3060 ones) is not shown to another card, unless it is the choice.
        refs.card.hidden = !selected && (state.hidden_profiles || []).includes(id);
        refs.card.dataset.selected = selected ? "true" : "false";
        refs.selectedBadge.hidden = !selected;
        refs.recommendBadge.hidden = state.recommended !== id;
        refs.recommendBadge.title = state.recommended === id ? (state.recommended_reason || "") : "";
        refs.choose.setLabel(selected ? t("Selected") : t("Select"));
        refs.choose.setDisabled(selected);
        refs.choose.setAttribute("aria-pressed", selected ? "true" : "false");

        let lines = refs.profile.summary || null;
        if (id === "custom") {
          lines = state.custom ? customSummary(state.custom) : null;
        } else if (id === state.profile) {
          lines = state.describe.summary;
        }
        refs.summary.replaceChildren(...(lines && lines.length
          ? lines.map((line) => h("li", {}, line))
          : [h("li", { class: "dim" }, t("Nothing has been changed by hand yet"))]));

        const run = state.measured && state.measured[id];
        const scene = run && run.scene;
        if (scene && Number.isFinite(scene.fps_average)) {
          const parts = [];
          if (Number.isFinite(scene.seconds)) {
            parts.push(t`scene ${fmt.duration(scene.seconds)}`
              + (Number.isFinite(scene.frames) ? `, ${fmt.count(scene.frames, ...pl("frame|frames"))}` : ""));
          }
          if (Number.isFinite(scene.frame_ms_median)) {
            parts.push(t`median frame ${fmt.ms(scene.frame_ms_median)}`);
          }
          if (Number.isFinite(scene.fps_1_percent_low)) {
            parts.push(t`1 % worst frames ${fmt.fps(scene.fps_1_percent_low)}`);
          }
          if (Number.isFinite(run.fps_cap)) {
            parts.push(run.fps_cap ? t`limit ${run.fps_cap} fps` : t("no frame limit"));
          }
          if (run.at) {
            parts.push(fmt.date(run.at));
          }
          refs.stat.set({ value: fmt.fps(scene.fps_average), hint: parts.join(" · ") });
        } else {
          refs.stat.set({ value: null, why: t("Not played with this profile yet: the number will appear after a launch") });
        }
        if (refs.reference) {
          refs.reference.hidden = Boolean(scene && Number.isFinite(scene.fps_average));
        }

        // The RTX 3060 profile's own frame caps, while it is the one chosen.
        const variants = refs.profile.variants && refs.profile.variants.fps_cap;
        if (variants && selected) {
          if (!refs.capControl) {   // made once and then updated, so that the keyboard focus stays on it
            const labelId = ui.uid("cap");
            refs.capControl = ui.segmented({
              size: "s", value: state.options.fps_cap,
              options: variants.map((v) => ({
                value: v, label: v ? String(v) : t("no"),
                title: v === 20 ? t("The most even frame pacing") : v === 30 ? t("Target") : t("Unlimited"),
              })),
              onChange: (v) => saveOption("fps_cap", v),
            });
            refs.capControl.setAttribute("aria-labelledby", labelId);
            refs.capSlot.replaceChildren(
              h("span", { class: "gfx-profile__variant-label", id: labelId }, t("Frame limit")), refs.capControl);
          } else {
            refs.capControl.setValue(state.options.fps_cap);
          }
        } else if (refs.capControl) {
          refs.capControl = null;
          refs.capSlot.replaceChildren();
        }
      }
    }

    function customSummary(custom) {
      const lines = [custom.console === "series-x" ? "Series X" : "Series S"];
      lines.push(custom.upscaler === "dlss" ? `DLSS «${optionLabel("dlss_mode", custom.dlss_mode)}»`
        : custom.upscaler === "stretch" ? t("stretch without smoothing") : t("game upscaler"));
      lines.push(t`game set "${fmt.titleSet(custom.title_graphics)}"`);
      lines.push(custom.fps_cap ? t`up to ${custom.fps_cap} fps` : t("no frame limit"));
      lines.push(t`sharpness ${fmt.num(custom.sharpen, 2, { trim: true })}`);
      return lines;
    }

    // ---- one click lighter

    let quickRow = null;
    function buildQuick() {
      quickRow = h("div", { class: "gfx-quick__actions" });
      return ui.card({
        tile: true, icon: "bolt", title: t("Faster in one click"), class: "gfx-quick",
        subtitle: t("The target is 30 fps. The frame here is bound by the CPU thread that submits the draw ")
          + t("commands. Try the light game set and a shorter draw distance (their cost is not measured on this PC) and ")
          + t("check the result on the \"Monitoring\" page."),
        actions: ui.button({ label: t("Monitoring"), icon: "activity", kind: "ghost", size: "s",
          onClick: () => ctx.go("monitor") }),
      }, quickRow);
    }

    function updateQuick() {
      const items = [
        { label: t("\"Performance\" profile"), active: state.profile === "performance",
          run: () => chooseProfile("performance") },
        { label: t("\"Light graphics\" profile"), active: state.profile === "lite", run: () => chooseProfile("lite") },
        { label: t("Draw distance 0.5"), active: state.options.lod_scale === 0.5,
          run: () => saveOption("lod_scale", 0.5) },
        { label: t("Grass 0.2"), active: state.options.grass_lod === 0.2, run: () => saveOption("grass_lod", 0.2) },
      ];
      quickRow.replaceChildren(...items.map((item) => ui.button({
        label: item.label, icon: item.active ? "check" : "arrow-down", size: "s",
        kind: item.active ? "ghost" : "secondary", disabled: item.active,
        title: item.active ? t("Already selected") : t("Apply"),
        onClick: item.run,
      })));
    }

    // ---- the option groups

    function optionLabel(id, value) {
      const option = schema.options.find((o) => o.id === id);
      const item = option && option.values ? option.values.find((v) => v.value === value) : null;
      return item ? item.label : String(value);
    }

    function choiceItems(option) {
      const av = state.availability[option.id] || {};
      return option.values.map((item, index) => {
        const reason = av.values ? av.values[index] : null;
        let label = item.label;
        if (item.value === "set" && (option.title_key || av.set_label)) {
          label = t`As in the set (${av.set_label || t("game file value")})`;
        }
        return {
          value: item.value, label, hint: reason || item.hint || undefined,
          disabled: Boolean(reason), title: reason || item.hint || undefined,
        };
      });
    }

    function makeControl(option) {
      const value = state.options[option.id];
      const av = state.availability[option.id] || {};
      const disabled = !av.available;
      if (option.kind === "toggle") {
        return ui.toggle({
          checked: Boolean(value), disabled,
          onChange: option.id === "ray_tracing" ? rayTracing : (on) => saveOption(option.id, on),
        });
      }
      if (option.kind === "slider") {
        return ui.slider({
          min: option.min, max: option.max, step: option.step, value, disabled,
          format: (v) => fmt.num(v, 2, { trim: true }),
          onChange: (v) => saveOption(option.id, v),
        });
      }
      if (option.kind === "choice" && option.control === "segmented") {
        return ui.segmented({
          options: choiceItems(option), value, disabled,
          onChange: (v) => saveOption(option.id, v),
        });
      }
      if (option.kind === "choice") {
        return ui.select({
          options: choiceItems(option), value, disabled,
          onChange: (v) => saveOption(option.id, v),
        });
      }
      const shown = state.info[option.id] || fmt.DASH;
      const numeric = /^[\d\s×,.–−-]+$/.test(shown);
      return h("div", { class: ["gfx-info", !numeric && "gfx-info--text"] }, numeric ? ui.num(shown) : shown);
    }

    async function rayTracing(on) {
      if (on) {
        const ok = await ctx.confirm({
          title: t("Turn on ray tracing?"),
          text: t("This is the game's own ray tracing. On an RTX 4060 Ti it gave 3 to 7 frames per second, ")
            + t("it took up to 4 GB of extra video memory, and the first shader build took several minutes.")
            + t("\n\nIt is not part of any profile: the profile will become \"Custom settings\"."),
          danger: true, confirmLabel: t("Turn on"),
        });
        if (!ok) {
          throw cancelled();
        }
      }
      return saveOption("ray_tracing", on, { confirmed: on });
    }

    function signature(option) {
      const av = state.availability[option.id] || {};
      return JSON.stringify([av.available, option.values ? choiceItems(option).map((i) => [i.label, i.disabled]) : 0]);
    }

    function makeField(option) {
      const badges = [];
      if (option.group === "experimental") {
        badges.push(ui.badge(t("being measured"), "info"));
      } else if (option.experimental) {
        badges.push(ui.badge(t("experimental"), "warn"));
      }
      if (option.danger) {
        badges.push(ui.badge(t("very heavy"), "bad"));
      }
      const control = makeControl(option);
      const field = ui.field({ label: option.label, hint: option.hint, badges, control });
      field.dataset.option = option.id;
      if (option.applies && option.kind !== "info") {
        field.querySelector(".field__text").append(h("p", { class: "gfx-applies" },
          h("span", { class: "visually-hidden" }, t("Passed as ")), option.applies));
      }
      fields.set(option.id, { option, field, control, signature: signature(option) });
      return field;
    }

    function remount(entry) {
      const fresh = makeControl(entry.option);
      const oldTarget = entry.control.control || entry.control;
      const target = fresh.control || fresh;
      for (const name of ["aria-labelledby", "aria-describedby"]) {
        const value = oldTarget.getAttribute && oldTarget.getAttribute(name);
        if (value && target.setAttribute && !target.hasAttribute("aria-label")) {
          target.setAttribute(name, value);
        }
      }
      const hadFocus = entry.control.contains(document.activeElement);
      entry.field.querySelector(".field__control").replaceChildren(fresh);
      entry.control = fresh;
      if (hadFocus && typeof target.focus === "function") {
        target.focus();
      }
    }

    function updateField(entry) {
      const { option, field } = entry;
      const av = state.availability[option.id] || {};
      const hide = av.hidden || (option.feature && !av.available);
      field.hidden = Boolean(hide);
      if (hide) {
        return;
      }
      const sig = signature(option);
      if (option.kind === "info") {
        entry.field.querySelector(".field__control").replaceChildren(makeControl(option));
      } else if (sig !== entry.signature) {
        entry.signature = sig;
        remount(entry);
      } else if (typeof entry.control.setValue === "function") {
        entry.control.setValue(option.kind === "toggle" ? Boolean(state.options[option.id]) : state.options[option.id]);
      }
      field.setDisabled(!av.available);
      if (!av.available && av.reason) {
        field.setNote({ text: t`Not available: ${av.reason}.`, tone: null, icon: "lock" });
      } else if (av.note) {
        field.setNote(av.note);
      } else if (av.details) {
        field.setNote({ text: t`From d3d12\\docs\\switches.md: ${av.details}`, tone: null, icon: "info" });
      } else {
        field.setNote(null);
      }
    }

    let unavailableList = null;
    let unavailableCount = null;
    let groupCards = new Map();

    function buildSettings() {
      const columns = h("div", { class: "gfx-groups" });
      groupCards = new Map();
      for (const group of schema.groups) {
        if (group.id === "unavailable") {
          columns.append(buildUnavailable(group));
          continue;
        }
        const options = schema.options.filter((o) => o.group === group.id && o.kind !== "unavailable");
        if (!options.length) {
          continue;
        }
        const card = ui.card({ title: group.title, icon: group.icon, subtitle: group.description, class: "gfx-group" },
          ...options.map(makeField));
        card.dataset.group = group.id;
        groupCards.set(group.id, card);
        columns.append(card);
      }
      return ui.section({
        title: t("Settings"),
        description: t("Each setting is passed to the launch script as an explicit switch. \"Experimental\" means its cost on this ")
          + t("PC has not been measured yet."),
      }, columns);
    }

    function buildUnavailable(group) {
      unavailableList = h("ul", { class: "gfx-unavail", id: ui.uid("unavail"), hidden: true });
      unavailableCount = ui.badge("0");
      const toggle = ui.button({
        label: t("Show"), icon: "chevron-down", kind: "ghost", size: "s",
        onClick: () => {
          const open = unavailableList.hidden;
          unavailableList.hidden = !open;
          toggle.setLabel(open ? t("Hide") : t("Show"));
          toggle.setAttribute("aria-expanded", open ? "true" : "false");
        },
      });
      toggle.setAttribute("aria-expanded", "false");
      toggle.setAttribute("aria-controls", unavailableList.id);
      const card = ui.card({
        title: group.title, icon: group.icon, subtitle: group.description, class: "gfx-group gfx-group--unavailable",
        actions: [unavailableCount, toggle],
      }, unavailableList);
      card.dataset.group = group.id;
      return card;
    }

    function updateUnavailable() {
      const items = schema.options.filter((o) => {
        const av = state.availability[o.id] || {};
        return (o.kind === "unavailable" || o.feature) && !av.available && !av.hidden;
      });
      unavailableCount.textContent = String(items.length);
      unavailableList.replaceChildren(...items.map((o) => h("li", { class: "gfx-unavail__item" },
        ui.unavailable(state.availability[o.id].reason, { title: o.label }))));
    }

    function updateGroups() {
      for (const entry of fields.values()) {
        updateField(entry);
      }
      for (const [id, card] of groupCards) {
        const shown = [...card.body.querySelectorAll(".field")].some((f) => !f.hidden);
        card.hidden = !shown;
        if (id === "rt") {
          card.setTone(state.options.ray_tracing ? "bad" : null);
        }
      }
      updateUnavailable();
    }

    // ---- what a start would run

    let bar = null;
    function buildBar() {
      const chips = h("ul", { class: "gfx-bar__chips", "aria-label": t("Launch picture") });
      const profileName = h("span", { class: "gfx-bar__profile" });
      const warnChip = h("span", { class: "gfx-bar__warn" });
      const cmdText = h("code", { class: "gfx-bar__cmd-text selectable", tabindex: "0",
        "aria-label": t("Launch command") });
      const expand = ui.iconButton({
        icon: "chevron-down", label: t("Show the whole command"), size: "s",
        onClick: () => {
          const open = !bar.root.classList.contains("is-open");
          bar.root.classList.toggle("is-open", open);
          expand.setAttribute("aria-expanded", open ? "true" : "false");
          expand.setLabel(open ? t("Collapse the command") : t("Show the whole command"));
        },
      });
      expand.setAttribute("aria-expanded", "false");
      const copy = ui.iconButton({ icon: "copy", label: t("Copy the command for PowerShell"), size: "s", onClick: copyLine });
      const dry = ui.button({
        label: t("Check without launching"), icon: "terminal", kind: "primary",
        title: t("The launch script with -DryRun: prints the memory check and all settings, launches nothing"),
        onClick: dryRun,
      });
      const root = h("div", { class: "gfx-bar", role: "region", "aria-label": t("What will be launched") },
        h("div", { class: "gfx-bar__main" },
          h("div", { class: "gfx-bar__head" },
            h("h2", { class: "gfx-bar__title" }, t("What will be launched")), profileName, warnChip,
            h("span", { class: "gfx-bar__tools" }, copy, expand)),
          chips,
          h("div", { class: "gfx-bar__cmd" }, cmdText)),
        h("div", { class: "gfx-bar__actions" }, dry));
      bar = { root, chips, profileName, warnChip, cmdText, copy, expand, dry };
      return root;
    }

    function updateBar() {
      const d = state.describe;
      bar.profileName.replaceChildren(ui.chip({ label: d.profile_name, icon: "sliders", tone: "accent" }));
      const out = `${fmt.resolution(d.render)} → ${fmt.resolution(d.output)}`;
      const items = [
        fmt.consoleName(d.console),
        capital(fmt.upscaler(d.upscaler)),
        d.dynamic_resolution && d.render_min ? `${fmt.resolution(d.render_min)}–${fmt.resolution(d.render)} → ${fmt.resolution(d.output)}` : out,
        d.fps_cap ? t`up to ${d.fps_cap} fps` : t("no frame limit"),
        t`set "${fmt.titleSet(d.title_graphics)}"`,
        t`sharpness ${fmt.num(d.sharpen, 2, { trim: true })}`,
        d.anisotropy_text || (d.anisotropy ? t`anisotropy ${d.anisotropy}×` : t("anisotropy as in the game file")),
        d.fullscreen ? t("fullscreen") : t("windowed"),
      ];
      if (d.ray_tracing) {
        items.push(t("ray tracing"));
      }
      if (d.frame_generation) {
        items.push(d.frame_generation === "dlss" ? t("DLSS frame generation") : t("FSR 3 frame generation"));
      }
      if (Object.keys(d.title_set || {}).length) {
        items.push(t`game switches: ${Object.keys(d.title_set).length}`);
      }
      bar.chips.replaceChildren(...items.map((text) => h("li", { class: "gfx-bar__chip" }, text)));
      const warnings = d.warnings || [];
      bar.warnChip.replaceChildren(warnings.length
        ? ui.chip({ label: fmt.count(warnings.length, ...pl("warning|warnings")),
          icon: "alert", tone: "warn", onClick: () => banners.scrollIntoView({ block: "nearest", behavior: "smooth" }) })
        : "");
      const command = state.command || {};
      if (command.line) {
        bar.cmdText.textContent = command.line;
        bar.cmdText.classList.remove("is-error");
        bar.copy.setDisabled(false);
        bar.dry.setDisabled(false);
        bar.dry.title = state.can_run ? t("The launch script with -DryRun: prints the memory check and all settings, ")
          + t("launches nothing") : t("Preview mode: shows the command but does not run the script");
      } else {
        bar.cmdText.textContent = command.error || t("The command is not built.");
        bar.cmdText.classList.add("is-error");
        bar.copy.setDisabled(true);
        bar.dry.setDisabled(true);
      }
    }

    async function copyLine() {
      const line = state && state.command && state.command.line;
      if (!line) {
        return;
      }
      try {
        await navigator.clipboard.writeText(line);
      } catch {
        const area = h("textarea", { class: "visually-hidden", readonly: true });
        area.value = line;
        document.body.append(area);
        area.select();
        const ok = document.execCommand("copy");
        area.remove();
        if (!ok) {
          throw new Error(t("The clipboard is not available: select the command and copy it yourself (Ctrl+C)."));
        }
      }
      ctx.toast(t("Command copied: you can paste it into PowerShell."), "ok");
    }

    // ---- the dry run

    async function dryRun() {
      const answer = await api.post("/api/config/dry-run");
      // (The dialog lives outside .page-graphics: only the components' own classes style it.)
      const content = h("div", { class: "stack" });
      const commandBox = (line) => ui.logView({ lines: [line], label: t("Launch command"), tone: () => null });
      const dialog = ui.modal({
        title: t("Check without launching", 1), icon: "terminal", size: "l", body: content,
        actions: [{ label: t("Close"), kind: "secondary", value: true, autofocus: true }],
      });
      if (answer.preview) {
        content.append(
          ui.banner({ kind: "info", title: t("Preview mode"),
            text: t("The launcher was opened with --no-run: the script is not run. This is what would be executed.") }),
          commandBox(answer.line || (answer.would_run || []).join(" ")));
        dialog.open();
        return;
      }
      const progress = ui.progress({ label: t("The launch script is checking the settings"), text: "" });
      content.append(progress, commandBox(answer.line || ""));
      dialog.open();
      const job = await ctx.trackJob(answer.job, (j) => {
        if (j && j.text) {
          progress.set({ text: j.text });
        }
      });
      content.replaceChildren(...dryResult(job, answer));
    }

    function dryResult(job, answer) {
      const commandBox = (line) => ui.logView({ lines: [line], label: t("Launch command"), tone: () => null });
      if (job.state !== "done" || !job.result) {
        return [ui.banner({
          kind: "bad", title: job.state === "cancelled" ? t("Check cancelled") : t("Check failed"),
          text: job.error || t("The job did not finish as it should."),
        }), commandBox(answer.line || "")];
      }
      const r = job.result;
      const parts = [];
      if (r.ok) {
        parts.push(ui.banner({ kind: "ok", title: t("The script accepted the settings"),
          text: r.summary || t("The game would have started with them (nothing was launched).") }));
      } else {
        parts.push(ui.banner({ kind: "bad", title: t`The script refused (code ${r.code})`,
          text: (r.lines || []).filter((l) => l.trim() && !l.startsWith("LEONIDA_")).slice(-3).join(" ")
            || t("Details are in the output below.") }));
      }
      if (r.picture) {
        const mismatch = compare(r.picture, state.describe);
        if (mismatch.length) {
          parts.push(ui.banner({ kind: "warn", title: t("The script understood the settings differently from what the launcher shows"),
            text: mismatch.join("; ") }));
        }
        parts.push(ui.kv(DRY_KEYS.filter(([key]) => r.picture[key] !== undefined)
          .map(([key, label]) => [label, pictureValue(key, r.picture[key])])));
      }
      if (r.memory && r.memory.length) {
        parts.push(h("h3", { class: "card__title" }, t("Memory check")),
          ui.logView({ lines: r.memory, label: t("Memory check"), nowrap: true }));
      }
      const count = Object.keys(r.settings || {}).length;
      const all = ui.logView({ lines: r.lines || [], label: t("All script output"), nowrap: true });
      const details = h("details", {},
        h("summary", { class: "link" }, t`All script output (${fmt.count((r.lines || []).length, ...pl("line|lines"))}, `
          + `${fmt.count(count, ...pl("variable|variables"))} LEONIDA_*)`), all);
      parts.push(details);
      return parts;
    }

    function pictureValue(key, value) {
      const words = fmt.picture(key, value);
      return key === "upscaler" ? capital(words) : words;
    }

    function compare(picture, d) {
      const out = [];
      const want = {
        console: d.console, upscaler: d.upscaler, title: d.title_graphics,
        output: `${d.output[0]}x${d.output[1]}`, render: `${d.render[0]}x${d.render[1]}`,
        cap: d.fps_cap ? String(d.fps_cap) : "none", anisotropy: d.anisotropy_arg || "title",
        raytracing: d.ray_tracing ? "on" : "off",
      };
      for (const [key, value] of Object.entries(want)) {
        if (picture[key] !== undefined && picture[key] !== value) {
          const label = (DRY_KEYS.find(([k]) => k === key) || [key, key])[1];
          out.push(t`${label}: script — ${pictureValue(key, picture[key])}, launcher — ${pictureValue(key, value)}`);
        }
      }
      return out;
    }

    // ---------------------------------------------------------------- applying a state

    function updateEnv() {
      const env = state.env || {};
      const chips = [
        ui.chip({ icon: "gpu", label: env.card || t("Graphics card not detected yet"),
          title: env.card ? t("The graphics card the game runs on") : t("PC information is still being collected") }),
        ui.chip({ icon: env.dlss_reason ? "alert" : "check", tone: env.dlss_reason ? "warn" : "ok",
          label: env.dlss_reason ? t("DLSS not available") : t("DLSS ready"), title: env.dlss_reason || t("NVIDIA files and a build with DLSS are in place") }),
        ui.chip({ icon: "memory", label: Number.isFinite(env.ram_gb) ? t`RAM ${fmt.num(env.ram_gb, 0)} GB` : t("RAM —") }),
        ui.chip({ icon: "package", label: t`Build ${env.build || "diag"}`,
          title: env.play_build ? t("The play build is there too") : t("No play build") }),
      ];
      envRow.replaceChildren(...chips);
    }

    function updateBanners() {
      const list = [];
      if (running || state.running) {
        list.push(ui.banner({ kind: "info", title: t("Game running"),
          text: t("Changes are saved and take effect on the next launch.") }));
      }
      for (const warning of state.describe.warnings || []) {
        list.push(ui.banner({ kind: /недоступен|нехватк|Series X берёт/.test(warning) ? "warn" : "info", text: warning }));
      }
      banners.replaceChildren(...list);
    }

    function apply(next) {
      if (!next || !schema) {
        return;
      }
      state = next;
      updateEnv();
      updateBanners();
      updateProfiles();
      updateQuick();
      updateGroups();
      updateBar();
    }

    // ---------------------------------------------------------------- events

    ctx.on("changed", (data) => {
      if (!data || !data.module || data.module === "config") {
        scheduleReload();
      }
    });
    ctx.on("run", (data) => {
      const now = Boolean(data && data.running);
      if (now !== running) {
        running = now;
        if (state) {
          updateBanners();
        }
        scheduleReload();
      }
    });
    ctx.on("connection", (data) => {
      if (data && data.state === "open") {
        scheduleReload();
      }
    });

    await load();
    return () => {
      clearTimeout(reloadTimer);
    };
  },
};
