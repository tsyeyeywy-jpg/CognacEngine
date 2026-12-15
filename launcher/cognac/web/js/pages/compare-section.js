// Cognac Launcher — the "Compare A/B" section of the Tools page (backend/compare.py).
// Two runtimes, or two profiles of one runtime, judged by the figures of the sessions played with them, not by feeling.
// The page prepares two named starts with the same settings, says how to play them, starts them one by one through the
// launcher's usual start, and shows what the saved sessions measured: every figure with the session it comes from, a
// verdict only when each side has enough sessions, and no comparison at all when their picture settings differ.
// GET /api/maintenance/compare[?id=]; POST compare/new, start, skip, restore.

import { t, pl } from "../i18n.js";

const ROUTE = "/api/maintenance/compare";
const SIDES = ["A", "B"];
// A session's state in a word, and its tone; why it is not counted is said beside it.
const STATES = {
  ok: [t("counted"), "ok"],
  crashed: [t("not counted"), "bad"],
  broken: [t("not counted"), "warn"],
  unfinished: [t("not counted"), "warn"],
  skipped: [t("left out"), null],
};

/** The section's element and load(): asks the state anew (after a game, when a comparison was changed elsewhere).
 *  `dialog(options)` opens one of the Tools page's own dialogs. */
export function compareSection(ctx, { dialog }) {
  const { ui, fmt, api } = ctx;
  const { h } = ui;
  const body = h("div", { class: "tl-cmp stack" }, ui.skeleton({ height: "9rem" }));
  let data = null;
  let shownId = null;         // an earlier comparison that is being looked at; null for the present one
  let scene = "world";
  let choosing = false;       // the form of a new comparison is open over the present one
  const unfolded = new Map(); // a folded part's name -> whether the player opened it: kept when the section is drawn anew
  const pick = { kind: null, a: null, b: null, from: null, runtime: null, profileA: null, profileB: null };

  async function load() {
    try {
      show(await api.get(ROUTE, shownId ? { id: shownId } : null, { signal: ctx.signal }));
    } catch (err) {
      if (shownId && err.status === 404) {
        shownId = null;
        await load();
      } else if (!err.aborted) {
        body.replaceChildren(ui.banner({ kind: "bad", title: t("The comparison did not load"), text: err.message }));
      }
    }
  }

  /** POST whose answer is the new state. */
  async function change(path, payload) {
    show(await api.post(`${ROUTE}/${path}`, payload));
  }

  function show(answer) {
    data = answer;
    render();
  }

  /** A part that opens on a click: `open` is how it stands until the player opens or closes it himself. */
  function folded(name, title, open, ...children) {
    const root = h("details", { class: "tl-cmp__more", open: unfolded.has(name) ? unfolded.get(name) : open },
      h("summary", { onClick: () => unfolded.set(name, !root.open) }, title), children);
    return root;
  }

  // ---------------------------------------------------------------- a new comparison

  const ready = () => data.runtimes.filter((r) => r.ready);
  const runtimeOf = (id) => data.runtimes.find((r) => r.id === id) || null;
  const otherThan = (list, id) => (list.find((item) => item.id !== id) || list[0] || {}).id || null;

  /** What the form starts with: the active runtime and another one, the older version as side A, with the active one's
   *  settings; or the active runtime's profile against Metro+. */
  function defaults() {
    const able = ready();
    const first = able[0] || null;
    const there = (id) => able.some((r) => r.id === id);
    pick.kind = pick.kind || (able.length > 1 ? "runtimes" : "profiles");
    if (!there(pick.a) && !there(pick.b)) {
      const two = able.slice(0, 2).sort((x, y) => (x.version || "").localeCompare(y.version || "", "en", { numeric: true }));
      [pick.a, pick.b] = [0, 1].map((at) => (two[at] ? two[at].id : null));
    }
    if (!there(pick.a)) {
      pick.a = otherThan(able, pick.b);
    }
    if (!there(pick.b)) {
      pick.b = otherThan(able, pick.a);
    }
    pick.from = pick.from || (first && first.id === pick.b ? "B" : "A");
    if (!able.some((r) => r.id === pick.runtime)) {
      pick.runtime = first && first.id;
    }
    const own = runtimeOf(pick.runtime);
    const profiles = own ? own.profiles : [];
    if (!profiles.some((p) => p.id === pick.profileA)) {
      pick.profileA = own && own.profile;
    }
    if (!profiles.some((p) => p.id === pick.profileB)) {
      const plus = pick.profileA === "metro-plus" ? null : profiles.find((p) => p.id === "metro-plus");
      pick.profileB = plus ? plus.id : otherThan(profiles, pick.profileA);
    }
  }

  function form() {
    defaults();
    const able = ready();
    const set = (key) => (value) => {
      pick[key] = value;
      render();
    };
    const runtimes = data.runtimes.map((r) => ({ value: r.id, label: r.name, disabled: !r.ready,
      hint: r.ready ? t`profile "${r.profile_name}"` : r.why }));
    const rows = [ui.field({ label: t("What to compare"),
      control: ui.segmented({ value: pick.kind, ariaLabel: t("What to compare"), onChange: set("kind"), options: [
        { value: "runtimes", label: t("Two runtimes") }, { value: "profiles", label: t("Two profiles") }] }) })];
    let enough = false;
    if (pick.kind === "runtimes") {
      enough = able.length > 1;
      for (const [side, key] of [["A", "a"], ["B", "b"]]) {
        rows.push(ui.field({ label: t`Side ${side}`, hint: side === "A" ? t("What you compare with, for example the version you play now.")
          : t("What you want to judge, for example the new version."),
        control: ui.select({ options: runtimes, value: pick[key], ariaLabel: t`Side ${side}`, onChange: set(key) }) }));
      }
      const from = runtimeOf(pick[pick.from === "A" ? "a" : "b"]);
      rows.push(ui.field({ label: t("Take the settings from"),
        hint: from ? t`Both sides will start with the settings ${from.name} has now (profile "${from.profile_name}").` : "",
        control: ui.segmented({ value: pick.from, ariaLabel: t("Take the settings from"), onChange: set("from"),
          options: SIDES.map((side) => ({ value: side, label: t`side ${side}` })) }) }));
      if (!enough) {
        rows.push(ui.banner({ kind: "info", title: t("Two Cognac runtimes are needed"),
          text: t("Add the folder of the second version under Settings → Runtime: each version stays in a folder of its own and can always be started again."),
          actions: ui.button({ label: t("Settings"), icon: "settings", size: "s", onClick: () => ctx.go("settings") }) }));
      }
    } else {
      const own = runtimeOf(pick.runtime);
      const profiles = own ? own.profiles.map((p) => ({ value: p.id, label: p.name })) : [];
      enough = Boolean(own) && profiles.length > 1;
      rows.push(ui.field({ label: t("Runtime"), control: ui.select({ options: runtimes, value: pick.runtime,
        ariaLabel: t("Runtime"), onChange: (value) => {
          pick.profileA = null;
          pick.profileB = null;
          set("runtime")(value);
        } }) }));
      for (const [side, key] of [["A", "profileA"], ["B", "profileB"]]) {
        rows.push(ui.field({ label: t`Side ${side}: profile`,
          control: ui.select({ options: profiles, value: pick[key], ariaLabel: t`Side ${side}: profile`, onChange: set(key) }) }));
      }
      if (!able.length) {
        rows.push(ui.banner({ kind: "info", title: t("No runtime can be compared"),
          text: (data.runtimes[0] && data.runtimes[0].why) || t("Choose a Cognac runtime under Settings → Runtime first."),
          actions: ui.button({ label: t("Settings"), icon: "settings", size: "s", onClick: () => ctx.go("settings") }) }));
      }
    }
    const same = pick.kind === "runtimes" ? pick.a === pick.b : pick.profileA === pick.profileB;
    const prepare = ui.button({ label: t("Prepare the comparison"), icon: "check", kind: "primary", disabled: !enough || same,
      title: same && enough ? t("Choose two different sides") : "", onClick: async () => {
        await change("new", pick.kind === "runtimes"
          ? { kind: "runtimes", a: pick.a, b: pick.b, settings_from: pick.from }
          : { kind: "profiles", runtime: pick.runtime, a: pick.profileA, b: pick.profileB });
        choosing = false;
        shownId = null;
        render();
      } });
    const back = data.current ? ui.button({ label: t("Cancel"), kind: "ghost", onClick: () => {
      choosing = false;
      render();
    } }) : null;
    return ui.card({
      title: t("New comparison"), icon: "target",
      subtitle: t("Both sides start with the same settings and differ in one thing only (a profile brings its own sharpness). Nothing is changed until you press a start button."),
      footer: ui.row(prepare, back),
    }, rows);
  }

  // ---------------------------------------------------------------- the two sides and their start buttons

  async function start(side) {
    const answer = await api.post(`${ROUTE}/start`, { side });
    if (answer.preview) {
      const words = answer.would_run.map((word) => (/\s/.test(word) ? `"${word}"` : word)).join(" ");
      await dialog({
        title: t("Preview mode"), icon: "eye", size: "l",
        body: [
          h("p", {}, t`Side ${side} was not started: the launcher was opened with --no-run. The command that would have run:`),
          h("pre", { class: "tl-command selectable" }, words),
          h("p", {}, t`Before it these settings would be written to ${answer.writes}, and after the game the earlier ones would come back:`),
          h("pre", { class: "tl-command selectable" }, Object.entries(answer.settings).map(([key, value]) => `${key} = ${value}`).join("\n")),
        ],
        actions: [{ label: t("OK"), kind: "primary", value: true, autofocus: true }],
      }).open();
      return;
    }
    ctx.toast(t`Side ${side} is starting. Play 3 to 5 minutes along your route and leave the game through its menu.`, "ok");
    await load();
  }

  function sideTile(side) {
    const own = data.current.sides[side];
    const results = data.current.results;
    const played = results.counts[side];
    const next = data.is_current && results.next === side && !data.running;
    const button = ui.button({
      label: t`Start ${side}`, icon: "play", kind: next ? "primary" : "secondary",
      disabled: !data.is_current || Boolean(data.running), title: next ? t("The side whose turn it is") : "",
      onClick: () => start(side),
    });
    return h("div", { class: "tl-cmp__side", "data-next": next ? "" : null },
      h("div", { class: "tl-cmp__letter", "aria-hidden": "true" }, side),
      h("div", { class: "tl-cmp__who" },
        h("h4", { class: "tl-cmp__name" }, h("span", { class: "visually-hidden" }, t`Side ${side}: `), own.name),
        h("p", { class: "muted" }, data.current.kind === "profiles" ? own.runtime_name : own.root),
        h("p", { class: "muted" }, t`Sessions counted: ${played}`, next ? ` · ${t("next")}` : "")),
      data.is_current ? button : null);
  }

  function howTo() {
    const steps = [
      t("The same save, the same place and the same route: from one landmark to another."),
      t("The same time of day and weather: start moving right after the save has loaded."),
      t("3 to 5 minutes in the world, without opening the map or the pause menu."),
      t("Take turns: A, B, B, A. The launcher marks the side whose turn it is."),
      t("Leave the game through its own menu: a session cut off is not counted."),
      t("The first start of a new version or profile fills the shader cache: leave that session out with \"Do not count\"."),
    ];
    return folded("how", t("How to play so that the figures can be compared"), !data.current.results.sessions.length,
      h("ol", { class: "tl-cmp__steps" }, steps.map((step) => h("li", {}, step))));
  }

  function settingsBlock() {
    const { settings, differ, presets, kind } = data.current;
    const rows = presets.filter((row) => row.picture || kind === "profiles");
    return h("div", { class: "stack" },
      h("div", { class: "tl-subhead" }, t("The same on both sides")),
      h("div", { class: "tl-cmp__chips" }, settings.map((row) => ui.badge(`${row.name}: ${row.value}`)),
        data.current.profile ? ui.badge(t`Profile: ${data.current.profile}`) : null),
      differ.length ? h("div", { class: "stack" },
        h("div", { class: "tl-subhead" }, kind === "profiles" ? t("What differs with the profile") : t("What differs")),
        ui.table({ dense: true, rows: differ, columns: [
          { key: "name", label: t("Setting") }, { key: "a", label: "A" }, { key: "b", label: "B" }] })) : null,
      rows.length ? folded("files", t`The files of the two profiles differ in ${fmt.count(rows.length, ...pl("line|lines"))}`, false,
        ui.table({ dense: true, rows, columns: [
          { key: "row", label: t("Line"), mono: true }, { key: "a", label: "A", mono: true }, { key: "b", label: "B", mono: true }] })) : null);
  }

  // ---------------------------------------------------------------- what the sessions measured

  function spreadCell(value, digits) {
    if (!value) {
      return null;
    }
    const codes = value.sessions.join(", ");
    return h("div", { class: "tl-cmp__figure" },
      h("strong", {}, fmt.num(value.median, digits)),
      h("span", {}, value.sessions.length > 1
        ? `${fmt.num(value.low, digits)}–${fmt.num(value.high, digits)} · ${codes}` : codes));
  }

  function figuresTable() {
    const { results, sides } = data.current;
    const enough = SIDES.every((side) => results.counts[side] >= data.enough);
    return ui.table({
      caption: t("The figures of the two sides"),
      columns: [
        { key: "title", label: t("Figure") },
        { key: "a", label: `A · ${sides.A.name}`, align: "right", nowrap: true, render: (row) => spreadCell(row.a, row.digits) },
        { key: "b", label: `B · ${sides.B.name}`, align: "right", nowrap: true, render: (row) => spreadCell(row.b, row.digits) },
        { key: "delta", label: "B − A", align: "right", nowrap: true, render: (row) => (row.delta === null ? null
          : h("div", { class: "tl-cmp__figure" }, h("strong", {}, fmt.num(row.delta, row.digits, { sign: true })),
            row.percent === null ? null : h("span", {}, `${fmt.num(row.percent, 0, { sign: true })} %`))) },
        { key: "verdict", label: t("Verdict"), render: (row) => (row.verdict ? ui.badge(row.verdict, row.tone)
          : h("span", { class: "muted" }, !results.comparable ? t("not compared")
            : enough ? null : t`from ${data.enough} sessions a side`)) },
      ],
      rows: results.tables[scene],
    });
  }

  function sessionsTable() {
    const figure = (key, label) => ({ key, label, align: "right", nowrap: true,
      render: (row) => (row.scenes ? fmt.num(row.scenes[scene][key], 1) : null) });
    return ui.table({
      dense: true,
      caption: t("The sessions the figures come from"),
      empty: t("No sessions yet: press a start button and play."),
      columns: [
        { key: "code", label: t("Session"), render: (row) => h("div", { class: "tl-cmp__session" },
          h("div", { class: "nowrap" }, h("strong", {}, row.code), h("span", { class: "muted" }, ` · ${fmt.date(row.when)}`)),
          h("span", { class: "dim mono tl-path" }, row.session)) },
        { key: "seconds", label: t("In the world"), align: "right", nowrap: true,
          render: (row) => (row.scenes ? fmt.duration(row.scenes[scene].seconds) : null) },
        figure("fps", "FPS"), figure("low1", t("1% low")), figure("p95", t("p95, ms")), figure("p99", t("p99, ms")),
        figure("over100", t(">100 ms a min")), figure("over250", t(">250 ms a min")),
        { key: "state", label: t("Result"), render: (row) => h("div", { class: "tl-verdict" },
          ui.badge(STATES[row.state][0], STATES[row.state][1]), row.short ? ui.badge(t("short"), "warn") : null,
          row.why ? h("span", { class: "muted" }, row.why) : null) },
        { key: "act", label: "", align: "right", nowrap: true, render: (row) => (
          data.is_current && (row.state === "ok" || row.state === "skipped")
            ? ui.button({ label: row.state === "ok" ? t("Do not count") : t("Count"), kind: "ghost", size: "s",
              onClick: () => change("skip", { session: row.session, skip: row.state === "ok" }) }) : h("span")) },
      ],
      rows: data.current.results.sessions,
    });
  }

  function lines(title, items, open) {
    return items.length ? folded(title, title, open,
      h("ul", { class: "tl-cmp__lines mono" }, items.map((line) => h("li", {}, line)))) : null;
  }

  function resultsBlock() {
    const { results, kind } = data.current;
    const { differences } = results;
    return [
      ui.banner({ kind: results.headline.kind, text: results.headline.text }),
      lines(t("Picture settings that differ"), differences.picture, true),
      results.sessions.some((row) => row.scenes) ? [
        ui.row(ui.segmented({ ariaLabel: t("Which frames to count"), size: "s", value: scene,
          options: data.scenes.map((item) => ({ value: item.id, label: item.title })), onChange: (next) => {
            scene = next;
            render();
          } })),
        figuresTable(),
      ] : null,
      results.sessions.length ? sessionsTable() : null,
      results.lost.map((item) => h("p", { class: "muted" },
        t`The start of side ${item.side} at ${fmt.date(item.at)} left no session: the game did not start, or the script was closed by force.`)),
      results.remarks.map((text) => h("p", { class: "muted" }, text)),
      kind === "profiles" ? lines(t("Options of the profiles that differ in the sessions"), differences.profile, false) : null,
      lines(t("Other differences between the sessions"), differences.other, false),
    ];
  }

  function comparison() {
    const { current } = data;
    const past = data.past.length || shownId ? ui.select({
      ariaLabel: t("Earlier comparisons"), value: shownId || "",
      options: [{ value: "", label: t("The present comparison") }].concat(data.past.map((item) => ({
        value: item.id, label: fmt.date(item.created), hint: `A: ${item.a} · B: ${item.b}` }))),
      onChange: (value) => {
        shownId = value || null;
        return load();
      },
    }) : null;
    return ui.card({
      title: t`Comparison of ${fmt.date(current.created)}`, icon: "target",
      actions: ui.row(past, ui.button({ label: t("New comparison"), icon: "plus", size: "s", disabled: Boolean(data.running),
        onClick: () => {
          choosing = true;
          render();
        } })),
    },
    data.running ? ui.banner({ kind: "info", title: t`Side ${data.running} is being played`,
      text: t("The figures appear here when you leave the game. Keep the launcher open until then: it gives your earlier settings back.") }) : null,
    h("div", { class: "grid tl-pair" }, SIDES.map(sideTile)),
    data.is_current ? h("p", { class: "tl-footnote" },
      t("For the time of a session the launcher writes the settings below into cognac-settings.json of that side and makes it the active runtime; after the game the earlier settings and runtime come back by themselves.")) : null,
    data.is_current ? current.notes.map((note) => ui.banner({ kind: note.kind, text: note.text })) : null,
    resultsBlock(), settingsBlock(), data.is_current ? howTo() : null);
  }

  /** Draws the section anew. Its controls are made anew with it: the keyboard focus goes back to the one it was on. */
  function render() {
    if (!data) {
      return;
    }
    const held = body.contains(document.activeElement) ? document.activeElement.closest("[aria-label]") : null;
    const name = held && held.getAttribute("aria-label");
    const left = data.left_changed ? ui.banner({ kind: "warn", title: t("The earlier settings have not come back yet"),
      text: t`The last session changed the settings of ${data.left_changed.name} and was cut off.`,
      actions: ui.button({ label: t("Give the settings back"), icon: "undo", size: "s", onClick: () => change("restore", {}) }) }) : null;
    ui.append(ui.clear(body), left, !data.current || choosing ? form() : comparison());
    const again = name && [...body.querySelectorAll("[aria-label]")].find((el) => el.getAttribute("aria-label") === name);
    const target = again && (again.matches("button") ? again : again.querySelector("[aria-checked='true']"));
    if (target) {
      target.focus({ preventScroll: true });
    }
  }

  const el = ui.section({ title: t("Compare A/B"), id: "compare",
    description: t("Is the new version or profile really faster? Two named starts with the same settings, the same route, and the figures side by side.") },
  body);
  return { el, load };
}
