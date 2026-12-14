// Cognac Launcher — page "Управление" (owner: CONTROLS).
// The mouse, keyboard and gamepad settings of the D3D12 runtime and its key remapping (LEONIDA_KBM_REMAP). What the
// page shows comes from /api/controls/schema (the runtime's own key tables, copied from kbm.rs and checked against
// it by tests/test_cognac_controls.py) and /api/controls/state; every change is a POST that answers the new state.
// The backend works out what a rebinding changes (the key left behind, the action that swaps onto it), and the page
// shows that before anything is saved. Nothing here reaches the game before its next start.

import { t, pl } from "../i18n.js";

const TAB_IDS = ["mouse", "foot", "vehicle", "gamepad", "prompts"];
const CONTEXT_WORD = { foot: t("On foot"), vehicle: t("In vehicles") };
const CONTEXT_ICON = { foot: "walk", vehicle: "car" };
const MODIFIER_CODES = new Set(["ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight"]);
const SENS_STEPS = 1000;

/**
 * The runtime's name (kbm.rs KEY_NAMES) of the key a keydown or keyup reports, or null when the runtime has no name
 * for it. Letters follow the active layout as Windows' virtual keys do (event.key when it is a Latin letter: the key
 * labelled Y on a German keyboard is Y), and fall back to the position on a Cyrillic layout (the key with Ц is W).
 * With Num Lock off Windows reports the number pad as the arrows and Home/End: so does this.
 */
export function keyNameOf(event, schema) {
  const code = typeof event.code === "string" ? event.code : "";
  const key = typeof event.key === "string" ? event.key : "";
  if (/^Key[A-Z]$/.test(code) && /^[a-z]$/i.test(key)) {
    return key.toUpperCase();
  }
  if (/^Numpad\d$/.test(code) && !/^\d$/.test(key)) {
    return Object.prototype.hasOwnProperty.call(schema.numlock_off, code) ? schema.numlock_off[code] : null;
  }
  if (!code && MODIFIER_KEYS[key]) {
    // An event without a position (some synthetic ones): the side is in event.location (2: the right one).
    return `${event.location === 2 ? "R" : "L"}${MODIFIER_KEYS[key]}`;
  }
  return Object.prototype.hasOwnProperty.call(schema.browser_codes, code) ? schema.browser_codes[code] : null;
}

const MODIFIER_KEYS = { Shift: "Shift", Control: "Ctrl", Alt: "Alt" };

/** Whether a key event is Shift, Ctrl or Alt: those are taken when let go, so that Shift+Tab can leave the field. */
function isModifier(event) {
  return MODIFIER_CODES.has(event.code) || (!event.code && Boolean(MODIFIER_KEYS[event.key]));
}

/** The runtime's name of a mouse button (MouseEvent.button 0..4), or null. */
export function mouseNameOf(event, schema) {
  const name = schema.mouse_buttons[String(event.button)];
  return name || null;
}

/** The right stick a steady mouse speed (cursor pixels a second) gives: gameinput.rs MouseLook::step. */
export function stickOf(speed, { sensitivity, deadzone, curve }, look) {
  const push = speed / (look.full_speed / sensitivity);
  if (!(push >= look.least_push)) {
    return 0;
  }
  return deadzone + (1 - deadzone) * Math.min(push, 1) ** curve;
}

/** Sensitivity on a logarithmic slider (position 0..1000 for 0.1..10), so that 0.5 to 2 has room. */
export function sensFromPos(position) {
  return Math.round(0.1 * 100 ** (position / SENS_STEPS) * 100) / 100;
}

export function posFromSens(value) {
  const v = Math.min(10, Math.max(0.1, Number(value) || 1));
  return Math.round((SENS_STEPS * Math.log(v / 0.1)) / Math.log(100));
}

export default {
  id: "controls",
  title: t("Controls"),
  icon: "gamepad",
  order: 30,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    const cleanups = [];
    let openDialog = null;
    // replaceChildren() writes null as the text "null": this skips null and false as ui.append does.
    const put = (target, ...children) => ui.append(ui.clear(target), ...children);

    const headActions = h("div", { class: "ctl-head-actions" });
    el.append(ui.pageHeader({
      title: t("Controls"),
      subtitle: t("Mouse, keyboard and gamepad in the D3D12 runtime. Everything is saved at once and takes effect from the next ")
        + t("game launch."),
      actions: headActions,
    }));
    const body = h("div", { class: "ctl-body" });
    el.append(body);

    async function start() {
      headActions.replaceChildren();
      body.replaceChildren(ui.skeleton({ height: "7rem" }), ui.skeleton({ lines: 8 }));
      let schema;
      let state;
      try {
        [schema, state] = await Promise.all([api.get("/api/controls/schema"), api.get("/api/controls/state")]);
      } catch (err) {
        if (ctx.signal.aborted) {
          return;
        }
        body.replaceChildren(ui.banner({
          kind: "bad", title: t("Control settings did not load"), text: err.message,
          actions: ui.button({ label: t("Retry"), icon: "refresh", onClick: start }),
        }));
        return;
      }
      if (!ctx.signal.aborted) {
        build(schema, state);
      }
    }

    function build(schema, initial) {
      let state = initial;
      let lastWrite = 0;
      const watchers = new Set();
      const keyInfo = new Map(schema.keys.map((k) => [k.name, k]));
      const groupOf = new Map();
      for (const group of schema.groups) {
        for (const name of group.keys) {
          groupOf.set(name, group.label);
        }
      }
      const categoryLabel = new Map(schema.categories.map((c) => [c.id, c.label]));
      const capText = (name) => (keyInfo.get(name) || {}).cap || name;
      const keyLabel = (name) => (keyInfo.get(name) || {}).label || name;
      const rowsOf = () => schema.layouts[state.layout] || [];
      const rowMap = () => new Map(rowsOf().map((r) => [r.key, r]));

      /** Runs fn(state) now and after each change of the state, until the page is left. */
      function watch(fn) {
        watchers.add(fn);
        fn(state);
      }

      function apply(next) {
        if (ctx.signal.aborted || !next) {
          return;
        }
        state = next;
        for (const fn of watchers) {
          try {
            fn(state);
          } catch (err) {
            ui.report(err);
          }
        }
      }

      async function post(path, payload) {
        lastWrite = Date.now();
        try {
          const next = await api.post(path, payload);
          if (!payload.dry_run) {
            apply(next);
          }
          return next;
        } finally {
          lastWrite = Date.now();
        }
      }

      const setOption = (name, value) => post("/api/controls/option", { name, value });

      // Another window of the launcher changed them.
      ctx.on("changed", async (data) => {
        if (!data || data.module !== "controls" || Date.now() - lastWrite < 2000) {
          return;
        }
        try {
          apply(await api.get("/api/controls/state"));
        } catch (err) {
          // The page keeps what it has; the shell shows a lost connection by itself.
        }
      });

      // ---------------------------------------------------------------- small pieces

      /** A key cap: the runtime's key with its Cyrillic letter under it where the Russian layout has one. */
      function cap(name, { big } = {}) {
        const info = keyInfo.get(name) || { cap: name, label: name };
        return h("span", { class: ["ctl-cap", big && "ctl-cap--big"], title: info.label },
          ui.kbd(info.cap),
          info.ru ? h("span", { class: "ctl-cap__ru", "aria-hidden": "true" }, info.ru) : null);
      }

      /** "Пешком: ...; в транспорте: ..." of a layout key in the layout in use. */
      function meaningsOf(name) {
        if (!name || name === "None") {
          return t("nothing");
        }
        const row = rowMap().get(name);
        const foot = row && row.foot ? row.foot.does : null;
        const vehicle = row && row.vehicle ? row.vehicle.does : null;
        if (!foot && !vehicle) {
          return t("nothing");
        }
        if (foot === vehicle) {
          return foot;
        }
        return t`on foot: ${foot || t("nothing")}; in vehicles: ${vehicle || t("nothing")}`;
      }

      function isDefaultBinding(row) {
        const keys = state.bindings[row.key] || [];
        return keys.length === 1 && keys[0] === row.key;
      }

      function movedCount(s) {
        return Object.entries(s.bindings).filter(([action, keys]) => !(keys.length === 1 && keys[0] === action))
          .length;
      }

      /** A control with the small "back to the default" button beside it. */
      function withReset(control, name, defaultText) {
        const reset = ui.iconButton({
          icon: "undo", size: "s", label: t`Restore default (${defaultText})`,
          onClick: () => post("/api/controls/reset", { what: "option", name }),
        });
        reset.classList.add("ctl-reset");
        watch((s) => reset.classList.toggle("is-hidden", s.options[name] === s.defaults[name]));
        const wrap = h("div", { class: "ctl-control" }, control, reset);
        wrap.control = control.control || control;
        return wrap;
      }

      function optionToggle(name) {
        const toggle = ui.toggle({
          checked: state.options[name], ariaLabel: schema.options[name].label,
          onChange: (on) => setOption(name, on),
        });
        watch((s) => toggle.setValue(s.options[name]));
        return toggle;
      }

      function optionSegmented(name, options, ariaLabel) {
        const seg = ui.segmented({
          options, value: state.options[name], ariaLabel, onChange: (value) => setOption(name, value),
        });
        watch((s) => seg.setValue(s.options[name]));
        return seg;
      }

      /** A slider whose value is not overwritten while the user holds it. */
      function optionSlider(name, { min, max, step, format, toValue = (v) => v, fromValue = (v) => v, onInput }) {
        const slider = ui.slider({
          min, max, step, value: fromValue(state.options[name]), format, ariaLabel: schema.options[name].label,
          onInput, onChange: (v) => setOption(name, toValue(v)),
        });
        watch((s) => {
          if (document.activeElement !== slider.control || Date.now() - lastWrite > 1500) {
            slider.setValue(fromValue(s.options[name]));
          }
        });
        return slider;
      }

      // ---------------------------------------------------------------- the head of the page

      const changedBadge = h("span", { class: "ctl-changed" });
      watch((s) => {
        const n = s.changed.length + movedCount(s);
        changedBadge.replaceChildren(n
          ? ui.badge(t`Changed: ${fmt.int(n)}`, "accent")
          : ui.badge(t("All defaults")));
      });
      headActions.append(changedBadge, ui.button({
        label: t("Reset all"), icon: "undo", kind: "ghost",
        onClick: async () => {
          const sure = await ctx.confirm({
            title: t("Reset all controls?"),
            text: t("Mouse, layout, remapped keys, button prompts and gamepad will go back to the runtime's ")
              + t("defaults. The game gets them on its next launch."),
            danger: true, confirmLabel: t("Reset"),
          });
          if (sure) {
            await post("/api/controls/reset", { what: "all", confirm: true });
            ctx.toast(t("Controls reset to defaults"), "ok");
          }
        },
      }));

      // ---------------------------------------------------------------- what the game gets

      const runSlot = h("div");
      let running = Boolean((ctx.state() || {}).runner && ctx.state().runner.running);
      function paintRun() {
        put(runSlot, running ? ui.banner({
          kind: "warn", title: t("Game running"),
          text: t("It reads these settings only at launch: changes take effect after the game restarts."),
        }) : null);
      }
      paintRun();
      ctx.on("run", (data) => {
        running = Boolean(data && data.running);
        paintRun();
      });
      ctx.on("state", (s) => {
        if (s && s.runner && typeof s.runner.running === "boolean") {
          running = s.runner.running;
          paintRun();
        }
      });

      const wiredSlot = h("div", { class: "ctl-wired" });
      const wordsSlot = h("div");
      const summary = ui.card({
        title: t("What the game gets at launch"), icon: "terminal",
        subtitle: t("Runtime variables that differ from its defaults"),
      }, wiredSlot, wordsSlot);
      watch((s) => {
        wordsSlot.replaceChildren(s.more_text.length
          ? h("ul", { class: "ctl-words", "aria-label": t("Launch variables") },
            s.more_text.map((word) => h("li", { class: "mono selectable" }, word)))
          : h("p", { class: "muted" }, t("Everything is at the runtime defaults: nothing needs to be passed to the game.")));
        const w = s.wired;
        let note = null;
        if (w && w.known && w.ok && s.more_text.length) {
          note = { tone: "ok", icon: "check-circle", text: t("The launch command passes these settings to the game (-MoreText).") };
        } else if (w && w.known && !w.ok) {
          note = { tone: "warn", icon: "alert",
            text: t`${w.reason} Missing: ${fmt.list(w.missing)}.` };
        } else if (w && !w.known) {
          note = { tone: null, icon: "info", text: t`The launch command cannot be checked now: ${w.reason}` };
        }
        put(wiredSlot, note ? h("p", { class: "ctl-note", "data-tone": note.tone },
          ui.icon(note.icon), h("span", {}, note.text)) : null);
      });

      // ---------------------------------------------------------------- tabs

      const route = ctx.route();
      const tabsEl = ui.tabs({
        ariaLabel: t("Control sections"),
        value: TAB_IDS.includes(route[0]) ? route[0] : "mouse",
        onChange: (id) => {
          ctx.setRoute([id]);
          onTab(id);
        },
        items: [
          { id: "mouse", label: t("Mouse"), icon: "mouse", render: (panel) => mouseTab(panel) },
          { id: "foot", label: t("Keyboard: on foot"), icon: "walk", render: (panel) => keyboardTab(panel, "foot") },
          { id: "vehicle", label: t("Keyboard: vehicles"), icon: "car",
            render: (panel) => keyboardTab(panel, "vehicle") },
          { id: "gamepad", label: t("Gamepad"), icon: "gamepad", render: (panel) => gamepadTab(panel) },
          { id: "prompts", label: t("Button prompts"), icon: "eye", render: (panel) => promptsTab(panel) },
        ],
      });
      ctx.on("route", (data) => {
        const id = data && data.rest && data.rest[0];
        if (TAB_IDS.includes(id) && tabsEl.getValue() !== id) {
          tabsEl.select(id);
          onTab(id);
        }
      });
      const tabHooks = new Map();
      function onTab(id) {
        const hook = tabHooks.get(id);
        if (hook) {
          hook();
        }
      }

      body.replaceChildren(runSlot, summary, tabsEl);

      // ---------------------------------------------------------------- the mouse

      function mouseTab(panel) {
        const look = schema.mouse_look;
        const live = { ...pickMouse(state.options) };

        const lookToggle = optionToggle("mouse_look");
        const lookField = ui.field({
          label: t("Mouse look"),
          hint: t("A left click in the game window captures the mouse (that click does not shoot), Esc releases it. ")
            + t("Off: the mouse does not turn the camera (I, J, K, L and the gamepad remain), and its buttons work ")
            + t("whenever the game window has focus."),
          control: withReset(lookToggle, "mouse_look", t("on")),
        });

        const sensSlider = optionSlider("mouse_sensitivity", {
          min: 0, max: SENS_STEPS, step: 1, format: (p) => fmt.num(sensFromPos(p), 2),
          toValue: sensFromPos, fromValue: posFromSens,
          onInput: (p) => {
            live.sensitivity = sensFromPos(p);
            paintCurve();
            paintSensHint(live.sensitivity);
          },
        });
        const sensField = ui.field({
          label: t("Sensitivity"), control: withReset(sensSlider, "mouse_sensitivity", "1"),
        });
        function paintSensHint(sens) {
          sensField.setHint(t`The stick is fully deflected at ${fmt.int(look.full_speed / sens)} cursor pixels `
            + t("per second. Default 1."));
        }

        const invertField = ui.field({
          label: t("Invert vertical"), hint: t("Mouse away from you — camera down."),
          control: withReset(optionToggle("mouse_invert_y"), "mouse_invert_y", t("off")),
        });

        const curveSlider = optionSlider("mouse_curve", {
          min: 0.2, max: 2, step: 0.05, format: (v) => fmt.num(v, 2),
          onInput: (v) => {
            live.curve = v;
            paintCurve();
          },
        });
        const curveField = ui.field({
          label: t("Response curve"),
          hint: t("Below 1 — slow movements turn more; above 1 — more precise at low speeds. ")
            + t("Default 0.6."),
          control: withReset(curveSlider, "mouse_curve", "0,6"),
        });

        const deadSlider = optionSlider("mouse_deadzone", {
          min: 0, max: 0.9, step: 0.01, format: (v) => fmt.num(v, 2),
          onInput: (v) => {
            live.deadzone = v;
            paintCurve();
          },
        });
        const deadField = ui.field({
          label: t("Initial stick deflection"),
          hint: t("The smallest mouse movement immediately gives the stick this deflection, to get past the game's own dead zone. ")
            + t("Default 0.24."),
          badges: [ui.badge(t("not measured"), "warn")],
          control: withReset(deadSlider, "mouse_deadzone", "0,24"),
        });

        const settingsCard = ui.card({ title: t("Mouse look"), icon: "mouse",
          subtitle: t("Mouse movement becomes the right stick: the game itself does not read the mouse") },
        lookField, sensField, invertField, curveField, deadField);

        const chart = ui.chart({
          height: "14rem", unit: "", yMin: 0, yMax: 1, xMin: 0, label: t("Mouse response"),
          formatX: (v) => fmt.int(v), formatY: (v) => fmt.share(v), series: [],
        });
        cleanups.push(() => chart.destroy());
        const facts = h("div");
        function paintCurve() {
          const defaults = { sensitivity: state.defaults.mouse_sensitivity, curve: state.defaults.mouse_curve,
            deadzone: state.defaults.mouse_deadzone };
          const full = look.full_speed / live.sensitivity;
          const xMax = Math.max(full, look.full_speed) * 1.25;
          const points = (tune) => {
            const out = [];
            const threshold = look.least_push * (look.full_speed / tune.sensitivity);
            for (let i = 0; i <= 200; i += 1) {
              const x = (xMax * i) / 200;
              out.push([x, stickOf(x, tune, look)]);
              if (x < threshold && (xMax * (i + 1)) / 200 >= threshold) {
                out.push([threshold, stickOf(threshold, tune, look)]);
              }
            }
            return out;
          };
          chart.update({
            xMax,
            series: [
              { name: t("Now"), color: "accent", points: points(live) },
              { name: t("Default"), color: "text-3", fill: false, width: 1.5, points: points(defaults) },
            ],
          });
          facts.replaceChildren(ui.kv([
            [t("Stick fully deflected"), t`from ${fmt.int(full)} px/s`],
            [t("Stick at rest"), t`slower than ${fmt.num(look.least_push * full, 1)} px/s`],
            [t("Smallest movement"), fmt.share(live.deadzone)],
          ]));
        }
        // (After the chart exists: the watcher runs at once.)
        watch((s) => {
          Object.assign(live, pickMouse(s.options));
          paintSensHint(live.sensitivity);
          const off = !s.options.mouse_look;
          for (const [field, slider] of [[sensField, sensSlider], [curveField, curveSlider], [deadField, deadSlider]]) {
            slider.setDisabled(off);
            field.setDisabled(off);
          }
          sensField.setNote(off ? { text: t("Only applies with mouse look."), tone: null, icon: "info" } : null);
          paintCurve();
        });
        const curveCard = ui.card({ title: t("Response"), icon: "activity",
          subtitle: t("Cursor speed over the last 40 ms → right stick deflection, by the runtime's formula") },
        chart, facts,
        h("p", { class: "ctl-small" }, t("The runtime counts cursor movement, so the Windows pointer speed and ")
          + t("\"Enhance pointer precision\" also matter. The sliders change the curve at once; it reaches the game ")
          + t("on its next launch.")));

        panel.append(ui.grid({ min: "26rem" }, settingsCard, curveCard));
      }

      function pickMouse(options) {
        return { sensitivity: options.mouse_sensitivity, curve: options.mouse_curve, deadzone: options.mouse_deadzone };
      }

      // ---------------------------------------------------------------- the keyboard (one tab for each context)

      function keyboardTab(panel, context) {
        const other = context === "foot" ? "vehicle" : "foot";
        panel.append(ui.banner({
          kind: "info", title: t("One key — two actions"),
          text: t("A key has one meaning on foot and another in vehicles (W — walk and throttle). When you remap a key, you ")
            + t("move both: the second is visible in the next tab. Takes effect from the next launch; remapping is ")
            + t`understood by runtime builds from ${fmt.day(`${schema.remap_since}T12:00:00`)}. On-screen prompts `
            + t("show the default keys: the game does not know about the remapping. The gamepad does not change this, and Alt+Tab, ")
            + t("Alt+Enter, Alt+Space and Alt+Esc remain Windows shortcuts."),
        }));

        panel.append(context === "foot" ? layoutCard() : switchCard());

        let query = "";
        const search = ui.input({
          placeholder: t("Find an action or key"), icon: "search", ariaLabel: t("Search actions and keys"),
          onInput: (text) => {
            query = text.trim().toLowerCase();
            paint();
          },
        });
        search.classList.add("ctl-search");
        const resetAll = ui.button({
          label: t("Restore all keys"), icon: "undo", kind: "ghost", size: "s",
          onClick: async () => {
            const sure = await ctx.confirm({
              title: t("Put all keys back?"),
              text: t("The remap list will be cleared: every key will again do what it does in the default ")
                + t("layout. The mouse and other settings will not change."),
              danger: true, confirmLabel: t("Restore"),
            });
            if (sure) {
              await post("/api/controls/reset", { what: "keys", confirm: true });
              ctx.toast(t("All keys are in place"), "ok");
            }
          },
        });
        const groupsHost = h("div", { class: "ctl-groups" });
        panel.append(ui.card({
          title: context === "foot" ? t("On-foot keys") : t("Vehicle keys"), icon: CONTEXT_ICON[context],
          subtitle: t("Left — what the key does here, below it — in the second table"),
          actions: [search, resetAll],
        }, groupsHost));
        panel.append(remapCard());

        function matches(row) {
          if (!query) {
            return true;
          }
          const keys = state.bindings[row.key] || [];
          const words = [row[context].does, row[other] ? row[other].does : "", row[context].button, row.key,
            keyLabel(row.key), ...keys.map(keyLabel), ...keys.map(capText),
            ...keys.map((k) => (keyInfo.get(k) || {}).ru || "")];
          return words.some((word) => String(word).toLowerCase().includes(query));
        }

        const columns = [
          { key: "does", label: t("Action"), render: (row) => actionCell(row, context, other) },
          { key: "keys", label: t("Key"), width: "8.5rem", render: (row) => keysCell(row) },
          { key: "pad", label: t("Gamepad"), width: "8rem", render: (row) => padCell(row, context) },
          { key: "act", label: "", align: "right", nowrap: true, width: "1%", render: (row) => rowActions(row, context) },
        ];

        function paint() {
          const focused = document.activeElement && document.activeElement.dataset
            ? document.activeElement.dataset.ctlFocus : null;
          const rows = rowsOf().filter((row) => row[context] && matches(row));
          const groups = new Map();
          for (const row of rows) {
            const cat = row[context].category;
            if (!groups.has(cat)) {
              groups.set(cat, []);
            }
            groups.get(cat).push(row);
          }
          const parts = [];
          for (const { id } of schema.categories) {
            const list = groups.get(id);
            if (!list) {
              continue;
            }
            parts.push(h("div", { class: "ctl-group" },
              h("h4", { class: "ctl-group__title" }, categoryLabel.get(id)),
              ui.table({ columns, rows: list, dense: true, caption: categoryLabel.get(id) })));
          }
          groupsHost.replaceChildren(...(parts.length ? parts : [ui.emptyState({
            compact: true, icon: "search", title: t("Nothing found"),
            text: t("Try another word or key name."),
          })]));
          if (focused) {
            const again = groupsHost.querySelector(`[data-ctl-focus="${CSS.escape(focused)}"]`);
            if (again) {
              again.focus();
            }
          }
        }
        watch(paint);
      }

      function actionCell(row, context, other) {
        return h("div", { class: "ctl-act" },
          h("div", { class: "ctl-act__name" }, row[context].does),
          h("div", { class: "ctl-act__other" }, ui.icon(CONTEXT_ICON[other]),
            h("span", {}, `${CONTEXT_WORD[other]}: ${row[other] ? row[other].does : t("nothing")}`)),
          row.note ? h("div", { class: "ctl-act__note" }, row.note) : null);
      }

      function keysCell(row) {
        const keys = state.bindings[row.key] || [];
        const moved = !isDefaultBinding(row);
        return h("div", { class: ["ctl-keys", moved && "is-changed"] },
          h("div", { class: "ctl-keys__caps" }, keys.length ? keys.map((k) => cap(k)) : ui.badge(t("no key"), "warn")),
          moved ? h("div", { class: "ctl-keys__default" }, t`default: ${capText(row.key)}`) : null);
      }

      function padCell(row, context) {
        const same = row[context].same_as || [];
        return h("div", { class: "ctl-padcell" },
          h("span", { class: "ctl-padcell__button" }, row[context].button),
          same.length ? h("span", { class: "ctl-padcell__same" }, t`same as ${same.map(capText).join(", ")}`)
            : null);
      }

      function rowActions(row, context) {
        const does = row[context].does;
        const rebind = ui.button({
          label: t("Remap"), icon: "edit", size: "s",
          onClick: () => rebindFlow(row, context, { also: false }),
        });
        rebind.dataset.ctlFocus = `rebind-${row.key}`;
        rebind.setAttribute("aria-label", t`Remap: ${does}`);
        const add = ui.iconButton({
          icon: "plus", size: "s", label: t`One more key for the action "${does}"`,
          onClick: () => rebindFlow(row, context, { also: true }),
        });
        add.dataset.ctlFocus = `add-${row.key}`;
        const back = ui.iconButton({
          icon: "undo", size: "s", label: t`Restore default key (${capText(row.key)})`,
          disabled: isDefaultBinding(row),
          onClick: async () => {
            const next = await post("/api/controls/reset", { what: "action", action: row.key });
            const changes = (next.result && next.result.changes) || [];
            ctx.toast(changes.length > 2
              ? t`Key ${capText(row.key)} is back; ${fmt.count(changes.length - 1, ...pl("key|keys"))} came back with it`
              : t`Key ${capText(row.key)} is back in place`, "ok");
          },
        });
        back.dataset.ctlFocus = `back-${row.key}`;
        return h("div", { class: "table__actions" }, rebind, add, back);
      }

      function layoutCard() {
        const seg = optionSegmented("kbm_layout", [
          { value: "gta", label: t("Like GTA V"), title: t("Two tables: on foot and in vehicles") },
          { value: "classic", label: t("Classic"), title: t("One table for everything, as in earlier builds") },
        ], t("Keyboard layout"));
        const field = ui.field({
          label: t("Layout"),
          hint: t("\"Like GTA V\": two tables, on foot and in vehicles; the runtime itself knows where the player is. ")
            + t("\"Classic\" is the runtime's earlier layout: one table for everything, W A S D and I J K L are the sticks, Z and V are the ")
            + t("triggers, Q and E are the bumpers."),
          control: withReset(seg, "kbm_layout", t("like GTA V")),
        });
        watch((s) => field.setNote(s.layout === "classic" && s.remap.pairs.length ? {
          tone: "warn", text: t("The remap list stays the same, but in the classic table the same keys mean ")
            + t("something else. Check the table below."),
        } : null));
        return ui.card({ title: t("Layout"), icon: "keyboard" }, field);
      }

      function switchCard() {
        const seg = optionSegmented("kbm_drive", [
          { value: "auto", label: t("Auto") }, { value: "on", label: t("Always") }, { value: "off", label: t("Never") },
        ], t("Vehicle table"));
        const driveField = ui.field({
          label: t("When the keys are vehicle keys"),
          hint: t("\"Auto\": the runtime reads from the game whether the player is in a vehicle; if it cannot read it, ")
            + t("Caps Lock turns on the vehicle keys. \"Always\" and \"Never\" are for testing: the game is not read, ")
            + t("Caps Lock does not work."),
          control: withReset(seg, "kbm_drive", t("auto")),
        });
        const settle = optionSlider("kbm_settle_ms", {
          min: 0, max: 3000, step: 50, format: (v) => t`${fmt.int(v)} ms`,
        });
        const settleField = ui.field({
          label: t("Pause when the table changes"),
          hint: t("How long after getting in or out the keys that change meaning stay silent (W, S, mouse buttons, Shift, ")
            + t("Ctrl, Q, E, X, H): a held shot will not become throttle. A held key waits in any case until ")
            + t("it is released and pressed again. Default 400 ms."),
          control: withReset(settle, "kbm_settle_ms", t("400 ms")),
        });
        watch((s) => {
          const classic = s.layout === "classic";
          seg.setDisabled(classic);
          settle.setDisabled(classic);
          driveField.setDisabled(classic);
          settleField.setDisabled(classic);
          driveField.setNote(classic ? { text: t("In the classic layout there is one table: no effect."), icon: "info" }
            : null);
        });
        return ui.card({ title: t("Switching between tables"), icon: "swap" }, driveField, settleField);
      }

      function remapCard() {
        const textEl = h("code", { class: "ctl-remap__text mono selectable" });
        const flags = h("div", { class: "ctl-flags" });
        const notes = h("div", { class: "ctl-notes" });
        const table = ui.table({
          dense: true, caption: t("Remap pairs"),
          columns: [
            { key: "from", label: t("Pressed key"), render: (p) => cap(p.from) },
            { key: "to", label: t("Counts as"), render: (p) => (p.to === "None" ? ui.badge(t("nothing")) : cap(p.to)) },
            { key: "means", label: t("What it does"), render: (p) => h("span", { class: "muted" }, meaningsOf(p.to)) },
            { key: "x", label: "", align: "right", width: "1%", render: (p) => ui.iconButton({
              icon: "x", size: "s", label: t`Remove pair ${p.from}:${p.to}`, onClick: () => removePair(p),
            }) },
          ],
          rows: [],
          empty: ui.emptyState({ compact: true, icon: "keyboard", title: t("All keys are in place"),
            text: t("Remap an action in the table above — the pairs that go to the runtime will appear here.") }),
        });
        const copy = ui.iconButton({
          icon: "copy", label: t("Copy list"),
          onClick: async () => {
            try {
              await navigator.clipboard.writeText(state.remap.text);
              ctx.toast(t("List copied"), "ok");
            } catch (err) {
              ctx.toast(t`Could not copy: ${err.message || err}`, "bad");
            }
          },
        });
        const paste = ui.input({
          placeholder: t("For example: X:Space,Space:None"), mono: true, block: true, maxLength: 4000,
          ariaLabel: t("Remap list as text"), onEnter: (text) => applyText(text).catch(ui.report),
        });
        const pasteButton = ui.button({ label: t("Check and apply"), icon: "check",
          onClick: () => applyText(paste.getValue()) });
        watch((s) => {
          textEl.textContent = s.remap.text || t("empty");
          textEl.classList.toggle("is-empty", !s.remap.text);
          copy.setDisabled(!s.remap.text);
          table.setRows(s.remap.pairs);
          const chips = [];
          for (const [a, b] of s.remap.swaps) {
            chips.push(ui.chip({ label: `${capText(a)} ⇄ ${capText(b)}`, icon: "swap", tone: "info",
              title: t`${keyLabel(a)} and ${keyLabel(b)} swapped places` }));
          }
          for (const item of s.remap.shared) {
            chips.push(ui.chip({ label: `${item.keys.map(capText).join(t(" and "))}: ${meaningsOf(item.action)}`,
              icon: "layers", tone: "warn", title: t("Several keys do the same thing: that is allowed, just keep it in mind") }));
          }
          flags.replaceChildren(...chips);
          flags.hidden = !chips.length;
          notes.replaceChildren(...s.remap.warnings.map((text) => h("p", { class: "ctl-note", "data-tone": "warn" },
            ui.icon("alert"), h("span", {}, text))));
        });
        return ui.card({
          title: t("Remap list"), icon: "list",
          subtitle: t("LEONIDA_KBM_REMAP — the remapping goes to the runtime in this form"),
          actions: copy,
        }, textEl, flags, notes, table, ui.field({
          label: t("Paste list"), stack: true,
          hint: t("Pairs \"key:as which\" separated by commas, None means \"nothing\". Replaces the whole current list; before ")
            + t("saving we will show what changes."),
          control: h("div", { class: "ctl-paste" }, paste, pasteButton),
        }));
      }

      function changeItems(result) {
        const items = result.changes.map((c) => t`${capText(c.key)}: was "${c.before_text}", becomes "${c.after_text}"`);
        for (const lost of result.lost) {
          items.push(t`Left without a key: ${lost.text}`);
        }
        return items;
      }

      async function removePair(pair) {
        const pairs = state.remap.pairs.filter((p) => p.from !== pair.from);
        const check = await post("/api/controls/remap", { pairs, dry_run: true });
        const sure = await ctx.confirm({
          title: t`Remove pair ${pair.from}:${pair.to}?`,
          text: t`${keyLabel(pair.from)} will be itself again.`,
          items: changeItems(check.result), confirmLabel: t("Remove"),
        });
        if (sure) {
          await post("/api/controls/remap", { pairs });
          ctx.toast(t("Pair removed"), "ok");
        }
      }

      async function applyText(text) {
        const check = await post("/api/controls/remap", { text: String(text || ""), dry_run: true });
        const items = changeItems(check.result);
        if (!items.length) {
          ctx.toast(t("This list changes nothing"), "info");
          return;
        }
        const sure = await ctx.confirm({
          title: t("Apply this list?"),
          text: check.result.warnings.length ? check.result.warnings.join("\n\n") : t("This is what will change:"),
          items, confirmLabel: t("Apply"),
        });
        if (sure) {
          await post("/api/controls/remap", { text: String(text || "") });
          ctx.toast(t("Remap list saved"), "ok");
        }
      }

      // ---------------------------------------------------------------- the rebinding dialog

      function rebindFlow(row, context, { also }) {
        const does = row[context].does;
        const current = () => state.bindings[row.key] || [];
        const dialog = ui.modal({
          title: also ? t`One more key: ${does}` : t`Remap: ${does}`,
          icon: "keyboard", size: "l", body: [], class: "page-controls-dialog",
        });
        openDialog = dialog;
        const footer = h("div", { class: "modal__footer" });
        dialog.el.append(footer);
        let detach = () => {};

        // Side buttons of the mouse go back and forward in a browser: not while the dialog is open.
        const guard = (event) => {
          if (event.button === 3 || event.button === 4) {
            event.preventDefault();
          }
        };
        window.addEventListener("mouseup", guard, true);
        window.addEventListener("mousedown", guard, true);
        window.addEventListener("auxclick", guard, true);

        const both = h("p", { class: "ctl-both" },
          h("span", {}, `${CONTEXT_WORD.foot}: `), h("strong", {}, row.foot ? row.foot.does : t("nothing")),
          h("span", {}, `; ${CONTEXT_WORD.vehicle.toLowerCase()}: `),
          h("strong", {}, row.vehicle ? row.vehicle.does : t("nothing")), h("span", {}, "."));

        function captureStage(message) {
          detach();
          const keys = current();
          const status = h("p", { class: "ctl-capture__msg", role: "status", "aria-live": "polite" }, message || "");
          const pad = h("div", {
            class: "ctl-capture__pad", tabindex: "0", role: "button",
            "aria-label": t("Press a key or mouse button; Esc cancels, Shift+Tab goes to the key list"),
          },
          h("div", { class: "ctl-capture__icons", "aria-hidden": "true" }, ui.icon("keyboard"), ui.icon("mouse")),
          h("div", { class: "ctl-capture__big" }, t("Press a key")),
          h("div", { class: "ctl-capture__small" },
            t("or click here with the mouse button you want · Esc cancels · Shift+Tab goes to the list")));
          let pending = null;
          const onKeyDown = (event) => {
            if (event.code === "Escape" || event.key === "Escape") {
              event.preventDefault();
              dialog.close(undefined);
              return;
            }
            if (event.code === "Tab" && event.shiftKey) {
              pending = null;
              return;
            }
            event.preventDefault();
            event.stopPropagation();
            if (event.repeat) {
              return;
            }
            if (isModifier(event)) {
              pending = keyNameOf(event, schema);
              return;
            }
            pending = null;
            const name = keyNameOf(event, schema);
            if (name) {
              choose(name);
            } else {
              status.textContent = t`The runtime does not distinguish this key (${event.code || event.key || t("unnamed")}). `
                + t("Choose another one or pick from the list.");
            }
          };
          const onKeyUp = (event) => {
            event.preventDefault();
            if (pending && keyNameOf(event, schema) === pending) {
              const name = pending;
              pending = null;
              choose(name);
            }
          };
          const onMouseDown = (event) => {
            event.preventDefault();
            pad.focus();
            const name = mouseNameOf(event, schema);
            if (name) {
              choose(name);
            }
          };
          const stop = (event) => event.preventDefault();
          pad.addEventListener("keydown", onKeyDown);
          pad.addEventListener("keyup", onKeyUp);
          pad.addEventListener("mousedown", onMouseDown);
          pad.addEventListener("contextmenu", stop);
          pad.addEventListener("auxclick", stop);
          detach = () => {
            pad.removeEventListener("keydown", onKeyDown);
            pad.removeEventListener("keyup", onKeyUp);
            pad.removeEventListener("mousedown", onMouseDown);
          };

          const list = ui.select({
            placeholder: t("Choose a key"), block: true, ariaLabel: t("Key from the list"),
            options: schema.keys.map((k) => ({
              value: k.name,
              label: k.ru ? `${k.cap} (${k.ru})` : (k.cap === k.label ? k.label : `${k.cap} — ${k.label}`),
              hint: groupOf.get(k.name),
            })),
            onChange: (name) => choose(name),
          });

          dialog.body.replaceChildren(
            h("div", { class: "ctl-now" }, h("span", { class: "muted" }, also ? t("Now on the keys:") : t("Now:")),
              keys.length ? keys.map((k) => cap(k)) : ui.badge(t("no key"), "warn")),
            both, pad, status,
            ui.field({ label: t("Or choose from the list"), hint: t("For Esc, F11 and keys that Windows intercepts."),
              control: list, stack: true }));
          put(footer,
            also || !keys.length ? null : ui.button({
              label: t("Leave without a key"), icon: "x", kind: "danger",
              onClick: () => previewStage(null),
            }),
            h("span", { class: "grow" }),
            ui.button({ label: t("Cancel", 1), kind: "ghost", onClick: () => dialog.close(undefined) }));
          requestAnimationFrame(() => pad.focus());
        }

        async function choose(name) {
          await previewStage(name);
        }

        async function previewStage(name) {
          detach();
          detach = () => {};
          dialog.body.replaceChildren(ui.spinner({ label: t("Working out what changes…") }));
          footer.replaceChildren();
          const payload = name === null
            ? { action: row.key, dry_run: true }
            : { action: row.key, context, key: name, also, dry_run: true };
          let check;
          try {
            check = await post(name === null ? "/api/controls/unbind" : "/api/controls/bind", payload);
          } catch (err) {
            captureStage(err.message);
            return;
          }
          const result = check.result;
          const parts = [];
          parts.push(h("div", { class: "ctl-chosen" },
            name === null ? ui.badge(t("no key", 1), "warn") : cap(name, { big: true }),
            ui.icon("arrow-right"), h("span", { class: "ctl-chosen__does" }, does)));
          if (!result.changes.length) {
            parts.push(ui.banner({ kind: "info", title: t("Nothing changes"),
              text: t("This key already does this action.") }));
          } else {
            parts.push(h("p", { class: "muted" }, result.changes.length > 1
              ? t("This is what changes (a remap is a key table, so the neighbouring one changes too):")
              : t("This is what changes:")));
            parts.push(h("ul", { class: "ctl-changes" }, result.changes.map((c) => h("li", { class: "ctl-change" },
              cap(c.key),
              h("div", {},
                h("div", { class: "ctl-change__was" }, t`was: ${c.before_text}`),
                h("div", { class: "ctl-change__now" }, t`becomes: ${c.after_text}`))))));
          }
          for (const lost of result.lost) {
            parts.push(ui.banner({ kind: "warn", title: t("Will be left without a key"), text: lost.text }));
          }
          if (result.warnings.length) {
            parts.push(h("div", { class: "ctl-notes" }, result.warnings.map((text) => h("p", {
              class: "ctl-note", "data-tone": "warn" }, ui.icon("alert"), h("span", {}, text)))));
          }
          dialog.body.replaceChildren(...parts);
          const save = ui.button({
            label: t("Save"), icon: "check", kind: "primary", disabled: !result.changes.length,
            onClick: async () => {
              const final = { ...payload };
              delete final.dry_run;
              await post(name === null ? "/api/controls/unbind" : "/api/controls/bind", final);
              ctx.toast(name === null ? t`"${does}" now has no key` : `«${does}» — ${capText(name)}`, "ok");
              dialog.close(true);
            },
          });
          footer.replaceChildren(
            ui.button({ label: t("Another key"), icon: "arrow-left", kind: "ghost", onClick: () => captureStage() }),
            h("span", { class: "grow" }),
            ui.button({ label: t("Cancel", 1), kind: "ghost", onClick: () => dialog.close(undefined) }),
            save);
          requestAnimationFrame(() => save.focus());
        }

        captureStage();
        dialog.open().then(() => {
          detach();
          window.removeEventListener("mouseup", guard, true);
          window.removeEventListener("mousedown", guard, true);
          window.removeEventListener("auxclick", guard, true);
          if (openDialog === dialog) {
            openDialog = null;
          }
          const back = el.querySelector(`[data-ctl-focus="${also ? "add" : "rebind"}-${CSS.escape(row.key)}"]`);
          if (back && (!document.activeElement || document.activeElement === document.body)) {
            back.focus();
          }
        });
      }

      // ---------------------------------------------------------------- gamepads

      function gamepadTab(panel) {
        const slots = h("div", { class: "ctl-slots" }, ui.skeleton({ lines: 2 }));
        const checked = h("p", { class: "ctl-small" });
        const sony = h("p", { class: "ctl-note" }, ui.icon("info"), h("span", {}));
        let busy = false;
        async function scan() {
          if (busy) {
            return;
          }
          busy = true;
          try {
            const d = await api.get("/api/controls/devices");
            if (ctx.signal.aborted) {
              return;
            }
            sony.lastChild.textContent = d.sony;
            if (!d.available) {
              slots.replaceChildren(ui.emptyState({ compact: true, icon: "gamepad", title: t("XInput is not available"),
                text: d.reason }));
            } else {
              slots.replaceChildren(...d.slots.map((s) => h("div", {
                class: "ctl-slot", "data-on": s.connected ? "" : null },
              h("div", { class: "ctl-slot__head" }, ui.icon("gamepad"), h("span", { class: "ctl-slot__name" },
                t`Slot ${s.slot}`)),
              s.connected ? ui.badge(t("connected"), "ok") : ui.badge(t("empty")))));
            }
            checked.textContent = t`Checked at ${fmt.time(d.checked)}. While the tab is open, it is checked every 2 s.`;
          } catch (err) {
            slots.replaceChildren(ui.banner({ kind: "bad", title: t("Could not poll XInput"), text: err.message }));
          } finally {
            busy = false;
          }
        }
        tabHooks.set("gamepad", scan);
        ctx.every(2000, () => {
          if (tabsEl.getValue() === "gamepad" && !document.hidden) {
            scan();
          }
        });
        scan();

        const found = ui.card({
          title: t("Connected gamepads"), icon: "gamepad",
          subtitle: t("XInput, slots 1–4: Xbox gamepads and anything that presents itself as one"),
          actions: ui.iconButton({ icon: "refresh", label: t("Check again"), onClick: scan }),
        }, slots, sony, checked);

        const onePad = ui.field({
          label: t("All devices — one player"),
          hint: t("The keyboard and all gamepads control one player, and the runtime itself knows which device is in your hands. ")
            + t("Off: each gamepad is a separate device, and the keyboard works only while there are no gamepads."),
          control: withReset(optionToggle("one_pad"), "one_pad", t("on")),
        });
        const how = ui.card({ title: t("Gamepad in game"), icon: "sliders",
          subtitle: t("Xbox, DualSense and DualShock 4 work without setup") },
        onePad,
        ui.field({ label: t("Gamepad button remapping"),
          control: ui.unavailable(t("the runtime passes gamepad buttons to the game as they are; only keyboard and mouse ")
            + t("keys are remapped")) }),
        ui.field({ label: t("Vibration"),
          control: ui.unavailable(t("the runtime has no vibration switch: the game's commands go to the gamepad as they are")) }),
        ui.field({ label: t("On-screen button icons"),
          hint: t("The icon set — Xbox, PlayStation or keyboard — is chosen in the next tab."),
          control: ui.button({ label: t("Button prompts"), iconRight: "arrow-right", kind: "ghost", size: "s",
            onClick: () => {
              tabsEl.select("prompts");
              ctx.setRoute(["prompts"]);
            } }) }));

        const padRows = Object.entries(schema.pad).map(([id, p]) => ({ id, ...p }));
        const padTable = ui.card({
          title: t("Gamepad buttons in game"), icon: "list",
          subtitle: t("From a project member's notes on the Xbox layout; not measured in this build"),
        }, ui.table({
          dense: true, caption: t("Gamepad buttons"),
          columns: [
            { key: "button", label: t("Button"), nowrap: true, render: (r) => h("span", { class: "ctl-padcell__button" },
              r.button) },
            { key: "foot", label: t("On foot") },
            { key: "vehicle", label: t("In vehicles") },
          ],
          rows: padRows,
        }));

        panel.append(ui.grid({ min: "26rem" }, found, how), padTable);
      }

      // ---------------------------------------------------------------- button prompts

      function promptsTab(panel) {
        const family = optionSegmented("prompts", [
          { value: "auto", label: t("By device") }, { value: "keyboard", label: t("Keyboard") },
          { value: "xbox", label: "Xbox" }, { value: "playstation", label: "PlayStation" },
        ], t("Prompt set"));
        const familyField = ui.field({
          label: t("Which icons to show"),
          hint: t("\"By device\": prompts follow what you play with — keyboard and mouse, an Xbox gamepad ")
            + t("or a Sony one. The other options fix one set."),
          control: withReset(family, "prompts", t("by device")),
          stack: true,
        });
        const liveToggle = optionToggle("prompts_live");
        const liveField = ui.field({
          label: t("Switch icons on the fly"),
          badges: [ui.badge(t("experimental"), "warn")],
          hint: t("Without this the game picks the set once, about 3 s after start, by the device in your hands. ")
            + t("With it, the PlayStation and keyboard sets switch when you change devices during play. In game ")
            + t("it was checked that the runtime records the switch, but a visible icon change is not yet confirmed."),
          control: withReset(liveToggle, "prompts_live", t("on")),
        });
        watch((s) => {
          const forced = s.options.prompts !== "auto";
          liveToggle.setDisabled(forced);
          liveField.setDisabled(forced);
          liveField.setNote(forced ? { text: t("Only applies when \"By device\" is selected."), icon: "info" }
            : null);
        });
        const choose = ui.card({ title: t("Icon set"), icon: "eye" }, familyField, liveField,
          h("p", { class: "ctl-note" }, ui.icon("info"), h("span", {}, t("Icons do not know about remapped keys: ")
            + t("the game shows the keys of the default layout."))));

        const files = h("div", {}, ui.skeleton({ lines: 3 }));
        async function look() {
          try {
            const d = await api.get("/api/controls/glyphs");
            if (ctx.signal.aborted) {
              return;
            }
            const built = d.builds.filter((b) => b.exe);
            if (!built.length) {
              files.replaceChildren(ui.emptyState({ compact: true, icon: "package", title: t("The runtime is not built yet"),
                text: t("Icons are looked for next to leonida.exe, and it is not in any build yet.") }));
              return;
            }
            files.replaceChildren(...built.map((b) => h("div", { class: "ctl-build" },
              h("h4", { class: "ctl-group__title" }, t`Build ${b.build}`),
              ui.table({
                dense: true, caption: t`Icon files of build ${b.build}`,
                columns: [
                  { key: "title", label: t("Set") },
                  { key: "found", label: t("File"), render: (m) => (m.found
                    ? h("span", { class: "mono selectable ctl-path", title: m.found }, fmt.path(m.found, 70))
                    : ui.badge(t("not built", 1), "warn")) },
                ],
                rows: b.movies,
              }))));
          } catch (err) {
            files.replaceChildren(ui.banner({ kind: "bad", title: t("Could not check the icon files"),
              text: err.message }));
          }
        }
        look();
        const filesCard = ui.card({
          title: t("Icon files"), icon: "file",
          subtitle: t("The game has its own icons only for Xbox; the other sets are built on this PC"),
          actions: ui.iconButton({ icon: "refresh", label: t("Check again"), onClick: look }),
        }, files, h("p", { class: "ctl-small" }, t("The runtime looks for them next to leonida.exe and in the six folders above. Without ")
          + t("the file of the chosen set the game shows its own Xbox icons.")));

        panel.append(ui.grid({ min: "26rem" }, choose, filesCard));
      }
    }

    start();
    return () => {
      for (const fn of cleanups) {
        try {
          fn();
        } catch (err) {
          // a chart that is gone already
        }
      }
      if (openDialog) {
        openDialog.close(undefined);
      }
    };
  },
};
