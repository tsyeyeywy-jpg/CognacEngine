// Cognac Launcher — page "Мониторинг" (owner: MONITOR).
// Live charts of this PC and of the game, one sample a second (backend/hardware.py: GET /api/hardware/history and
// the "sample" events). Every number shown is a measurement; where there is none the page shows the em dash and why.
// FPS is always the scene's: logos, films and menus are named as such and never counted as the game's frame rate.
// Nothing here closes a program or changes a setting of the PC: the memory table is for the reader to act on.

import { t, pl } from "../i18n.js";

const KEEP = 900;          // samples kept in the page: as many as the backend keeps (15 minutes)
const GAP = 2.5;           // seconds between two samples over which a chart line breaks (the launcher was not sampling)
const PREF_SPAN = "cognac.monitor.span";
const SPANS = [
  { value: 60, label: t("1 min"), lead: t("Last minute") },
  { value: 300, label: t("5 min"), lead: t("Last 5 minutes") },
  { value: 900, label: t("15 min"), lead: t("Last 15 minutes") },
];
// What a long frame stood for: the runner's own names (state.runner.causes) are used; these stand in while it has
// not said them, in the same words.
const CAUSES = {
  pipelines: t("Shader build"),
  memory: t("Memory (page file)"),
  submitting_thread: t("Submit thread (CPU)"),
  card: t("Graphics card"),
  title: t("The game itself"),
};
const PAGE_MODES = {
  auto: t("managed by Windows (on all drives)"),
  system: t("size chosen by Windows"),
  custom: t("range set: can grow"),
  fixed: t("fixed size"),
  none: t("no"),
};

const isNum = (value) => typeof value === "number" && Number.isFinite(value);
const toGb = (mb) => (isNum(mb) ? mb / 1024 : null);
const gameOf = (sample) => (sample && sample.game) || null;
const own = (sample, key) => (sample && isNum(sample[key]) ? sample[key] : null);
const ofGame = (sample, key) => {
  const game = gameOf(sample);
  return game && isNum(game[key]) ? game[key] : null;
};

function readSpan() {
  try {
    const value = Number(window.localStorage.getItem(PREF_SPAN));
    return SPANS.some((span) => span.value === value) ? value : 300;
  } catch {
    return 300;
  }
}

function saveSpan(value) {
  try {
    window.localStorage.setItem(PREF_SPAN, String(value));
  } catch {
    // a per-viewer convenience: without storage the page opens on five minutes
  }
}

/** [[t, v], ...] of one series; a null where samples are missing, so that the line breaks there. */
function linePoints(samples, get) {
  const points = [];
  let before = null;
  for (const sample of samples) {
    if (before !== null && sample.t - before > GAP) {
      points.push([before + 1, null]);
    }
    const value = get(sample);
    points.push([sample.t, isNum(value) ? value : null]);
    before = sample.t;
  }
  return points;
}

/** Least, most and mean of the numbers `get` gives over the samples. */
function summary(samples, get) {
  let least = Infinity;
  let most = -Infinity;
  let sum = 0;
  let count = 0;
  for (const sample of samples) {
    const value = get(sample);
    if (isNum(value)) {
      least = Math.min(least, value);
      most = Math.max(most, value);
      sum += value;
      count += 1;
    }
  }
  return count ? { least, most, mean: sum / count, count } : { least: null, most: null, mean: null, count: 0 };
}

function pad(value) {
  return String(value).padStart(2, "0");
}

function stamp(seconds, forFile = false) {
  const d = new Date(seconds * 1000);
  const day = `${d.getFullYear()}${forFile ? "" : "-"}${pad(d.getMonth() + 1)}${forFile ? "" : "-"}${pad(d.getDate())}`;
  const time = `${pad(d.getHours())}${forFile ? "" : ":"}${pad(d.getMinutes())}${forFile ? "" : ":"}${pad(d.getSeconds())}`;
  return `${day}${forFile ? "-" : " "}${time}`;
}

// The columns of "Экспорт CSV": what was measured, in the units it was measured in.
const CSV_COLUMNS = [
  [t("Time"), (s) => stamp(s.t)],
  [t("CPU total, %"), (s) => own(s, "cpu_percent")],
  [t("Busiest thread, %"), (s) => own(s, "cpu_busiest")],
  [t("RAM used, MB"), (s) => own(s, "ram_used_mb")],
  [t("RAM total, MB"), (s) => own(s, "ram_total_mb")],
  [t("Committed (commit), MB"), (s) => own(s, "commit_used_mb")],
  [t("Commit limit, MB"), (s) => own(s, "commit_limit_mb")],
  [t("GPU load, %"), (s) => own(s, "gpu_percent")],
  [t("Video memory used, MB"), (s) => own(s, "vram_used_mb")],
  [t("Video memory total, MB"), (s) => own(s, "vram_total_mb")],
  [t("GPU temperature, °C"), (s) => own(s, "gpu_temp_c")],
  [t("GPU power, W"), (s) => own(s, "gpu_power_w")],
  [t("GPU fan, %"), (s) => own(s, "gpu_fan_percent")],
  [t("GPU clock, MHz"), (s) => own(s, "gpu_clock_mhz")],
  [t("Game: scene (1) or cutscenes and menus (0)"), (s) => (gameOf(s) && gameOf(s).first_frame ? (gameOf(s).scene ? 1 : 0) : null)],
  [t("Scene FPS"), (s) => ofGame(s, "fps")],
  [t("Scene frame, ms"), (s) => ofGame(s, "frame_ms")],
  [t("Submit thread, ms"), (s) => ofGame(s, "thread_ms")],
  [t("GPU wait, ms"), (s) => ofGame(s, "card_wait_ms")],
  [t("GPU busy, %"), (s) => ofGame(s, "card_busy_percent")],
  [t("Shaders in queue"), (s) => ofGame(s, "queued")],
  [t("Draw calls"), (s) => ofGame(s, "draws")],
  [t("Game video memory, MB"), (s) => ofGame(s, "card_used_mb")],
  [t("Game video memory budget, MB"), (s) => ofGame(s, "card_budget_mb")],
  [t("Free to commit according to the game, MB"), (s) => ofGame(s, "commit_left_mb")],
];

function csvCell(value) {
  if (value === null || value === undefined) {
    return "";
  }
  const text = typeof value === "number" ? String(value).replace(".", ",") : String(value);
  return /[;"\n\r]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

export default {
  id: "monitor",
  title: t("Monitoring"),
  icon: "activity",
  order: 60,

  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;

    let span = readSpan();
    let paused = false;
    let frozen = null;          // the samples shown while paused
    let samples = [];           // oldest first, KEEP at the most
    let latest = null;          // the newest sample, with its live-only parts (cores, reasons)
    let sensorNames = null;     // [{id, name, source}] from the backend
    let sensorsKey = "";
    let factsShownAt = null;    // read_at of the facts on the card
    let frame = 0;
    const cards = [];

    // ------------------------------------------------------------ what "Сейчас" says when there is no number

    function whyGame(sample) {
      const game = gameOf(sample);
      if (!sample) {
        return t("no measurements yet");
      }
      if (!game) {
        return (sample.why && sample.why.game) || t("Game not running");
      }
      if (!game.first_frame) {
        return t("the game is starting: no frames yet");
      }
      return game.scene ? t("no data") : t("cutscenes and menus now (not game FPS)");
    }

    const whyOf = (key) => (sample) => (sample && sample.why && sample.why[key]) || (sample ? t("no data") : t("no measurements yet"));

    const SPECS = [
      {
        id: "fps", title: t("Scene FPS"), icon: "gauge", unit: t("fps"), yMin: 0,
        subtitle: t("Game scene frames only: cutscenes and menus do not count"),
        series: [{ name: t("Scene FPS"), color: "accent", get: (s) => ofGame(s, "fps") }],
        text: (v) => fmt.fps(v), why: whyGame,
      },
      {
        id: "frame", title: t("Frame time"), icon: "clock", unit: t("ms"), yMin: 0,
        subtitle: t("The scene frame and the work of the thread that submits it to the graphics card"),
        series: [
          { name: t("Frame"), color: "accent", get: (s) => ofGame(s, "frame_ms") },
          { name: t("Submit thread"), color: "info", fill: false, get: (s) => ofGame(s, "thread_ms") },
        ],
        text: (v) => fmt.num(v, v < 10 ? 1 : 0), why: whyGame,
      },
      {
        id: "cpu", title: t("Processor"), icon: "cpu", unit: "%", yMin: 0, yMax: 100,
        subtitle: t("Load of the whole CPU and of the busiest thread"),
        series: [
          { name: t("Total"), color: "accent", get: (s) => own(s, "cpu_percent") },
          { name: t("Busiest thread"), color: "warn", fill: false, get: (s) => own(s, "cpu_busiest") },
        ],
        text: (v) => fmt.num(v, 0), why: whyOf("cpu_percent"),
        hint: (s) => (isNum(own(s, "cpu_busiest")) ? t`busiest thread ${fmt.percent(s.cpu_busiest)}` : undefined),
      },
      {
        id: "gpu", title: t("Graphics card"), icon: "gpu", unit: "%", yMin: 0, yMax: 100,
        subtitle: t("Load according to nvidia-smi"),
        series: [{ name: t("Load"), color: "accent", get: (s) => own(s, "gpu_percent") }],
        text: (v) => fmt.num(v, 0), why: whyOf("gpu_percent"),
      },
      {
        id: "ram", title: t("PC memory"), icon: "memory", unit: t("GB"), yMin: 0,
        subtitle: t("Used RAM and committed memory (RAM and page file together, commit in Windows) with its limit"),
        series: [
          { name: t("RAM used"), color: "accent", get: (s) => toGb(own(s, "ram_used_mb")) },
          { name: t("Committed"), color: "info", fill: false, get: (s) => toGb(own(s, "commit_used_mb")) },
          { name: t("Commit limit"), color: "text-3", fill: false, width: 1, get: (s) => toGb(own(s, "commit_limit_mb")) },
        ],
        text: (v) => fmt.num(v, 1), why: whyOf("ram"),
        hint: (s) => (isNum(own(s, "ram_total_mb")) ? t`of ${fmt.gb(s.ram_total_mb)} RAM` : undefined),
      },
      {
        id: "vram", title: t("Video memory"), icon: "layers", unit: t("GB"), yMin: 0,
        subtitle: t("Everything used on the card (nvidia-smi) and what the game holds, with its budget"),
        series: [
          { name: t("Used on the card"), color: "accent", get: (s) => toGb(own(s, "vram_used_mb")) },
          { name: t("Game"), color: "info", fill: false, get: (s) => toGb(ofGame(s, "card_used_mb")) },
          { name: t("Game budget"), color: "text-3", fill: false, width: 1, get: (s) => toGb(ofGame(s, "card_budget_mb")) },
        ],
        text: (v) => fmt.num(v, 1), why: whyOf("vram_used_mb"),
        hint: (s) => (isNum(own(s, "vram_total_mb")) ? t`of ${fmt.gb(s.vram_total_mb)}` : undefined),
      },
      {
        id: "temp", title: t("GPU temperature"), icon: "thermometer", unit: "°C",
        subtitle: t("The card's sensor according to nvidia-smi"),
        series: [{ name: t("Temperature"), color: "warn", get: (s) => own(s, "gpu_temp_c") }],
        text: (v) => fmt.num(v, 0), why: whyOf("gpu_temp_c"),
      },
      {
        id: "power", title: t("GPU power"), icon: "bolt", unit: t("W"), yMin: 0,
        subtitle: t("The card's power draw according to nvidia-smi"),
        series: [{ name: t("Power"), color: "info", get: (s) => own(s, "gpu_power_w") }],
        text: (v) => fmt.num(v, 0), why: whyOf("gpu_power_w"),
      },
    ];

    // ------------------------------------------------------------ the header

    const spanControl = ui.segmented({
      options: SPANS.map(({ value, label, lead }) => ({ value, label, title: lead })), value: span, size: "s",
      ariaLabel: t("Chart period"),
      onChange: (value) => {
        span = value;
        saveSpan(value);
        describeCharts();
        draw();
      },
    });
    const pauseButton = ui.button({
      label: t("Pause"), icon: "pause", title: t("Stop scrolling the charts: measurements continue meanwhile"),
      onClick: () => setPaused(true),
    });
    const resumeButton = ui.button({ label: t("Resume"), icon: "play", onClick: () => setPaused(false) });
    resumeButton.hidden = true;
    const exportButton = ui.button({
      label: t("Export CSV"), icon: "download", title: t("Save the measurements shown on the charts to a CSV file"),
      onClick: () => exportCsv(),
    });

    el.append(ui.pageHeader({
      title: t("Monitoring"),
      subtitle: t("Load of this PC and game metrics once a second. Everything here is measured: where there is no number, it says why."),
      actions: [spanControl, pauseButton, resumeButton, exportButton],
    }));

    const meters = ["cpu", "gpu", "ram", "vram", "temp", "power"].map(id => {
      const spec = SPECS.find(item => item.id === id);
      const value = h("b", {}, "—");
      const label = {cpu:"CPU", gpu:"GPU", ram:"RAM", vram:"VRAM"}[id] || spec.title;
      return {spec, value, el:h("div", {}, h("small", {}, label), value)};
    });
    el.append(h("section", {class:"monitor-summary", "aria-label":t("Monitoring")}, ...meters.map(item => item.el)));
    const lab=h("div");
    el.append(lab);
    import("../lab.js").then(m=>m.lab(lab,ctx)).catch(ui.report);
    // ------------------------------------------------------------ the game now

    const statusSlot = h("div", { class: "monitor-game__status" });
    const fpsStat = ui.stat({ label: t("Scene FPS"), unit: t("fps"), size: "xl", tone: "gradient", why: t("Game not running") });
    const frameStat = ui.stat({ label: t("Frame"), unit: t("ms"), size: "s" });
    const threadStat = ui.stat({ label: t("Submit thread"), unit: t("ms"), size: "s", hint: t("CPU work on the frame") });
    const busyStat = ui.stat({ label: t("GPU busy"), unit: "%", size: "s", hint: t("share of the frame") });
    const waitStat = ui.stat({ label: t("GPU wait"), unit: t("ms"), size: "s" });
    const queuedStat = ui.stat({ label: t("Shaders in queue"), size: "s", hint: t("pipelines (PSO) in the build queue") });
    const drawsStat = ui.stat({ label: t("Draw calls"), size: "s" });
    const share = ui.progress({ label: t("Submit thread in the frame"), size: "s" });
    const notes = h("div", { class: "monitor-notes" });
    const runStats = {
      fps_average: ui.stat({ label: t("Average"), unit: t("fps"), size: "s", plain: true }),
      fps_median: ui.stat({ label: t("Median"), unit: t("fps"), size: "s", plain: true }),
      fps_1_percent_low: ui.stat({ label: t("1 % worst frames"), unit: t("fps"), size: "s", plain: true,
        hint: t("average FPS of the slowest 1 % of scene frames") }),
      fps_01_percent_low: ui.stat({ label: t("0.1 % worst frames"), unit: t("fps"), size: "s", plain: true }),
      frame_ms_longest: ui.stat({ label: t("Longest frame"), size: "s", plain: true }),
      frames_of_250_ms_or_more: ui.stat({ label: t("Frames from 250 ms"), size: "s", plain: true }),
    };
    const causes = h("div", { class: "monitor-causes" });
    const runTile = ui.card({ tile: true, title: t("Scene over the whole launch"), icon: "history" },
      h("div", { class: "monitor-run" }, Object.values(runStats)), causes);

    const live = h("div", { class: "monitor-game" },
      h("div", { class: "monitor-game__hero" }, fpsStat, statusSlot),
      h("div", { class: "monitor-game__body" },
        h("div", { class: "monitor-game__stats" }, frameStat, threadStat, busyStat, waitStat, queuedStat, drawsStat),
        share, notes));
    const idle = ui.emptyState({
      icon: "gauge",
      title: t("Game not running"),
      text: t("Scene FPS, frame time and queued shaders will appear here when the game starts drawing; the PC load ")
        + t("charts below run without it."),
      action: ui.button({ label: t("To launch"), icon: "play", onClick: () => ctx.go("home") }),
    });
    live.hidden = true;
    runTile.hidden = true;
    const gameCard = ui.card({
      title: t("The game now"), icon: "activity",
      subtitle: t("From its own report (run-status.json), once a second"),
    }, idle, live, runTile);
    el.append(gameCard);

    // The last measured session of the active Cognac runtime. Its frames are judged by the launcher's one rule
    // (backend/compare.py, hitches): a hitch is a frame longer than 100 ms AND than twice the median of its scene, so
    // that the ordinary frames of a heavy scene are not called hitches.
    const lastBody = h("div", { class: "stack" });
    const lastCard = ui.card({
      title: t("The last session"), icon: "clock",
      subtitle: t("From the frame times Cognac saves when the game has ended"),
    }, lastBody);
    lastCard.hidden = true;
    el.append(lastCard);

    function paintLast(last) {
      lastCard.hidden = !(last && last.active && last.found);
      if (lastCard.hidden) {
        return;
      }
      const head = ui.row(h("span", { class: "mono selectable" }, last.name), h("span", { class: "muted" }, fmt.date(last.when)),
        last.exit_text ? ui.chip({ label: last.exit_text, icon: "alert", tone: "warn" }) : null);
      if (!last.scenes) {
        lastBody.replaceChildren(head, h("p", { class: "muted" }, last.why || t("There are no frame times of it.")));
        return;
      }
      const rows = last.scenes_named.map((scene) => ({ title: scene.title, ...last.scenes[scene.id] }));
      const number = (key, digits) => (row) => (Number.isFinite(row[key]) ? fmt.num(row[key], digits) : null);
      const { limit, median } = last.scenes.world.hitches;
      lastBody.replaceChildren(head, ui.table({
        dense: true, rows,
        columns: [
          { key: "title", label: t("Scene") },
          { key: "fps", label: "FPS", align: "right", render: number("fps", 1) },
          { key: "low1", label: "1% low", align: "right", render: number("low1", 1) },
          { key: "p95", label: t("p95, ms"), align: "right", render: number("p95", 1) },
          { key: "p99", label: t("p99, ms"), align: "right", render: number("p99", 1) },
          { key: "hitches", label: t("Hitches"), align: "right", render: (row) => (row.frames
            ? `${fmt.int(row.hitches.count)} (${t`longer than ${fmt.ms(row.hitches.limit)}`})` : null) },
        ],
      }), h("p", { class: "muted" }, t`A hitch is a frame longer than 100 ms and longer than two medians of its scene: here ${fmt.ms(limit)} with a median of ${fmt.ms(median)}. Every other frame is an ordinary one.`));
    }

    async function loadLast() {
      try {
        paintLast(await api.get("/api/maintenance/last-session", null, { signal: ctx.signal }));
      } catch (err) {
        if (!err.aborted) {
          lastCard.hidden = true;
        }
      }
    }

    function note(tone, iconName, textValue, action) {
      return h("div", { class: "monitor-note", "data-tone": tone },
        ctx.icon(iconName), h("span", { class: "monitor-note__text" }, textValue), action || null);
    }

    function paintGame(sample) {
      const game = gameOf(sample);
      idle.hidden = Boolean(game);
      live.hidden = !game;
      if (!game) {
        runTile.hidden = true;
        statusSlot.replaceChildren();
        return;
      }
      const chips = [];
      if (!game.first_frame) {
        chips.push(ui.chip({ label: t`Launch: stage "${game.phase || "—"}"`, icon: "clock", tone: "info" }));
      } else if (isNum(game.stalled_ms)) {
        chips.push(ui.chip({ label: t`No new frame for ${fmt.ms(game.stalled_ms)}`, icon: "alert", tone: "warn" }));
      } else if (game.scene) {
        chips.push(ui.chip({ label: t("Game scene"), icon: "check", tone: "ok" }));
      } else {
        const menu = isNum(game.menu_fps) ? t`: ${fmt.fps(game.menu_fps)} fps` : "";
        chips.push(ui.chip({ label: t`Cutscenes and menus${menu} (not game FPS)`, icon: "image", tone: "info" }));
      }
      if (isNum(game.uptime_ms)) {
        chips.push(ui.chip({ label: t`Running ${fmt.durationMs(game.uptime_ms)}`, icon: "clock" }));
      }
      statusSlot.replaceChildren(...chips);

      const why = whyGame(sample);
      fpsStat.set({ value: isNum(game.fps) ? fmt.fps(game.fps) : null, why });
      frameStat.set({ value: isNum(game.frame_ms) ? fmt.num(game.frame_ms, game.frame_ms < 10 ? 1 : 0) : null, why });
      threadStat.set({ value: isNum(game.thread_ms) ? fmt.num(game.thread_ms, 1) : null, why });
      busyStat.set({ value: isNum(game.card_busy_percent) ? fmt.num(game.card_busy_percent, 0) : null,
        why: game.scene ? t("the game did not report") : why });
      waitStat.set({ value: isNum(game.card_wait_ms) ? fmt.num(game.card_wait_ms, 1) : null, why });
      queuedStat.set({ value: isNum(game.queued) ? fmt.int(game.queued) : null, why: t("the game did not report") });
      drawsStat.set({ value: isNum(game.draws) ? fmt.int(game.draws) : null, why });

      if (isNum(game.thread_ms) && isNum(game.frame_ms) && game.frame_ms > 0) {
        share.hidden = false;
        share.set({ value: Math.min(1, game.thread_ms / game.frame_ms),
          text: t`${fmt.num(game.thread_ms, 1)} of ${fmt.num(game.frame_ms, 1)} ms` });
      } else {
        share.hidden = true;
      }

      const lines = [];
      if (isNum(game.queued) && game.queued > 0) {
        lines.push(note("info", "layers", t`Shaders are being built: ${fmt.count(game.queued, ...pl("shader|shaders"))} in the queue (PSO pipelines). Hitches are expected meanwhile; what is built is saved for later launches.`));
      }
      if (isNum(game.commit_left_mb) && game.commit_left_mb < 1536) {
        lines.push(note("bad", "alert", t`Almost no committable memory is left: ${fmt.mb(game.commit_left_mb)}. Windows will start refusing memory; close other programs.`));
      }
      if (game.scene && isNum(game.card_busy_percent) && game.card_busy_percent >= 90) {
        lines.push(note("warn", "gpu", t`The graphics card is busy ${fmt.percent(game.card_busy_percent)} of the frame. Try a lighter picture (the "Performance" profile, a shorter draw distance) and compare here: this is not measured on this PC yet.`,
          ui.button({ label: t("Graphics"), icon: "sliders", size: "s", kind: "ghost", onClick: () => ctx.go("graphics") })));
      } else if (game.scene && isNum(game.thread_ms) && isNum(game.frame_ms) && game.frame_ms > 0
          && game.thread_ms / game.frame_ms >= 0.8 && (!isNum(game.card_busy_percent) || game.card_busy_percent < 85)) {
        lines.push(note("info", "cpu", t`The frame is bound by the submit thread on the CPU (${fmt.num(game.thread_ms, 1)} of ${fmt.num(game.frame_ms, 1)} ms), not by the graphics card. Try the light game set and a shorter draw distance: they reduce the number of draws this thread submits. This is not measured on this PC yet — compare here.`,
          ui.button({ label: t("Graphics"), icon: "sliders", size: "s", kind: "ghost", onClick: () => ctx.go("graphics") })));
      }
      notes.replaceChildren(...lines);
      notes.hidden = !lines.length;

      const run = game.run;
      runTile.hidden = !run;
      if (run) {
        for (const [key, statEl] of Object.entries(runStats)) {
          const value = run[key];
          let shown = null;
          if (isNum(value)) {
            shown = key === "frame_ms_longest" ? fmt.ms(value)
              : key === "frames_of_250_ms_or_more" ? fmt.int(value) : fmt.fps(value);
          }
          statEl.set({ value: shown, why: key === "fps_01_percent_low" ? t("this game build does not write this number") : t("no data") });
        }
        const counted = Object.entries(game.long_by_cause || {}).filter(([, count]) => count > 0);
        const names = ((ctx.state() || {}).runner || {}).causes || CAUSES;
        const causeName = (cause) => String(names[cause] || CAUSES[cause] || cause);
        causes.replaceChildren(...(counted.length
          ? [h("span", { class: "monitor-causes__label" }, t("Long frames by cause:")),
            ...counted.map(([cause, count]) => ui.chip({ label: `${causeName(cause)}: ${fmt.int(count)}` }))]
          : [h("span", { class: "monitor-causes__label" }, t("There were no long frames."))]));
      }
    }

    // ------------------------------------------------------------ the charts

    const pausedChip = ui.chip({ label: t("Paused: the charts are still, measurements continue"), icon: "pause", tone: "warn" });
    pausedChip.hidden = true;
    const chartsBanner = h("div");
    const chartGrid = h("div", { class: ["grid", "monitor-charts"] });
    const chartsSection = ui.section({ title: t("Charts"), actions: pausedChip }, chartsBanner, chartGrid);
    const chartsLead = h("p", { class: "section__description" });
    chartsSection.querySelector(".section__text").append(chartsLead);
    el.append(chartsSection);

    function describeCharts() {
      const lead = (SPANS.find((s) => s.value === span) || SPANS[1]).lead;
      chartsLead.textContent = t`${lead}, one measurement per second. Min, average and max are for the chosen period.`;
    }
    describeCharts();

    const coresEl = h("div", { class: "monitor-cores", role: "img", "aria-label": t("CPU thread load") });
    const clockStat = ui.stat({ label: t("Clock"), unit: t("MHz"), size: "s", plain: true });
    const fanStat = ui.stat({ label: t("Fan"), unit: "%", size: "s", plain: true });

    for (const spec of SPECS) {
      const chartEl = ui.chart({
        height: "11rem", legend: true, unit: spec.unit, yMin: spec.yMin, yMax: spec.yMax,
        label: spec.title, emptyText: t("No data yet"),
        series: spec.series.map((s) => ({ name: s.name, color: s.color, fill: s.fill, width: s.width, points: [] })),
      });
      const now = ui.stat({ label: t("Now"), unit: spec.unit, size: "s" });
      const least = ui.stat({ label: t("Min"), unit: spec.unit, size: "s" });
      const mean = ui.stat({ label: t("Average"), unit: spec.unit, size: "s" });
      const most = ui.stat({ label: t("Max"), unit: spec.unit, size: "s" });
      const extra = spec.id === "cpu" ? h("div", { class: "monitor-extra" },
        h("div", { class: "monitor-extra__label" }, t("CPU threads now")), coresEl)
        : spec.id === "gpu" ? h("div", { class: "monitor-extra monitor-extra--row" }, clockStat, fanStat) : null;
      const cardEl = ui.card({ title: spec.title, subtitle: spec.subtitle, icon: spec.icon, class: "monitor-chart" },
        chartEl, h("div", { class: "monitor-figures" }, now, least, mean, most), extra);
      chartGrid.append(cardEl);
      cards.push({ spec, chartEl, now, least, mean, most });
    }

    function paintCores(sample) {
      const list = sample && Array.isArray(sample.cpu_cores) ? sample.cpu_cores : null;
      if (!list || !list.length) {
        if (!coresEl.querySelector(".dim")) {
          coresEl.replaceChildren(h("span", { class: "dim" }, (sample && sample.why && sample.why.cpu_percent) || t("no data")));
        }
        coresEl.setAttribute("aria-label", t("CPU thread load: no data"));
        return;
      }
      if (coresEl.childElementCount !== list.length || coresEl.querySelector(".dim")) {
        coresEl.replaceChildren(...list.map(() => h("span", { class: "monitor-cores__bar" },
          h("span", { class: "monitor-cores__fill" }))));
      }
      list.forEach((value, index) => {
        const bar = coresEl.children[index];
        bar.style.setProperty("--load", `${isNum(value) ? Math.max(0, Math.min(100, value)) : 0}%`);
        bar.dataset.hot = isNum(value) && value >= 90 ? "true" : "false";
        bar.title = t`Thread ${index + 1}: ${fmt.percent(value)}`;
      });
      coresEl.setAttribute("aria-label", t`CPU thread load: ${list.map((v) => fmt.percent(v)).join(", ")}`);
    }

    function paintGpuExtra(sample) {
      clockStat.set({ value: isNum(own(sample, "gpu_clock_mhz")) ? fmt.int(sample.gpu_clock_mhz) : null,
        why: whyOf("gpu_clock_mhz")(sample) });
      fanStat.set({ value: isNum(own(sample, "gpu_fan_percent")) ? fmt.num(sample.gpu_fan_percent, 0) : null,
        why: whyOf("gpu_fan_percent")(sample) });
    }

    function view() {
      const data = paused && frozen ? frozen : samples;
      const last = data.length ? data[data.length - 1] : null;
      const end = last ? last.t : Date.now() / 1000;
      const start = end - span;
      return { last, start, end, shown: data.filter((s) => s.t > start) };
    }

    function draw() {
      frame = 0;
      const { last, start, end, shown } = view();
      const current = paused ? last : (latest || last);
      for (const {spec, value} of meters) {
        const v = current && spec.series[0].get(current);
        const text = isNum(v) ? spec.text(v) + " " + spec.unit : "—";
        if (value.textContent !== text) value.textContent = text;
        value.title = isNum(v) ? spec.hint?.(current) || spec.subtitle : spec.why(current);
      }
      for (const item of cards) {
        const { spec } = item;
        const why = spec.why(current);
        item.chartEl.update({
          xMin: start, xMax: end,
          emptyText: why && why !== t("no data") ? why : t("No data yet"),
          series: spec.series.map((s) => ({
            name: s.name, color: s.color, fill: s.fill, width: s.width, points: linePoints(shown, s.get),
          })),
        });
        const get = spec.series[0].get;
        const nowValue = current ? get(current) : null;
        item.now.set({ value: isNum(nowValue) ? spec.text(nowValue) : null, why,
          hint: spec.hint && isNum(nowValue) ? spec.hint(current) : undefined });
        const figures = summary(shown, get);
        const missing = shown.length ? t("no measurements in the window") : t("no measurements yet");
        item.least.set({ value: figures.count ? spec.text(figures.least) : null, why: missing });
        item.mean.set({ value: figures.count ? spec.text(figures.mean) : null, why: missing });
        item.most.set({ value: figures.count ? spec.text(figures.most) : null, why: missing });
      }
    }

    function schedule() {
      if (!frame && !paused) {
        frame = requestAnimationFrame(draw);
      }
    }

    function setPaused(on) {
      paused = on;
      frozen = on ? samples.slice() : null;
      pauseButton.hidden = on;
      resumeButton.hidden = !on;
      pausedChip.hidden = !on;
      (on ? resumeButton : pauseButton).focus();
      draw();
    }

    function add(sample) {
      if (!sample || !isNum(sample.t)) {
        return;
      }
      const last = samples[samples.length - 1];
      if (last && sample.t <= last.t) {
        return;
      }
      samples.push(sample);
      if (samples.length > KEEP) {
        samples.splice(0, samples.length - KEEP);
      }
    }

    function exportCsv() {
      const { shown } = view();
      if (!shown.length) {
        ctx.toast(t("Nothing to save: there are no measurements in the chart window."), "warn");
        return;
      }
      const lines = [CSV_COLUMNS.map(([name]) => csvCell(name)).join(";")];
      for (const sample of shown) {
        lines.push(CSV_COLUMNS.map(([, get]) => csvCell(get(sample))).join(";"));
      }
      const blob = new Blob(["﻿", lines.join("\r\n"), "\r\n"], { type: "text/csv;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const name = `cognac-monitor-${stamp(shown[shown.length - 1].t, true)}.csv`;
      const link = h("a", { href: url, download: name, class: "visually-hidden", tabindex: "-1" }, name);
      document.body.append(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
      ctx.toast(t`Saved ${fmt.count(shown.length, ...pl("measurement|measurements"))}: ${name} (downloads folder).`, "ok");
    }

    // ------------------------------------------------------------ memory: who holds it, what stands in the way

    const ramStat = ui.stat({ label: t("Free RAM"), unit: t("GB"), size: "s" });
    const commitStat = ui.stat({ label: t("Free to commit"), unit: t("GB"), size: "s" });
    const procBanner = h("div");
    const procTable = ui.table({
      dense: true,
      caption: t("Programs that use the most memory"),
      sort: { key: "private_mb", dir: "desc" },
      empty: t("No programs with notable memory."),
      columns: [
        {
          key: "name", label: t("Program"), sortable: true,
          sortValue: (row) => row.name.toLowerCase(),
          render: (row) => h("span", { class: "monitor-proc" },
            h("span", { class: "monitor-proc__name", title: row.name }, row.name),
            row.count > 1 ? ui.badge(`×${row.count}`) : null,
            row.kind === "game" ? ui.badge(t("game"), "accent") : null,
            row.kind === "system" ? ui.badge("Windows") : null),
        },
        {
          key: "private_mb", label: t("Committed (commit)"), align: "right", nowrap: true, sortable: true,
          sortValue: (row) => (isNum(row.private_mb) ? row.private_mb : -1),
          render: (row) => (isNum(row.private_mb) ? ui.num(fmt.mb(row.private_mb)) : null),
        },
        {
          key: "ws_mb", label: t("In RAM"), align: "right", nowrap: true, sortable: true,
          sortValue: (row) => (isNum(row.ws_mb) ? row.ws_mb : -1),
          render: (row) => (isNum(row.ws_mb) ? ui.num(fmt.mb(row.ws_mb)) : null),
        },
      ],
    });
    const procLoading = ui.skeleton({ lines: 4 });
    procTable.hidden = true;
    const procAdvice = h("p", { class: "monitor-advice" });
    const procFoot = h("span", { class: "dim" }, t("The list has not been received yet."));
    const procCard = ui.card({
      title: t("Memory: who uses it"), icon: "memory",
      subtitle: t("Programs by name, the most committed memory on top"),
      actions: ui.iconButton({ icon: "refresh", label: t("Refresh list"), onClick: () => loadProcesses(true) }),
      footer: procFoot,
    }, h("div", { class: "monitor-figures monitor-figures--two" }, ramStat, commitStat), procBanner, procLoading,
    procTable, procAdvice);

    const warnList = h("div", { class: "monitor-warnings" }, ui.skeleton({ lines: 2 }));
    const warnCard = ui.card({
      title: t("Before launch"), icon: "shield",
      subtitle: t("What on this PC prevents a launch now"),
      footer: h("span", { class: "dim" }, t("Checked every 15 seconds. The launch script checks the same again and stops a launch that would run out of memory.")),
    }, warnList);

    el.append(ui.section({
      title: t("Memory"),
      description: t("Committable memory is RAM plus the page file (commit in Windows): the game needs more of it than ")
        + t("RAM. The launcher closes nothing and does not change the page file: this is information for you to decide."),
    }, h("div", { class: ["grid", "monitor-memory"] }, procCard, warnCard)));

    async function loadProcesses(fresh = false) {
      try {
        const data = await api.get("/api/hardware/processes", { limit: 12, fresh: fresh ? 1 : null },
          { signal: ctx.signal });
        procBanner.replaceChildren();
        procLoading.hidden = true;
        procTable.hidden = false;
        procTable.setRows(data.programs || []);
        const memory = data.memory;
        const need = data.need || {};
        if (memory) {
          // To the tenth they are shown with (as the backend and the start script compare them).
          const ram = Math.round(memory.ram_free_mb / 102.4) / 10;
          const commit = Math.round(memory.commit_free_mb / 102.4) / 10;
          const running = data.game_runs ? t(" · with the game already") : "";
          ramStat.set({ value: fmt.num(ram, 1),
            hint: t`of ${fmt.gb(memory.ram_total_mb)} · the game needs ${fmt.num(need.ram_gb, 0)} GB${running}`,
            tone: data.game_runs ? undefined : (ram >= need.ram_gb ? "ok" : "warn") });
          commitStat.set({ value: fmt.num(commit, 1),
            hint: t`of ${fmt.gb(memory.commit_limit_mb)} · the game needs ${fmt.num(need.commit_gb, 0)} GB${running}`,
            tone: data.game_runs ? undefined : (commit >= need.commit_gb ? "ok" : "warn") });
        } else {
          ramStat.set({ value: null, why: t("Windows did not answer") });
          commitStat.set({ value: null, why: t("Windows did not answer") });
        }
        procAdvice.textContent = data.advice || "";
        const hidden = data.system_hidden
          ? t` Windows processes (${fmt.count(data.system_hidden, ...pl("program|programs"))}, ${fmt.mb(data.system_private_mb)}) are not shown: they are not closed.`
          : "";
        const source = data.source === "tasklist" ? t(" (tasklist: RAM memory only)") : "";
        procFoot.textContent = t`Updated at ${fmt.time(data.read_at)}${source}.${hidden}`;
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        procBanner.replaceChildren(ui.banner({ kind: "bad", title: t("The program list was not received"), text: err.message }));
        procLoading.hidden = true;
        procTable.hidden = true;
      }
    }

    async function loadWarnings() {
      try {
        const data = await api.get("/api/hardware/warnings", null, { signal: ctx.signal });
        const list = data.warnings || [];
        warnList.replaceChildren(...(list.length
          ? list.map((textValue) => ui.banner({ kind: "warn", text: textValue }))
          : [ui.banner({ kind: "ok", title: t("Nothing is in the way"),
            text: t`There is enough memory, video memory and drive space for a launch now (${data.console_name}).` })]));
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        warnList.replaceChildren(ui.banner({ kind: "bad", title: t("The check did not run"), text: err.message }));
      }
    }

    // ------------------------------------------------------------ this PC and its sensors

    const factsBody = h("div", { class: "monitor-facts" }, ui.skeleton({ lines: 6 }));
    const factsFoot = h("span", { class: "dim" }, t("Collecting information…"));
    const factsCard = ui.card({
      title: t("This PC"), icon: "monitor",
      actions: ui.iconButton({ icon: "refresh", label: t("Read the information again"), onClick: () => loadFacts(true) }),
      footer: factsFoot,
    }, factsBody);
    const sensorsBody = h("div", { class: "monitor-sensors" }, ui.skeleton({ lines: 5 }));
    const sensorsCard = ui.card({
      title: t("Sensors"), icon: "thermometer",
      subtitle: t("Where this page's numbers come from, and which are missing"),
    }, sensorsBody);
    el.append(ui.section({ title: t("System") }, h("div", { class: ["grid", "monitor-pc"] }, factsCard, sensorsCard)));

    function mainCard(facts) {
      const list = (facts.gpus || []).filter((card) => card && card.name);
      return list.find((card) => card.vendor === "nvidia" || /nvidia|geforce/i.test(card.name)) || list[0] || null;
    }

    function paintFacts(data) {
      const facts = data.facts;
      if (!facts) {
        factsBody.replaceChildren(ui.banner({
          kind: data.refreshing ? "info" : "bad",
          title: data.refreshing ? t("Collecting information") : t("Information not received"),
          text: data.error || t("Wait a few seconds."),
        }));
        factsFoot.textContent = "";
        return;
      }
      const card = mainCard(facts);
      const others = (facts.gpus || []).filter((g) => g !== card && g && g.name);
      const pages = (facts.page_files || []).map((p) => {
        const size = isNum(p.gb) ? t`${fmt.num(p.gb, 1)} GB` : t("size not read");
        const range = isNum(p.min_gb) && isNum(p.max_gb) && p.min_gb !== p.max_gb
          ? t`, from ${fmt.num(p.min_gb, 1)} to ${fmt.num(p.max_gb, 1)} GB` : "";
        return `${p.drive || p.path} ${size}${range}${p.grows ? t(", grows as needed") : t(", does not grow")}`;
      });
      const pageMode = facts.page_mode ? PAGE_MODES[facts.page_mode] : (facts.page_auto ? PAGE_MODES.auto : null);
      const drives = (facts.drives || []).filter((d) => d && isNum(d.free_gb)).map((d) =>
        t`${d.drive} ${fmt.num(d.free_gb, 1)} of ${fmt.num(d.gb, 0)} GB free`);
      const cores = isNum(facts.cores) ? fmt.count(facts.cores, ...pl("core|cores")) : null;
      const threads = isNum(facts.threads) ? fmt.count(facts.threads, ...pl("thread|threads")) : null;
      const driver = card ? (card.driver_nvidia || card.driver || null) : null;
      const os = facts.os || {};
      const rows = [
        [t("Processor"), facts.cpu || null, [cores, threads, isNum(facts.cpu_mhz) ? t`${fmt.int(facts.cpu_mhz)} MHz` : null]
          .filter(Boolean).join(", ") || null],
        [t("Graphics card"), card ? card.name : null, card ? [isNum(card.vram_gb) ? t`${fmt.num(card.vram_gb, 0)} GB video memory` : null,
          driver ? t`driver ${driver}` : null].filter(Boolean).join(", ") || null : null],
      ];
      if (others.length) {
        rows.push([t("Other graphics cards"), others.map((g) => g.name).join(", ")]);
      }
      rows.push(
        [t("RAM"), isNum(facts.ram_gb) ? t`${fmt.num(facts.ram_gb, 0)} GB` : null],
        [t("Commit limit"), isNum(facts.commit_limit_gb) ? t`${fmt.num(facts.commit_limit_gb, 1)} GB` : null,
          t("RAM and page files together (commit in Windows)")],
        [t("Page file"), pageMode, pages.length ? pages.join("; ") : null],
        [t("Drives"), drives.length ? drives.join("; ") : null],
        ["Windows", os.name ? `${os.name}${os.version ? ` ${os.version}` : ""}` : null, os.build ? t`build ${os.build}` : null],
      );
      const parts = [ui.kv(rows)];
      const advice = data.recommended;
      if (advice) {
        parts.push(ui.card({
          tile: true, title: t`Recommended profile: "${advice.name}"`, icon: "sparkles",
          actions: ui.button({ label: t("Graphics"), icon: "sliders", size: "s", onClick: () => ctx.go("graphics") }),
        }, h("p", { class: "muted" }, advice.reason)));
      }
      factsBody.replaceChildren(...parts);
      factsShownAt = facts.read_at;
      const source = facts.source === "powershell" ? "PowerShell (Get-CimInstance)"
        : t`registry and Windows counters${facts.nvidia ? ", nvidia-smi" : ""}`;
      factsFoot.textContent = t`Source: ${source}. Read at ${fmt.time(facts.read_at)}.`;
    }

    async function loadFacts(refresh = false) {
      try {
        paintFacts(await api.get("/api/hardware/facts", { refresh: refresh ? 1 : null }, { signal: ctx.signal }));
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        factsBody.replaceChildren(ui.banner({ kind: "bad", title: t("Information not received"), text: err.message }));
      }
    }

    function paintSensors(sample) {
      if (!sensorNames) {
        return;
      }
      const why = (sample && sample.why) || {};
      const rows = sensorNames.map((s) => ({ ...s, why: sample ? (why[s.id] || null) : (s.why || t("data collection has not started yet")) }));
      const key = rows.map((r) => `${r.id}:${r.why || ""}`).join("|");
      if (key === sensorsKey) {
        return;
      }
      sensorsKey = key;
      sensorsBody.replaceChildren(...rows.map((row) => ui.field({
        label: row.name,
        hint: row.why ? null : row.source,
        control: row.why ? ui.unavailable(row.why, { title: t("No data") }) : ui.badge(t("running", 1), "ok"),
      })));
    }

    // ------------------------------------------------------------ live

    function onSample(sample) {
      latest = sample;
      add(sample);
      paintGame(sample);
      paintCores(sample);
      paintGpuExtra(sample);
      paintSensors(sample);
      schedule();
    }

    async function loadHistory() {
      try {
        const data = await api.get("/api/hardware/history", { seconds: KEEP }, { signal: ctx.signal });
        const before = samples;
        samples = [];
        for (const sample of data.samples || []) {
          add(sample);
        }
        for (const sample of before) {
          add(sample);
        }
        if (Array.isArray(data.sensors)) {
          sensorNames = data.sensors.map(({ id, name, source, why }) => ({ id, name, source, why }));
          sensorsKey = "";
        }
        chartsBanner.replaceChildren(...(data.sampling ? [] : [ui.banner({
          kind: "warn", title: t("No measurements"),
          text: t("The monitoring module is not running in this launcher: restart the launcher."),
        })]));
        if (data.latest) {
          onSample(data.latest);
        } else {
          paintSensors(null);
          paintGame(null);
          paintCores(null);
          paintGpuExtra(null);
          draw();
        }
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        chartsBanner.replaceChildren(ui.banner({ kind: "bad", title: t("Measurement history not received"), text: err.message }));
        if (!sensorNames) {
          sensorsBody.replaceChildren(ui.banner({ kind: "bad", title: t("Sensors not received"), text: err.message }));
        }
        draw();
      }
    }

    ctx.on("sample", onSample);
    ctx.on("connection", ({ state }) => {
      if (state === "open") {
        loadHistory();
      }
    });
    // The facts are read on the backend's own thread: when they change it says so ("changed"), the shell asks for the
    // state again, and the card is painted from it.
    ctx.on("state", (next) => {
      const part = next && next.hardware;
      if (part && part.facts && part.facts.read_at !== factsShownAt) {
        paintFacts({ facts: part.facts, recommended: part.recommended });
      }
    });

    paintGame(null);
    draw();
    loadHistory();
    loadFacts();
    loadProcesses();
    loadWarnings();
    loadLast();
    ctx.on("run", (run) => {
      if (!run || !run.busy) {
        loadLast();         // the start script saves the session before it ends
      }
    });
    ctx.every(5000, () => loadProcesses());
    ctx.every(15000, () => loadWarnings());

    return () => {
      if (frame) {
        cancelAnimationFrame(frame);
        frame = 0;
      }
      for (const item of cards) {
        item.chartEl.destroy();
      }
    };
  },
};
