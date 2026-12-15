// Cognac Launcher — page "Играть" (owner: HOME).
// The start of the game and what it is at: the hero with the one primary button (start, or stop while it runs), the
// console and PC profiles, the six stages of a start with the progress of the two shader stages, the live numbers of
// the run (the scene's FPS only: logos and menus are said to be what they are), the last measured run from the
// history, the picture the run makes, this PC, and the launcher's output. Everything shown comes from the backend
// (backend/runner.py and, through it, config.py and hardware.py); where there is no number the em dash says why.

import { t, pl } from "../i18n.js";

const CONSOLE_NAMES = { "series-s": "Series S", "series-x": "Series X" };
const CONSOLES = [
  { value: "series-s", label: "Series S",
    hint: t("Render 1280×720, output 1920×1080 through DLSS; needs about 27 GB of committable memory (RAM plus page file)") },
  { value: "series-x", label: "Series X",
    hint: t("Output 2560×1440, much heavier: about 34 GB of committable memory; a PC with 32 GB of RAM did not have enough") },
];
const SCALED_BY = {
  presenter: t("runtime (bicubic filter)"), system: "Windows", dxgi: "Windows (DXGI)", nobody: t("not needed (1:1)"),
};
const STAGE_WORDS = {
  done: t("done"), active: t("running"), pending: t("ahead"), skipped: t("not needed"), failed: t("error"),
  stopped: t("stopped"),
};
const STAGE_MARKS = { done: "check", skipped: "minus", failed: "x", stopped: "stop" };
const DEFAULT_STAGES = [
  { id: "check", title: t("Check", 1) }, { id: "build", title: t("Build") }, { id: "shaders", title: t("Shader cache") },
  { id: "pipelines", title: t("Shader build") }, { id: "start", title: t("Launch") }, { id: "run", title: t("Game") },
];
const DEFAULT_CAUSES = {
  pipelines: t("Shader build"), memory: t("Memory (page file)"), submitting_thread: t("Submit thread (CPU)"),
  card: t("Graphics card"), title: t("The game itself"),
};
const MENUS = t("Cutscenes and menus (not game FPS)");
const LOG_KEPT = 2000;
const CHART_SPAN = 120;
const BANNER_KINDS = { ok: "ok", warn: "warn", bad: "bad", info: "info" };

function known(value) {
  return typeof value === "number" && Number.isFinite(value);
}

function obj(value) {
  return value && typeof value === "object" && !Array.isArray(value) ? value : {};
}

/** The first number found at one of the dotted paths: pick(sample, "cpu_percent", "cpu.percent"). */
function pick(source, ...paths) {
  for (const path of paths) {
    let value = source;
    for (const part of path.split(".")) {
      value = value && typeof value === "object" ? value[part] : undefined;
    }
    if (known(value)) {
      return value;
    }
  }
  return null;
}

/** NVIDIA's own number of a driver from Windows' ("32.0.16.1074" is 610.74), as core.nvidia_driver says it. */
function nvidiaDriver(version) {
  const text = String(version || "");
  const parts = text.split(".");
  if (parts.length === 4) {
    const digits = parts.slice(-2).join("");
    if (/^\d{5,}$/.test(digits)) {
      return `${digits.slice(-5, -2)}.${digits.slice(-2)}`;
    }
  }
  return text || null;
}

/** The card a start uses, by name: NVIDIA's first (core.main_card). */
function mainCard(facts) {
  const cards = (obj(facts).gpus || []).filter((card) => card && typeof card.name === "string");
  const nvidia = cards.filter((card) => /nvidia|geforce/i.test(card.name));
  return (nvidia[0] || cards[0]) || null;
}

/** What makes the picture, in the launcher's one set of words (fmt.upscaler); null when nothing is known. */
function upscalerName(fmt, id) {
  return id ? fmt.upscaler(id) : null;
}

/** "Series S · DLSS «Качество» 1280×720 → 1920×1080 · до 30 кадров/с · без трассировки лучей" from config.describe. */
function summaryText(fmt, d) {
  if (!d) {
    return null;
  }
  const parts = [CONSOLE_NAMES[d.console] || d.console || fmt.DASH];
  const sizes = Array.isArray(d.render) && Array.isArray(d.output)
    ? `${fmt.resolution(d.render)} → ${fmt.resolution(d.output)}`
    : (Array.isArray(d.output) ? fmt.resolution(d.output) : "");
  const up = upscalerName(fmt, d.upscaler);
  parts.push([up ? up.charAt(0).toUpperCase() + up.slice(1) : null, sizes].filter(Boolean).join(" ") || fmt.DASH);
  if (d.dynamic_resolution) {
    parts.push(t("dynamic resolution"));
  }
  parts.push(Number(d.fps_cap) > 0 ? t`up to ${d.fps_cap} fps` : t("no frame limit"));
  parts.push(d.ray_tracing ? t("with ray tracing") : t("without ray tracing"));
  if (d.fullscreen === true) {
    parts.push(t("fullscreen"));
  }
  return parts.join(" · ");
}

/**
 * The console and PC profiles as the graphics module (backend/config.py) has them: the profiles from
 * GET /api/config/schema, the chosen ones, the recommended profile and the Series X warning from GET /api/config/state
 * (state.config is the fallback while that one loads).
 */
function configModel(schema, cfg, stateConfig, facts, hardwareRec) {
  const profiles = (Array.isArray(obj(schema).profiles) ? schema.profiles : [])
    .filter((p) => p && typeof p.id === "string")
    .map((p) => ({ id: p.id, name: String(p.name || p.id), hint: p.description || "", card: p.card || null }));
  const c = obj(cfg);
  const s = obj(stateConfig);
  const describe = obj(c.describe && Object.keys(c.describe).length ? c.describe : s.describe);
  const profileId = c.profile ?? s.profile ?? describe.profile_id ?? null;
  const consoleId = obj(c.options).console ?? describe.console ?? null;
  // The recommendation is the hardware module's (hardware.recommend: state.hardware.recommended, with its reason);
  // the graphics module's profile made for this card stands in while the PC's facts are not read yet.
  const rec = obj(hardwareRec);
  let recommended = null;
  let recommendedWhy = "";
  if (typeof rec.profile === "string" && profiles.some((p) => p.id === rec.profile)) {
    recommended = rec.profile;
    recommendedWhy = typeof rec.reason === "string" ? rec.reason : "";
  } else if (typeof c.recommended === "string") {
    recommended = c.recommended;
    recommendedWhy = t("Made for this graphics card.");
  } else {
    const card = mainCard(facts);
    const made = card ? profiles.find((p) => p.card && card.name.toLowerCase().includes(p.card.toLowerCase())) : null;
    recommended = made ? made.id : null;
    recommendedWhy = made ? t("Made for this graphics card.") : "";
  }
  const consoleInfo = obj(obj(c.availability).console);
  return {
    profiles,
    profileId: profileId === null ? null : String(profileId),
    profileName: c.profile_name || s.profile_name || describe.profile_name || null,
    consoleId,
    recommended,
    recommendedWhy,
    seriesXWarning: typeof consoleInfo.series_x_warning === "string" ? consoleInfo.series_x_warning : null,
  };
}

export default {
  id: "home",
  title: t("Play"),
  icon: "play",
  order: 10,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    const model = {
      state: ctx.state() || {},
      run: null,
      status: null,
      preflight: null,
      preflightError: null,
      history: null,
      historyError: null,
      sample: null,
      lines: [],
      logSeq: 0,
      dismissed: null,
      points: [],
      lastEnded: null,
      schema: null,
      cfg: null,
      cfgError: null,
    };
    /** What a start runs, in one line: the summary lines of the one who described it (backend/config.py, or the
     *  Cognac package's own adapter, which says nothing of ray tracing), else the short form. */
    const describeLine = (d) => (Array.isArray(d && d.summary) && d.summary.length
      ? [...d.summary, ...(d.ray_tracing === false ? [t("without ray tracing")] : [])].join(" · ")
      : summaryText(fmt, d));
    const runnerSlice = () => obj(model.state.runner);
    /** A Cognac package is the active runtime: it keeps its settings itself (the page "Графика"), so the two
     *  pickers here, which change the settings of the script runtime, would change nothing of its start. */
    const cognacPackage = () => obj(obj(model.state.runtimes).active).adapter === "cognac-package";
    const runnerLoaded = () => {
      const modules = obj(obj(model.state.app).modules);
      return modules.runner === undefined ? Object.keys(runnerSlice()).length > 0 : modules.runner === "ok";
    };
    const canRun = () => obj(model.state.app).can_run !== false;
    const busy = () => Boolean(model.run && model.run.busy);
    model.run = runnerSlice().run || null;
    model.status = runnerSlice().status || null;
    model.lastEnded = model.run && model.run.ended_at;

    // ---------------------------------------------------------------- hero

    const art = h("img", { class: "home-hero__art", src: "/img/banner.svg", alt: "", decoding: "async" });
    const summaryEl = h("p", { class: "home-hero__summary" });
    const playBtn = ui.button({ label: t("PLAY"), icon: "play", kind: "primary", size: "xl",
      class: "home-hero__play", onClick: () => play(false) });
    const stopBtn = ui.button({ label: t("STOP"), icon: "stop", kind: "danger-solid", size: "xl",
      class: "home-hero__play", onClick: () => stop() });
    stopBtn.hidden = true;
    const consoleSelect = ui.select({ options: CONSOLES, ariaLabel: t("Console profile"), placeholder: t("Not selected"),
      onChange: (value) => choose({ console: value }) });
    const profileSelect = ui.select({ options: [], ariaLabel: t("PC profile"), placeholder: t("No profiles"),
      onChange: (value) => choose({ profile: value }) });
    const pickerNote = h("p", { class: "home-hero__note", hidden: true });
    const prepareBtn = ui.button({ label: t("Prepare shaders"), icon: "layers", kind: "secondary",
      title: t("Translate shaders and build pipelines ahead of time, without launching the game"), onClick: () => play(true) });
    const goodBtn = ui.button({ label: t("Last working profile"), icon: "history", kind: "ghost",
      onClick: () => restoreGood() });
    goodBtn.hidden = true;
    const graphicsBtn = ui.button({ label: t("Graphics settings"), icon: "sliders", kind: "ghost",
      onClick: () => ctx.go("graphics") });

    const settingsBtn = ui.button({ label: t("Graphics settings"), icon: "sliders", kind: "secondary", size: "l",
      title: "Профиль, разрешение, апскейлер и лимит кадров запуска — на странице «Графика»",
      onClick: () => ctx.go("graphics") });
    settingsBtn.hidden = true;

    const picker = (label, control) => {
      const id = ui.uid("home-pick");
      control.setAttribute("aria-labelledby", id);
      control.removeAttribute("aria-label");
      return h("div", { class: "home-pick" }, h("span", { class: "home-pick__label", id }, label), control);
    };

    const pickers = h("div", { class: "home-hero__pickers" },
      picker(t("Console profile"), consoleSelect),
      picker(t("PC profile"), profileSelect));
    const hero = h("section", { class: "home-hero", "aria-labelledby": "home-title" },
      art,
      h("div", { class: "home-hero__scrim", "aria-hidden": "true" }),
      h("div", { class: "home-hero__content" },
        h("img", { class: "home-hero__wordmark", src: "/img/wordmark.svg", alt: "COGNAC", decoding: "async" }),
        h("p", { class: "home-hero__eyebrow" }, "Grand Theft Auto VI · Xbox Series S/X"),
        h("h1", { class: "home-hero__title", id: "home-title" }, t("Launch your copy of the game")),
        summaryEl,
        h("p", { class: "home-hero__note home-hero__unofficial" },
          t("Unofficial project: COGNAC is not affiliated with or endorsed by the game's publisher.")),
        h("div", { class: "home-hero__actions" },
          h("div", { class: "home-hero__primary" }, playBtn, stopBtn), settingsBtn, pickers),
        pickerNote,
        h("div", { class: "home-hero__secondary" }, prepareBtn, goodBtn, graphicsBtn)));

    function applyArt() {
      const look = obj(model.state.appearance);
      const url = look.background === "image" && typeof look.background_url === "string"
        && /^\/[A-Za-z0-9/_.?=&%-]*$/.test(look.background_url) ? look.background_url : "/img/banner.svg";
      if (art.getAttribute("src") !== url) {
        art.src = url;
      }
      hero.classList.toggle("home-hero--photo", url !== "/img/banner.svg");
    }
    art.addEventListener("error", () => {
      if (art.getAttribute("src") !== "/img/banner.svg") {
        art.src = "/img/banner.svg";
        hero.classList.remove("home-hero--photo");
      }
    });

    // ---------------------------------------------------------------- banners above the stages

    const bannerSlot = h("div", { class: "home-banners" });

    // ---------------------------------------------------------------- the stages

    const stageList = h("ol", { class: "home-stages", "aria-label": t("Launch stages") });
    const bar = ui.progress({ size: "l" });
    const metaRow = h("div", { class: "home-run-meta" });
    const verdictSlot = h("div", { class: "home-verdict" });
    const stagesCard = ui.card({ title: t("Launch"), icon: "activity", class: "home-run" },
      stageList, bar, metaRow, verdictSlot);

    // ---------------------------------------------------------------- live numbers

    const live = {
      fps: ui.stat({ label: t("Scene FPS now"), unit: t("fps"), size: "xl", tone: "gradient", icon: "gauge",
        why: t("Game not running") }),
      frame: ui.stat({ label: t("Frame"), unit: t("ms"), icon: "clock", why: t("No data") }),
      draws: ui.stat({ label: t("Draw calls"), icon: "layers", why: t("No data") }),
      thread: ui.stat({ label: t("Submit thread (CPU)"), unit: t("ms"), icon: "cpu", why: t("No data") }),
      card: ui.stat({ label: t("GPU load"), unit: "%", icon: "gpu", why: t("No data") }),
      queued: ui.stat({ label: t("Shaders in queue"), icon: "layers", why: t("No data") }),
      commit: ui.stat({ label: t("Free to commit"), icon: "memory", why: t("No data") }),
      ram: ui.stat({ label: t("Free RAM"), icon: "memory", why: t("No data") }),
      vram: ui.stat({ label: t("Video memory"), icon: "gpu", why: t("No data") }),
    };
    const fpsChart = ui.chart({ height: "11rem", unit: t("fps"), xSpan: CHART_SPAN, yMin: 0, legend: false,
      label: t("Scene FPS over the last two minutes"), emptyText: t("No scene frames yet"),
      series: [{ name: t("Scene FPS"), color: "accent", points: [] }] });
    const liveNote = h("p", { class: "home-live__note" });
    const liveSection = ui.section({ title: t("In game now"), description: t("The game's own numbers, once a second from its ")
      + t("status file. FPS is the game scene's only: cutscenes and menus are drawn separately and do not show the game's FPS. ")
      + t("Committable memory is RAM plus the page file (commit in Windows)."),
    class: "home-live" },
    ui.card({},
      h("div", { class: "home-live__top" }, live.fps, h("div", { class: "home-live__chart" }, fpsChart)),
      liveNote,
      ui.grid({ min: "12rem" }, live.frame, live.thread, live.card, live.draws, live.queued, live.commit, live.ram,
        live.vram)));
    liveSection.hidden = true;

    // ---------------------------------------------------------------- last measured run

    const lastBody = h("div", { class: "home-last" }, ui.skeleton({ lines: 4 }));
    const lastSection = ui.section({ title: t("Last measurement"),
      description: t("Game scene frames of the last launch that reached it: cutscenes and menus do not count.") },
    ui.card({}, lastBody));

    // ---------------------------------------------------------------- picture

    const pictureBody = h("div", { class: "home-picture" });
    const pictureCard = ui.card({ title: t("Picture"), icon: "monitor" }, pictureBody);

    // ---------------------------------------------------------------- this PC

    const pcBody = h("div", { class: "home-pc" }, ui.skeleton({ lines: 4 }));
    const pcCard = ui.card({ title: t("This PC"), icon: "cpu", actions: ui.iconButton({ icon: "activity",
      label: t("Open monitoring"), onClick: () => ctx.go("monitor") }) }, pcBody);

    // ---------------------------------------------------------------- the output

    const logBox = ui.logView({ max: LOG_KEPT, label: t("Launch log"),
      empty: t("The launch script's output will appear here.") });
    const toEndBtn = ui.button({ label: t("To the end"), icon: "arrow-down", kind: "ghost", size: "s",
      onClick: () => {
        logBox.scrollTop = logBox.scrollHeight;
      } });
    const copyBtn = ui.button({ label: t("Copy", 1), icon: "copy", kind: "ghost", size: "s", onClick: copyLog });
    const openLogBtn = ui.button({ label: t("Game log"), icon: "file-text", kind: "ghost", size: "s",
      title: t("Open this launch's log in a text editor"),
      onClick: () => api.post("/api/runner/open-log", {}).then((answer) => {
        if (answer && answer.preview) {
          ctx.toast(t`Preview mode: ${answer.would_open} would have opened`, "info");
        }
      }) });
    openLogBtn.hidden = true;
    const logCard = ui.card({ title: t("Launch log"), icon: "terminal", class: "home-log",
      actions: h("div", { class: "row home-log__actions" }, openLogBtn, copyBtn, toEndBtn) }, logBox);
    logBox.addEventListener("scroll", () => {
      const atEnd = logBox.scrollHeight - logBox.scrollTop - logBox.clientHeight < 24;
      toEndBtn.setDisabled(atEnd);
    });

    el.append(
      hero,
      bannerSlot,
      stagesCard,
      h("div", { class: "home-grid" },
        h("div", { class: "home-grid__main" }, liveSection, lastSection, logCard),
        h("div", { class: "home-grid__side" }, pictureCard, pcCard)),
    );

    // ---------------------------------------------------------------- actions

    async function play(prepareOnly) {
      if (!prepareOnly && busy()) {
        return stop();
      }
      if (prepareOnly) {
        const ok = await ctx.confirm({
          title: t("Prepare shaders?"),
          text: t("The launch script will translate the shaders and build the pipelines that previous launches drew with, and ")
            + t("stop without launching the game. The first time takes a few minutes, then seconds."),
          confirmLabel: t("Prepare"), icon: "layers",
        });
        if (!ok) {
          return undefined;
        }
      }
      const answer = await api.post("/api/runner/play", { prepare_only: prepareOnly });
      if (answer && answer.preview) {
        showPreview(answer, prepareOnly);
        return undefined;
      }
      if (answer && answer.run) {
        model.status = null;
        model.points = [];
        model.dismissed = null;
        applyRun(answer.run);
      }
      return undefined;
    }

    function showPreview(answer, prepareOnly) {
      const words = (answer.would_run || []).map((word) => (/\s/.test(word) ? `"${word}"` : word)).join(" ");
      ui.modal({
        title: prepareOnly ? t("Preparation was not started") : t("The game was not launched"),
        icon: "info",
        body: [
          h("p", {}, t("The launcher is open in preview mode (--no-run): nothing is launched. Here is the command it ")
            + t("would have run:")),
          // The dialog lives outside .page-home, so the page's CSS does not reach it: tokens through the CSSOM.
          h("pre", { class: "mono selectable", style: {
            whiteSpace: "pre-wrap", overflowWrap: "anywhere", padding: "var(--s-3) var(--s-4)",
            border: "1px solid var(--line)", borderRadius: "var(--r-s)", background: "var(--well)",
            fontSize: "var(--text-s)",
          } }, words),
          answer.describe ? h("p", { class: "muted" }, describeLine(answer.describe)) : null,
        ],
        actions: [{ label: t("Close"), kind: "primary", value: true, autofocus: true }],
        size: "l",
      }).open();
    }

    async function stop() {
      const run = model.run;
      if (!run || !run.busy) {
        return;
      }
      const prepare = run.kind === "prepare";
      const inGame = run.stage === "run";
      const grace = Math.round(runnerSlice().stop_grace_s || 20);
      const ok = await ctx.confirm({
        title: prepare ? t("Stop shader preparation?") : t("Stop the game?"),
        text: prepare
          ? t("The preparation process will be ended at once. The next launch will finish the preparation itself.")
          : inGame
            ? t("The launcher will ask the game window to close, like its own close button: the game will save the pipeline ")
              + t`cache and exit. If it is still open after ${grace} s, the process will be ended `
              + t("forcibly, and some of the shaders built during the session may not be saved.")
            : t("The game has not opened yet: the launch script will be stopped at once."),
        danger: true,
        confirmLabel: t("Stop"),
        icon: "stop",
      });
      if (!ok) {
        return;
      }
      const answer = await api.post("/api/runner/stop", {});
      if (answer && answer.run) {
        applyRun(answer.run);
      }
    }

    async function postConfig(attempts) {
      let lastErr = null;
      for (const [path, body] of attempts) {
        try {
          return await api.post(path, body);
        } catch (err) {
          if (err && (err.status === 404 || err.status === 405)) {
            lastErr = err;
            continue;
          }
          throw err;
        }
      }
      throw new Error(lastErr && lastErr.status === 404
        ? t("The \"Graphics\" section does not take this choice here yet: open it and choose there.")
        : (lastErr ? lastErr.message : t("Could not save the choice.")));
    }

    async function choose(change) {
      let answer;
      if ("console" in change) {
        answer = await postConfig([["/api/config/option", { id: "console", value: change.console }]]);
      } else {
        answer = await postConfig([["/api/config/profile", { id: change.profile }]]);
      }
      if (answer && typeof answer === "object" && answer.options) {
        model.cfg = answer;
      }
      await loadPreflight();
    }

    async function restoreGood() {
      const good = runnerSlice().last_good;
      if (!good) {
        return;
      }
      const when = good.when ? fmt.date(good.when) : (good.when_text || fmt.DASH);
      const ok = await ctx.confirm({
        title: t("Restore the last working profile?"),
        text: t`The settings of the launch on ${when}${good.profile_name ? t` (profile "${good.profile_name}")` : ""}, which `
          + t`reached the game${good.note ? `: ${good.note}` : ""}. The current graphics settings will be replaced.`,
        confirmLabel: t("Restore"), icon: "history",
      });
      if (!ok) {
        return;
      }
      const answer = await api.post("/api/runner/restore-last-good", {});
      if (answer && answer.restored) {
        const skipped = Array.isArray(answer.skipped) ? answer.skipped : [];
        ctx.toast(skipped.length ? t`Settings restored, except: ${skipped.join(" ")}`
          : t("The settings of the last working launch are restored."), skipped.length ? "warn" : "ok",
        { timeout: skipped.length ? 12000 : 5000 });
        await ctx.refresh();
        await Promise.all([loadPreflight(), loadConfig()]);
      } else if (answer) {
        ctx.toast(answer.message || t("The profile was not restored automatically."), "warn", { timeout: 9000 });
      }
    }

    async function copyLog() {
      const text = model.lines.join("\n");
      if (!text) {
        ctx.toast(t("The log is empty."), "info");
        return;
      }
      try {
        await navigator.clipboard.writeText(text);
      } catch (_err) {
        const area = h("textarea", { class: "visually-hidden", "aria-hidden": "true" });
        area.value = text;
        document.body.append(area);
        area.select();
        const done = document.execCommand("copy");
        area.remove();
        if (!done) {
          throw new Error(t("The clipboard is not available: select the log text and press Ctrl+C."));
        }
      }
      ctx.toast(t`Copied: ${fmt.count(model.lines.length, ...pl("line|lines"))}.`, "ok");
    }

    // ---------------------------------------------------------------- rendering

    function renderHero() {
      const run = model.run;
      const isBusy = busy();
      const runnerOk = runnerLoaded();
      playBtn.hidden = isBusy;
      stopBtn.hidden = !isBusy;
      const slice = runnerSlice();
      let playWhy = "";
      if (!runnerOk) {
        playWhy = t("The launch section did not load.");
      } else if (slice.other_game) {
        playWhy = t("The game is already running, not from this window.");
      } else if (slice.game_dir_set === false) {
        playWhy = t("The game folder is not selected.");
      } else if (slice.game_exe_present === false) {
        playWhy = t("The game folder has no game_scarlett_master.exe.");
      }
      playBtn.setDisabled(Boolean(playWhy));
      playBtn.title = playWhy || (canRun() ? t("Launch the game with the selected profiles")
        : t("Preview mode: shows the command, launches nothing"));
      prepareBtn.setDisabled(Boolean(playWhy) || isBusy);
      if (isBusy) {
        const stopping = run.stop;
        let label = run.kind === "prepare" ? t("STOP PREPARATION") : t("STOP");
        if (stopping) {
          const grace = Number(stopping.grace_s) || 0;
          const left = grace > 0 ? Math.max(0, Math.ceil(grace - (Date.now() / 1000 - stopping.requested_at))) : 0;
          label = stopping.phase === "forcing" ? t("FINISHING…") : (left > 0 ? t`CLOSING… ${left} s` : t("STOPPING…"));
        }
        stopBtn.setLabel(label);
        stopBtn.setDisabled(Boolean(stopping));
      }
      const lock = isBusy || !runnerOk;
      consoleSelect.setDisabled(lock);
      profileSelect.setDisabled(lock || !profileSelect.dataset.ready);
      const pack = cognacPackage();
      pickers.hidden = pack;
      settingsBtn.hidden = !pack;
      graphicsBtn.hidden = pack;
      const good = pack ? null : slice.last_good;     // (what it gives back are the script runtime's settings)
      goodBtn.hidden = !good;
      goodBtn.setDisabled(isBusy);
      if (good) {
        goodBtn.title = `${good.when ? fmt.date(good.when) : (good.when_text || "")}`
          + `${good.profile_name ? ` · ${good.profile_name}` : ""}${good.note ? ` · ${good.note}` : ""}`;
      }
      const d = isBusy && run && run.describe ? run.describe : (model.preflight && model.preflight.describe);
      const words = describeLine(d);
      ui.clear(summaryEl);
      ui.append(summaryEl,
        isBusy && run && run.describe ? h("span", { class: "home-hero__now" }, t("Now: ")) : null,
        words || (model.preflightError ? t`Could not get the settings: ${model.preflightError}`
          : (model.preflight && model.preflight.describe_error) || t("Loading launch settings…")));
      summaryEl.classList.toggle("is-muted", !words);
    }

    function renderPickers() {
      if (cognacPackage()) {
        pickerNote.hidden = true;
        renderHero();
        return;
      }
      const facts = model.preflight && model.preflight.facts;
      const cm = configModel(model.schema, model.cfg, model.state.config, facts,
        obj(model.state.hardware).recommended);
      consoleSelect.setOptions(CONSOLES.map((item) => ({
        ...item,
        hint: item.value === "series-x" && cm.seriesXWarning ? `${item.hint}. ${cm.seriesXWarning}` : item.hint,
      })));
      consoleSelect.setValue(cm.consoleId);
      if (cm.profiles.length) {
        profileSelect.setOptions(cm.profiles.map((p) => ({
          value: p.id,
          label: p.id === cm.recommended ? t`${p.name} · recommended` : p.name,
          hint: [p.id === cm.recommended ? cm.recommendedWhy : "", p.hint].filter(Boolean).join(" "),
        })));
        profileSelect.setValue(cm.profileId);
        profileSelect.dataset.ready = "1";
        pickerNote.hidden = true;
      } else {
        profileSelect.setOptions(cm.profileId ? [{ value: cm.profileId, label: cm.profileName || cm.profileId }] : []);
        profileSelect.setValue(cm.profileId);
        delete profileSelect.dataset.ready;
        pickerNote.hidden = false;
        pickerNote.textContent = model.cfgError
          ? t`Profiles did not load: ${model.cfgError}`
          : t("The profile list is loading from the \"Graphics\" section…");
      }
      renderHero();
    }

    function renderBanners() {
      const items = [];
      const slice = runnerSlice();
      if (!runnerLoaded()) {
        items.push(ui.banner({ kind: "bad", title: t("Launch not available"),
          text: t("The part of the launcher that launches the game (runner) did not load: the reason is in the red banner above.") }));
      }
      if (slice.other_game) {
        const other = slice.other_game;
        items.push(ui.banner({ kind: "warn", title: t("The game is already running, not from this launcher window"),
          text: t`Process ${other.pid}, stage "${other.phase || fmt.DASH}", running `
            + t`${fmt.durationMs(other.uptime_ms)}. A new launch is possible when it closes. It cannot be stopped `
            + t("from here: close its window.") }));
      }
      const runtimes = model.state.runtimes;
      const runtime = runtimes ? runtimes.active : undefined;
      const toSettings = () => ui.button({ label: t("Settings"), icon: "settings", size: "s", onClick: () => ctx.go("settings") });
      if (runtimes && !runtime) {
        items.push(ui.banner({ kind: "warn", title: t("No runtime is selected"),
          text: t("Settings → Runtime: add the folder of a Cognac package (or its Cognac.exe), or scan for one."),
          actions: toSettings() }));
      } else if (runtime && runtime.status === "unsupported") {
        items.push(ui.banner({ kind: "bad", title: t`The runtime cannot start the game: ${runtime.label}`,
          text: (runtime.problems || []).map((p) => [p.text, p.fix].filter(Boolean).join(" ")).join(" "),
          actions: toSettings() }));
      } else if (runtime && runtime.status === "partial") {
        items.push(ui.banner({ kind: "info", title: t`Runtime: ${runtime.label} (${runtime.status_text})`,
          text: (runtime.limits || []).join(" "), actions: toSettings() }));
      }
      if (runnerLoaded() && slice.game_dir_set === false) {
        items.push(ui.banner({ kind: "warn", title: t("Game folder not selected"),
          text: t("Choose the folder that holds game_scarlett_master.exe of your copy of the game. The launcher does not download the game."),
          actions: ui.button({ label: t("Settings"), icon: "settings", size: "s", onClick: () => ctx.go("settings") }) }));
      } else if (runnerLoaded() && slice.game_exe_present === false) {
        items.push(ui.banner({ kind: "warn", title: t("The game folder has no game_scarlett_master.exe"),
          text: t("Choose the folder that holds the executable of your copy of the game."),
          actions: ui.button({ label: t("Settings"), icon: "settings", size: "s", onClick: () => ctx.go("settings") }) }));
      }
      const pre = model.preflight;
      if (pre && !busy()) {
        for (const warning of pre.warnings || []) {
          items.push(ui.banner({ kind: "warn", text: warning.text }));
        }
      }
      if (model.preflightError) {
        items.push(ui.banner({ kind: "bad", title: t("Could not check readiness to launch"),
          text: model.preflightError }));
      }
      bannerSlot.replaceChildren(...items);
    }

    function stageItem(stage, index) {
      const state = stage.state || "pending";
      const markIcon = STAGE_MARKS[state];
      return h("li", { class: "home-stage", "data-state": state, "aria-current": state === "active" ? "step" : null },
        h("span", { class: "home-stage__mark", "aria-hidden": "true" },
          markIcon ? ctx.icon(markIcon) : h("span", { class: "home-stage__index" }, String(index + 1))),
        h("span", { class: "home-stage__text" },
          h("span", { class: "home-stage__title" }, stage.title),
          h("span", { class: "home-stage__state" }, STAGE_WORDS[state] || state)));
    }

    function renderStages() {
      const run = model.run;
      const stages = run && Array.isArray(run.stages) ? run.stages
        : (runnerSlice().stages || DEFAULT_STAGES).map((s) => ({ ...s, state: "pending" }));
      stageList.replaceChildren(...stages.map(stageItem));
      // the bar
      if (!run) {
        bar.set({ label: t("Ready to launch"), value: 0, text: "", tone: "quiet" });
      } else if (run.busy) {
        const p = run.progress;
        if (run.stop) {
          bar.set({ label: run.stop.phase === "forcing" ? t("The process is finishing") : t("The game window is closing"),
            value: null, done: null, total: null, text: "", tone: "warn" });
        } else if (p && known(p.total) && p.total > 0) {
          const left = known(p.left_s) && p.done < p.total ? t`, ≈ ${fmt.duration(p.left_s)} left` : "";
          bar.set({ label: t`${run.stage_title || ""}: ${fmt.int(p.done)} of ${fmt.int(p.total)}`, value: null,
            done: p.done, total: p.total, text: `${fmt.num(p.percent, 0)} %${left}`, tone: null });
        } else if (p && known(p.done)) {
          bar.set({ label: t`${run.stage_title || ""}: ${fmt.count(p.done, ...pl("shader|shaders"))} in cache`,
            value: null, done: null, total: null, text: "", tone: null });
        } else if (run.stage === "run") {
          bar.set({ label: t("Game running"), value: 1, done: null, total: null, tone: "ok",
            text: model.status ? t`running ${fmt.durationMs(model.status.uptime_ms)}` : "" });
        } else {
          bar.set({ label: run.stage_note || t("The launch script is running…"), value: null, done: null, total: null,
            text: "", tone: null });
        }
      } else {
        const tone = run.tone === "bad" ? "bad" : (run.fine ? "ok" : "quiet");
        bar.set({ label: run.kind === "prepare" ? t("Preparation finished") : t("Launch finished"), value: 1, done: null,
          total: null, text: run.ended_at ? fmt.time(run.ended_at, false) : "", tone });
      }
      // the line under it
      const meta = [];
      if (run) {
        meta.push(h("span", {}, ctx.icon("clock"), run.busy ? t(1)`running ${fmt.clock(run.elapsed_s + clockDrift(run))}`
          : t`ran ${fmt.duration(run.elapsed_s)}`));
        if (run.kind === "prepare") {
          meta.push(ui.chip({ label: t("preparation only"), icon: "layers" }));
        }
        if (run.profile && run.profile.name) {
          meta.push(h("span", {}, ctx.icon("sliders"), run.profile.name));
        }
        if (run.pid) {
          meta.push(h("span", { class: "mono" }, `PID ${run.pid}`));
        }
        if (run.picture && run.picture.cushion_mb && run.picture.cushion_mb !== "0") {
          meta.push(h("span", { title: t("Committed memory (RAM plus page file) reserved by the script in advance and ")
            + t("handed to the game as needed") },
            ctx.icon("memory"), t`committed memory headroom ${fmt.mb(Number(run.picture.cushion_mb))}`));
        }
      } else {
        meta.push(h("span", { class: "muted" }, t("There have been no launches in this launcher session yet.")));
      }
      metaRow.replaceChildren(...meta);
      // the verdict
      verdictSlot.replaceChildren();
      if (run && !run.busy && run.verdict_text && model.dismissed !== run.started_at) {
        const extra = [];
        if (run.error_line) {
          extra.push(h("p", { class: "mono selectable home-verdict__line" }, run.error_line));
        }
        if (run.memory_report) {
          extra.push(h("pre", { class: "mono selectable home-verdict__report" }, run.memory_report));
        }
        verdictSlot.append(ui.banner({
          kind: BANNER_KINDS[run.tone] || "info",
          title: run.kind === "prepare" ? t("Shader preparation") : t("Launch result"),
          text: [h("p", {}, run.verdict_text), ...extra],
          onClose: () => {
            model.dismissed = run.started_at;
          },
        }));
      }
      openLogBtn.hidden = !((run && run.log_path) || (model.history && model.history.runs
        && model.history.runs[0] && model.history.runs[0].log_path));
    }

    let receivedAt = Date.now();
    function clockDrift(run) {
      return run && run.busy ? Math.max(0, (Date.now() - receivedAt) / 1000) : 0;
    }

    function setStat(stat, value, extra = {}) {
      stat.set({ value, ...extra });
    }

    function renderLive() {
      const run = model.run;
      const status = model.status;
      const show = Boolean(run && run.busy && run.kind === "play" && (run.stage === "run" || status));
      liveSection.hidden = !show;
      if (!show) {
        return;
      }
      if (!status) {
        for (const stat of Object.values(live)) {
          stat.set({ value: null, why: t("Waiting for the game's first status file") });
        }
        liveNote.textContent = t("The game is starting: the numbers will appear when it writes its status file.");
        return;
      }
      const view = obj(status.view);
      const now = obj(status.now);
      const memory = obj(status.memory);
      const pipelines = obj(status.pipelines);
      const scene = obj(status.scene);
      if (!view.first_frame) {
        setStat(live.fps, null, { why: t`No first frame yet (stage "${status.phase || fmt.DASH}")` });
      } else if (view.frame_stale_s) {
        setStat(live.fps, null, { why: t`No new frame for ${fmt.num(view.frame_stale_s, 1)} s`, tone: "gradient" });
      } else if (view.scene) {
        setStat(live.fps, fmt.fps(view.scene_fps), {
          hint: known(scene.fps_average) ? t`scene average ${fmt.fps(scene.fps_average)}, worst 1 % `
            + `${fmt.fps(scene.fps_1_percent_low)}` : t("the scene has just started"),
        });
      } else {
        setStat(live.fps, null, { why: MENUS });
      }
      setStat(live.frame, known(now.frame_ms) ? fmt.num(now.frame_ms, now.frame_ms < 10 ? 1 : 0) : null,
        { why: t("No data"), hint: view.scene ? t("game scene") : t("cutscenes and menus") });
      setStat(live.thread, known(now.submitting_thread_ms) ? fmt.num(now.submitting_thread_ms, 1) : null,
        { why: t("No data"), hint: t("one CPU thread's time per frame") });
      setStat(live.card, known(now.card_busy_percent) ? fmt.num(now.card_busy_percent, 0) : null, { why: t("No data") });
      setStat(live.draws, known(now.draws) ? fmt.int(now.draws) : null, { why: t("No data") });
      setStat(live.queued, known(pipelines.queued) ? fmt.int(pipelines.queued) : null, {
        why: t("No data"),
        hint: known(pipelines.made) ? t`built ${fmt.int(pipelines.made)}` : "",
        tone: known(pipelines.queued) && pipelines.queued > 0 ? "warn" : null,
      });
      const commitLeft = memory.commit_left_mb;
      setStat(live.commit, known(commitLeft) ? fmt.gb(commitLeft, 1).replace(/\s?ГБ$/, "") : null, {
        unit: t("GB"), why: t("No data"),
        hint: known(memory.commit_cushion_mb) && memory.commit_cushion_mb > 0
          ? t`+ headroom ${fmt.gb(memory.commit_cushion_mb, 1)}` : "",
        tone: known(commitLeft) && commitLeft < 1536 ? "bad" : (known(commitLeft) && commitLeft < 4096 ? "warn" : null),
      });
      setStat(live.ram, known(memory.physical_free_mb) ? fmt.gb(memory.physical_free_mb, 1).replace(/\s?ГБ$/, "") : null, {
        unit: t("GB"), why: t("No data"),
        hint: known(memory.working_set_mb) ? t`the game holds ${fmt.gb(memory.working_set_mb, 1)}` : "",
        tone: known(memory.physical_free_mb) && memory.physical_free_mb < 2048 ? "warn" : null,
      });
      const vramUsed = memory.card_used_mb;
      const vramBudget = memory.card_budget_mb;
      setStat(live.vram, known(vramUsed) ? fmt.gb(vramUsed, 1).replace(/\s?ГБ$/, "") : null, {
        unit: known(vramBudget) ? t`of ${fmt.gb(vramBudget, 1)}` : t("GB"), why: t("No data"),
        tone: known(vramUsed) && known(vramBudget) && vramUsed > vramBudget * 0.95 ? "warn" : null,
      });
      const longFrames = obj(obj(status.long_frames).by_cause);
      const counted = Object.entries(longFrames).filter(([, n]) => known(n) && n > 0);
      const causes = runnerSlice().causes || DEFAULT_CAUSES;
      liveNote.textContent = t`Running ${fmt.durationMs(status.uptime_ms)}, stage "${status.phase || fmt.DASH}".`
        + (counted.length ? t` Long frames: ${counted.map(([k, n]) => {
          const name = String(causes[k] || k);
          return `${name.charAt(0).toLowerCase()}${name.slice(1)} — ${fmt.int(n)}`;
        }).join(", ")}.` : "");
    }

    function pushPoint(status) {
      const view = obj(status.view);
      const t = Date.now() / 1000;
      model.points.push([t, view.scene && known(view.scene_fps) && !view.frame_stale_s ? view.scene_fps : null]);
      while (model.points.length && model.points[0][0] < t - CHART_SPAN - 5) {
        model.points.shift();
      }
      fpsChart.update({ series: [{ name: t("Scene FPS"), color: "accent", points: model.points.slice() }] });
    }

    function renderPicture() {
      const run = model.run;
      const status = model.status;
      // (With a Cognac package active, a picture measured by another runtime is not the last of this one.)
      const pack = cognacPackage();
      const last = model.history && model.history.runs ? model.history.runs.find((r) => r.picture
        && (!pack || String(r.profile_id || "").startsWith("cognac-"))) : null;
      let picture = null;
      let source = "";
      if (run && run.busy && status && status.picture) {
        picture = status.picture;
        source = t("Now, from the game's data");
      } else if (last) {
        picture = last.picture;
        source = t`Last launch, ${fmt.date(last.when)}`;
      }
      const mark = run && run.picture ? run.picture : null;
      const describe = model.preflight && model.preflight.describe;
      pictureBody.replaceChildren();
      if (picture) {
        const scaled = picture.scaled_by;
        const rows = [
          [t("Window"), fmt.resolution(picture.window)],
          [t("Output"), fmt.resolution(picture.output)],
          [t("Render"), fmt.resolution(picture.render),
            known(picture.render_scale) ? t`scale ${fmt.num(picture.render_scale, 3, { trim: true })}` : null],
          [t("Scaling"), upscalerName(fmt, picture.upscaler)],
          [t("Who scales"), scaled ? (SCALED_BY[scaled] || scaled) : null],
        ];
        if (Array.isArray(picture.shown)) {
          rows.push([t("Shown"), fmt.resolution(picture.shown),
            Array.isArray(picture.shown_at) ? t`with an offset of ${picture.shown_at[0]}, ${picture.shown_at[1]}` : null]);
        }
        pictureBody.append(h("p", { class: "home-picture__source" }, source), ui.kv(rows));
        if (scaled === "system" || scaled === "dxgi") {
          pictureBody.append(ui.chip({ label: t("Windows stretches the picture, not the runtime"), icon: "alert", tone: "warn",
            title: t("The swap chain size did not match the window: Windows stretches the frame itself, softer than the runtime's filter.") }));
        }
        if (picture.upscaler === "stretch") {
          pictureBody.append(ui.chip({ label: t("Without DLSS: jagged edges"), icon: "alert", tone: "warn",
            title: t("Without DLSS the picture is simply stretched: there is no anti-aliasing.") }));
        }
      } else if (mark || describe) {
        const d = mark ? {
          output: mark.output, render: mark.render, upscaler: mark.upscaler, scale: Number(mark.scale),
        } : { output: describe.output, render: describe.render, upscaler: describe.upscaler,
          words: describe.upscaler_text, scale: describe.render_scale };
        let from = t("From the selected settings: the game has not been launched yet");
        if (mark) {
          from = t("According to the launch script");
        } else if (pack) {
          from = "Следующий запуск — по настройкам страницы «Графика»";
        }
        pictureBody.append(h("p", { class: "home-picture__source" }, from),
        ui.kv([
          [t("Output"), !d.output && pack ? "размер выбирает игра" : fmt.resolution(d.output)],
          [t("Render"), !d.render && pack ? "размер выбирает игра" : fmt.resolution(d.render),
            known(d.scale) ? t`scale ${fmt.num(d.scale, 3, { trim: true })}` : null],
          [t("Scaling"), d.words || upscalerName(fmt, d.upscaler)],
          [t("Window"), describe && describe.fullscreen === true ? t("fullscreen (borderless)")
            : (describe && describe.fullscreen === false ? t("windowed") : null)],
        ]));
      } else {
        pictureBody.append(ui.emptyState({ icon: "monitor", compact: true, title: t("No picture data"),
          text: t("The sizes will appear when the \"Graphics\" section describes the settings or after the first launch.") }));
      }
      const aa = (picture && picture.upscaler) || (mark && mark.upscaler) || (describe && describe.upscaler);
      if (aa) {
        let words = t("No anti-aliasing: without DLSS the edges are jagged");
        if (!picture && !mark && describe && describe.smoothing) {
          words = describe.smoothing;
        } else if (String(aa).startsWith("dlss")) {
          words = t("Anti-aliasing: DLSS (the game renders with jitter and leaves anti-aliasing to the upscaler)");
        } else if (aa === "title") {
          words = t("Anti-aliasing: the game's own upscaler (the Series X path)");
        }
        pictureBody.append(h("p", { class: "home-picture__aa" }, ctx.icon("sparkles"), words));
      }
    }

    function renderPc() {
      const pre = model.preflight;
      pcBody.replaceChildren();
      if (!pre) {
        pcBody.append(model.preflightError ? ui.emptyState({ icon: "cpu", compact: true, title: t("No data"),
          text: model.preflightError }) : ui.skeleton({ lines: 4 }));
        return;
      }
      const facts = pre.facts;
      const memory = pre.memory || {};
      const sample = model.sample || pre.latest || null;
      const card = mainCard(facts);
      const cpuLoad = pick(sample, "cpu_percent");
      const gpuLoad = pick(sample, "gpu_percent");
      const vramUsedMb = pick(sample, "vram_used_mb");
      const ramTotal = pick(sample, "ram_total_mb");
      const ramUsed = pick(sample, "ram_used_mb");
      const commitLimit = pick(sample, "commit_limit_mb");
      const commitUsed = pick(sample, "commit_used_mb");
      const ramFree = known(ramTotal) && known(ramUsed) ? ramTotal - ramUsed
        : (known(memory.ram_free_mb) ? memory.ram_free_mb : null);
      const commitFree = known(commitLimit) && known(commitUsed) ? commitLimit - commitUsed
        : (known(memory.commit_free_mb) ? memory.commit_free_mb : null);
      const tile = (icon, title, value, sub, load) => ui.card({ tile: true, class: "home-pc__tile" },
        h("div", { class: "home-pc__head" }, ctx.icon(icon), h("span", { class: "home-pc__title" }, title),
          known(load) ? ui.badge(`${fmt.num(load, 0)} %`, load > 90 ? "warn" : "info") : null),
        h("div", { class: "home-pc__value" }, value || fmt.DASH),
        sub ? h("div", { class: "home-pc__sub" }, sub) : null);
      if (!facts) {
        pcBody.append(h("p", { class: "muted home-pc__why" }, t("Processor and graphics card information is collected by the ")
          + t("\"Monitoring\" section: it has not sent it yet.")));
      }
      const driver = card && /nvidia|geforce/i.test(card.name) ? nvidiaDriver(card.driver) : (card && card.driver);
      pcBody.append(
        tile("cpu", t("Processor"), facts && facts.cpu, facts && known(facts.threads)
          ? `${fmt.count(facts.cores, ...pl("core|cores"))}, ${fmt.count(facts.threads, ...pl("thread|threads"))}`
          : null, cpuLoad),
        tile("gpu", t("Graphics card"), card && card.name, driver ? t`driver ${driver}` : null, gpuLoad),
        tile("memory", t("RAM"), facts && known(facts.ram_gb) ? t`${fmt.num(facts.ram_gb, 0)} GB`
          : (known(memory.ram_total_mb) ? fmt.gb(memory.ram_total_mb) : null),
        known(ramFree) ? t`${fmt.gb(ramFree, 1)}${known(commitFree) ? t` RAM and ${fmt.gb(commitFree, 1)} committable memory`
          + `${known(memory.commit_limit_mb) ? t` of ${fmt.gb(memory.commit_limit_mb, 0)}` : ""}` : ""} free` : null),
        tile("layers", t("Video memory"), facts && known(facts.vram_gb) ? t`${fmt.num(facts.vram_gb, 0)} GB`
          : (card && known(card.vram_gb) ? t`${fmt.num(card.vram_gb, 0)} GB` : null),
          known(vramUsedMb) ? t`${fmt.gb(vramUsedMb, 1)} used`
            : (facts && known(facts.vram_used_gb) ? t`${fmt.num(facts.vram_used_gb, 1)} GB used` : null)));
      if (!busy()) {
        pcBody.append(h("p", { class: "home-pc__note" }, t("A Series S launch took about 26 GB of committed memory ")
          + t("(RAM plus page file, commit in Windows) and 22 GB of RAM (measured 01.12.2026 on a PC with an RTX 3060 12 GB and ")
          + t("32 GB of RAM). The launcher closes nothing and does not change the page file: close unneeded programs yourself if ")
          + t("memory is low.")));
      }
    }

    function sceneOf(entry) {
      const scene = obj(entry && entry.scene);
      return known(scene.frames) && scene.frames > 0 ? scene : null;
    }

    function renderLast() {
      lastBody.replaceChildren();
      if (model.historyError) {
        lastBody.append(ui.banner({ kind: "bad", title: t("The launch history could not be read"), text: model.historyError }));
        return;
      }
      if (!model.history) {
        lastBody.append(ui.skeleton({ lines: 4 }));
        return;
      }
      const runs = model.history.runs || [];
      const measured = runs.find((entry) => sceneOf(entry));
      if (!measured) {
        lastBody.append(ui.emptyState({ icon: "chart", title: t("No measurements yet"),
          text: runs.length ? t`The last launch (${fmt.date(runs[0].when)}) did not reach the game scene: `
            + `${runs[0].verdict_text || fmt.DASH}.`
            : t("The numbers will appear after the first launch that reaches the game scene.") }));
        return;
      }
      const scene = sceneOf(measured);
      const profile = measured.profile_name || (measured.describe && measured.describe.profile_name);
      const head = h("div", { class: "home-last__head" },
        h("span", {}, ctx.icon("clock"), fmt.date(measured.when)),
        profile ? h("span", {}, ctx.icon("sliders"), profile) : null,
        measured.console ? h("span", {}, ctx.icon("monitor"), CONSOLE_NAMES[measured.console] || measured.console)
          : null,
        known(scene.seconds) ? h("span", {}, ctx.icon("activity"), t`scene ${fmt.duration(scene.seconds)}, `
          + `${fmt.count(scene.frames, ...pl("frame|frames"))}`) : null,
        ui.badge(measured.verdict_text ? measured.verdict_text.split(/[.;(]/)[0].trim() : fmt.DASH,
          measured.tone === "ok" ? "ok" : (measured.tone === "bad" ? "bad" : "warn")));
      const absent = t("this launch did not record this number");
      const stats = ui.grid({ min: "10.5rem" },
        ui.stat({ label: t("Average FPS"), value: known(scene.fps_average) ? fmt.fps(scene.fps_average) : null,
          unit: t("fps"), tone: "gradient", size: "l", why: absent }),
        ui.stat({ label: t("Median"), value: known(scene.fps_median) ? fmt.fps(scene.fps_median) : null,
          unit: t("fps"), size: "l", why: absent,
          hint: known(scene.frame_ms_median) ? t`frame ${fmt.ms(scene.frame_ms_median)}` : "" }),
        ui.stat({ label: t("1 % worst frames"),
          value: known(scene.fps_1_percent_low) ? fmt.fps(scene.fps_1_percent_low) : null,
          unit: t("fps"), size: "l", why: absent, hint: t("average FPS of the slowest 1 % of scene frames") }),
        ui.stat({ label: t("0.1 % worst frames"),
          value: known(scene.fps_01_percent_low) ? fmt.fps(scene.fps_01_percent_low) : null,
          unit: t("fps"), size: "l", why: t("this launch's build did not write this number"),
          hint: known(scene.fps_01_percent_low) ? t("average FPS of the slowest 0.1 % of scene frames") : "" }),
        ui.stat({ label: t("Longest frame"), value: known(scene.frame_ms_longest)
          ? fmt.ms(scene.frame_ms_longest).replace(/\s?(мс|с)$/, "") : null,
        unit: known(scene.frame_ms_longest) ? (scene.frame_ms_longest >= 1000 ? t("s") : t("ms")) : "",
        size: "l", why: absent, tone: known(scene.frame_ms_longest) && scene.frame_ms_longest >= 1000 ? "warn" : null }),
        ui.stat({ label: t("Frames longer than 250 ms"), value: known(scene.frames_of_250_ms_or_more)
          ? fmt.int(scene.frames_of_250_ms_or_more) : null, size: "l", why: absent,
        hint: known(scene.frames_over_1_s) ? t`of them longer than a second: ${fmt.int(scene.frames_over_1_s)}` : "" }));
      lastBody.append(head, stats);
      const byCause = obj(obj(measured.long_frames).by_cause);
      const causes = runnerSlice().causes || DEFAULT_CAUSES;
      const entries = Object.entries(byCause).filter(([, n]) => known(n));
      const total = entries.reduce((sum, [, n]) => sum + n, 0);
      if (!measured.long_frames) {
        lastBody.append(h("p", { class: "muted" }, t("This launch did not record the causes of long frames.")));
      } else if (!total) {
        lastBody.append(h("p", { class: "muted" }, t("The game's breakdown found no long frames.")));
      } else {
        lastBody.append(h("h3", { class: "home-last__sub" }, t("What the long frames were")),
          ui.table({
            dense: true,
            caption: t("Long frames by cause"),
            columns: [
              { key: "cause", label: t("Cause") },
              { key: "count", label: t("Frames"), align: "right", render: (row) => ui.num(fmt.int(row.count)) },
              { key: "share", label: t("Share"), align: "right", render: (row) => ui.num(fmt.percent(row.share)) },
            ],
            rows: entries.sort((a, b) => b[1] - a[1]).map(([key, n]) => ({
              cause: causes[key] || key, count: n, share: total ? (100 * n) / total : null,
            })),
          }));
      }
      const newest = runs[0];
      if (newest && newest !== measured) {
        lastBody.append(h("p", { class: "muted home-last__later" }, t`Later there was a launch ${fmt.date(newest.when)} without `
          + t`scene frames: ${newest.verdict_text || fmt.DASH}.`));
      }
    }

    function applyRun(run) {
      if (!run || typeof run !== "object") {
        return;
      }
      const ended = model.run && model.run.busy && !run.busy;
      receivedAt = Date.now();
      model.run = run;
      if (!run.busy) {
        model.status = null;
      }
      renderHero();
      renderStages();
      renderLive();
      renderPicture();
      renderBanners();
      if ((ended || (!run.busy && run.settled)) && model.lastEnded !== run.ended_at) {
        model.lastEnded = run.ended_at;
        loadHistory();
        loadPreflight();
      }
    }

    // ---------------------------------------------------------------- loading

    let preflightTimer = 0;
    async function loadPreflight() {
      try {
        model.preflight = await api.get("/api/runner/preflight");
        model.preflightError = null;
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        model.preflightError = err.message || String(err);
      }
      if (ctx.signal.aborted) {
        return;
      }
      renderPickers();
      renderBanners();
      renderPicture();
      renderPc();
    }
    function schedulePreflight() {
      clearTimeout(preflightTimer);
      preflightTimer = setTimeout(() => {
        loadPreflight();
        loadConfig();
      }, 250);
    }

    async function loadConfig() {
      if (cognacPackage()) {
        return;
      }
      try {
        const [schema, cfg] = await Promise.all([
          model.schema ? Promise.resolve(model.schema) : api.get("/api/config/schema"),
          api.get("/api/config/state"),
        ]);
        model.schema = schema;
        model.cfg = cfg;
        model.cfgError = null;
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        model.cfgError = err.message || String(err);
      }
      if (!ctx.signal.aborted) {
        renderPickers();
      }
    }

    async function loadHistory() {
      try {
        model.history = await api.get("/api/runner/history", { limit: 50 });
        model.historyError = null;
      } catch (err) {
        if (err && err.aborted) {
          return;
        }
        model.historyError = err.message || String(err);
      }
      if (ctx.signal.aborted) {
        return;
      }
      renderLast();
      renderPicture();
      renderStages();
    }

    async function loadLog() {
      try {
        const data = await api.get("/api/log", { limit: LOG_KEPT });
        const lines = (data.lines || []).slice(-LOG_KEPT);
        model.logSeq = data.seq || 0;
        model.lines = lines;
        logBox.setLines(lines);
        toEndBtn.setDisabled(true);
      } catch (err) {
        if (!(err && err.aborted)) {
          logBox.setLines([t`The log did not load: ${err.message || err}`]);
        }
      }
    }

    // ---------------------------------------------------------------- events

    ctx.on("run", (run) => applyRun(run));
    ctx.on("status", (status) => {
      if (!status || typeof status !== "object") {
        return;
      }
      if (model.run && model.run.pid && status.pid && status.pid !== model.run.pid) {
        return;
      }
      model.status = status;
      pushPoint(status);
      renderLive();
      if (model.run && model.run.stage === "run") {
        renderStages();
      }
      renderPicture();
    });
    ctx.on("sample", (sample) => {
      model.sample = sample && typeof sample === "object" ? sample : null;
      if (model.preflight) {
        renderPc();
      }
    });
    ctx.on("log", (lines, event) => {
      if (!Array.isArray(lines) || (event && known(event.seq) && event.seq <= model.logSeq)) {
        return;
      }
      model.lines.push(...lines.map(String));
      if (model.lines.length > LOG_KEPT) {
        model.lines.splice(0, model.lines.length - LOG_KEPT);
      }
      logBox.append(lines.map(String));
    });
    ctx.on("state", (state) => {
      model.state = state || {};
      const run = runnerSlice().run;
      if (run && (!model.run || run.started_at !== model.run.started_at || run.busy !== model.run.busy)) {
        applyRun(run);
      }
      if (busy() && !model.status && runnerSlice().status) {
        model.status = runnerSlice().status;
        renderLive();
      }
      applyArt();
      renderPickers();
      renderBanners();
      schedulePreflight();
    });
    ctx.on("connection", (info) => {
      if (info && info.state === "open") {
        loadLog();
      }
    });
    ctx.every(1000, () => {
      if (busy()) {
        renderHero();
        renderStages();
      }
    });
    ctx.every(10000, () => {
      if (!document.hidden && !busy()) {
        loadPreflight();
      }
    });

    // ---------------------------------------------------------------- first paint

    applyArt();
    renderHero();
    renderPickers();
    renderBanners();
    renderStages();
    renderLive();
    renderPicture();
    renderPc();
    renderLast();
    loadPreflight();
    loadConfig();
    loadHistory();
    loadLog();

    return () => {
      clearTimeout(preflightTimer);
      fpsChart.destroy();
    };
  },
};
