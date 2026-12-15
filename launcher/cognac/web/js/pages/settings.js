// Cognac Launcher — page "Настройки" (owner: SETTINGS).
// The folders of the game, its data and the mods (the core's launcher.json, shared with the first launcher: set only
// through the system's folder dialog, a path never goes from the page to the server), the launcher's look (accent,
// background, motion, interface scale) with a live preview, its behaviour, and its language. The backend is
// backend/appearance.py: GET /api/appearance/prefs and /folders, POST set, reset, pick-picture, forget-picture,
// pick-folder, reset-folder, open-folder.

import { t, pl, lang, setLanguage, LANGUAGES } from "../i18n.js";
import { runtimeSection } from "./runtimes-section.js";

const FOLDER_TEXT = {
  game_dir: {
    title: t("Game folder"),
    hint: (exe) => t`The folder of your Xbox Series copy of the game: it holds ${exe}. The launcher only reads it.`,
    pick: t("Choose game folder"),
  },
  data_dir: {
    title: t("Data folder"),
    hint: () => t("The shader and pipeline cache, saves and the game's own settings file. A new install keeps them in ")
      + t("%LOCALAPPDATA%\\CognacData; an older data folder stays in use until you copy it (Installation → Data folder)."),
    pick: t("Choose data folder"),
  },
  mods_dir: {
    title: t("Mods folder"),
    hint: () => t("Mod folders, each with a mod.json file. The default is the mods folder in the repository."),
    pick: t("Choose mods folder"),
  },
};

const SCALE_LABEL = (value) => `${Math.round(value * 100)} %`;

/**
 * The colours of every accent, read from tokens.css itself: the tokens live on <html data-accent>, so each accent is
 * put there for a moment (no paint happens in between) with transitions off, and put back.
 */
function accentColours(ids) {
  const root = document.documentElement;
  const accent = root.dataset.accent;
  const motion = root.dataset.motion;
  const read = () => getComputedStyle(root);
  const colours = {};
  root.dataset.motion = "off";
  read().getPropertyValue("--t-1");
  try {
    for (const id of ids) {
      root.dataset.accent = id;
      const style = read();
      colours[id] = ["--grad-a-rgb", "--grad-b-rgb", "--grad-c-rgb"].map((name) => style.getPropertyValue(name).trim());
    }
  } finally {
    if (accent) {
      root.dataset.accent = accent;
    } else {
      delete root.dataset.accent;
    }
    read().getPropertyValue("--accent-rgb");
    if (motion) {
      root.dataset.motion = motion;
    } else {
      delete root.dataset.motion;
    }
  }
  return colours;
}

export default {
  id: "settings",
  title: t("Settings"),
  icon: "settings",
  order: 90,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;

    el.append(ui.pageHeader({
      title: t("Settings"),
      subtitle: t("The runtime, the game, data and mods folders, the launcher's appearance and behaviour."),
    }));
    const host = h("div", { class: "settings" },
      ui.card({}, ui.skeleton({ lines: 4 })), ui.card({}, ui.skeleton({ height: "12rem" })));
    const panel = h("div");
    el.append(panel, host);
    import("../cognac.js").then(m => m.options(panel, ctx)).catch(ui.report);
    const runtimes = runtimeSection(ctx);

    let prefs = null;           // GET /api/appearance/prefs
    let folders = null;         // GET /api/appearance/folders
    let shownPrefs = "";
    let shownFolders = "";
    const parts = {};           // what is updated in place: { folderBody, accent, backgrounds, ... }

    // ------------------------------------------------------------ loading

    async function load() {
      const [p, f] = await Promise.all([api.get("/api/appearance/prefs"), api.get("/api/appearance/folders")]);
      return { p, f };
    }

    function failed(err) {
      host.replaceChildren(ui.banner({
        kind: "bad",
        title: t("Settings did not load"),
        text: err && err.message ? err.message : String(err),
        actions: ui.button({ label: t("Retry"), icon: "refresh", size: "s", onClick: start }),
      }));
    }

    async function start() {
      try {
        const { p, f } = await load();
        if (ctx.signal.aborted) {
          return;
        }
        prefs = p;
        folders = f;
        shownPrefs = JSON.stringify(p);
        shownFolders = JSON.stringify(f);
        build();
      } catch (err) {
        if (!ctx.signal.aborted) {
          failed(err);
        }
      }
    }

    // Another window, or this one, changed something: fetch again and redraw only what differs.
    async function resync() {
      if (!parts.built) {
        return;
      }
      try {
        const { p, f } = await load();
        if (ctx.signal.aborted) {
          return;
        }
        if (JSON.stringify(f) !== shownFolders) {
          showFolders(f);
        }
        if (JSON.stringify(p) !== shownPrefs) {
          showPrefs(p);
        }
      } catch (err) {
        console.warn("settings:", err && err.message);
      }
    }

    // ------------------------------------------------------------ folders

    function folderNote(what, info) {
      if (what === "game_dir") {
        if (!info.set) {
          return { tone: "warn", text: t("The game folder is not selected: there is nothing to launch.") };
        }
        return info.ok ? { tone: "ok", text: t`${info.exe} is in place.` } : { tone: "bad", text: info.problem };
      }
      if (info.problem) {
        return { tone: "bad", text: info.problem };
      }
      if (what === "data_dir") {
        return info.exists ? null
          : { tone: "info", text: t("The folder does not exist yet: the launch script will create it on the first launch.") };
      }
      if (!info.exists) {
        return { tone: "warn", text: t("There is no such folder: there will be no mods while it does not exist.") };
      }
      return info.mods === null || info.mods === undefined ? null
        : { tone: "info", text: info.mods ? t`${fmt.count(info.mods, ...pl("mod|mods"))} in the folder.`
          : t("There are no mods in the folder yet.") };
    }

    function folderRow(what, info) {
      const text = FOLDER_TEXT[what];
      const path = what === "game_dir" ? info.value : info.in_use;
      const pathEl = path
        ? h("div", { class: "settings-path mono selectable", title: path }, path)
        : h("div", { class: "settings-path settings-path--empty" }, t("Not selected", 1));
      const facts = h("div", { class: "settings-path__facts" },
        what !== "game_dir" && info.default ? ui.badge(t("default")) : null,
        info.disk ? ui.chip({ label: t`Free on ${info.disk.drive}: ${fmt.mb(info.disk.free_mb)}`, icon: "hard-drive",
          title: t`Drive total ${fmt.mb(info.disk.total_mb)}` }) : null);
      const pickTitle = folders.can_pick ? null : t("The folder picker does not open in preview mode.");
      const pick = ui.button({
        label: info.set === false || !path ? t("Choose…") : t("Change…"),
        icon: "folder-open",
        kind: what === "game_dir" && !info.ok ? "primary" : "secondary",
        disabled: !folders.can_pick,
        title: pickTitle || t("The Windows folder picker will open. If you do not see it, it is on the taskbar."),
        onClick: () => pickFolder(what),
      });
      pick.dataset.focusKey = `pick-${what}`;
      const actions = [pick];
      if (what !== "game_dir" && !info.default) {
        const reset = ui.button({
          label: t("Default"), icon: "undo", kind: "ghost",
          title: t("Restore the default folder"),
          onClick: () => resetFolder(what),
        });
        reset.dataset.focusKey = `reset-${what}`;
        actions.push(reset);
      }
      if (path) {
        const open = ui.iconButton({ icon: "folder", label: t("Open in Explorer"), onClick: () => openFolder(what) });
        open.dataset.focusKey = `open-${what}`;
        actions.push(open);
      }
      return ui.field({
        label: text.title,
        hint: text.hint(info.exe),
        note: folderNote(what, info),
        stack: true,
        control: h("div", { class: "settings-folder" },
          h("div", { class: "settings-folder__path" }, pathEl, facts),
          h("div", { class: "settings-folder__actions" }, actions)),
      });
    }

    function showFolders(next) {
      folders = next;
      shownFolders = JSON.stringify(next);
      const focused = document.activeElement && parts.folderBody && parts.folderBody.contains(document.activeElement)
        ? document.activeElement.dataset.focusKey : null;
      const rows = ["game_dir", "data_dir", "mods_dir"].map((what) => folderRow(what, next[what]));
      const running = next.game_running
        ? ui.banner({ kind: "warn", text: t("The game is running: the data folder can be changed when it closes.") })
        : null;
      parts.folderBody.replaceChildren(...[running, ...rows].filter(Boolean));
      parts.settingsDir.replaceChildren(next.settings_dir || fmt.DASH);
      parts.settingsDir.title = next.settings_dir || "";
      if (focused) {
        const again = parts.folderBody.querySelector(`[data-focus-key="${focused}"]`);
        if (again) {
          again.focus();
        }
      }
    }

    async function pickFolder(what) {
      const answer = await api.post("/api/appearance/pick-folder", { what });
      if (ctx.signal.aborted) {
        return;
      }
      showFolders(answer);
      if (answer.chosen) {
        ctx.toast(t`${FOLDER_TEXT[what].title}: saved. The old launcher sees the same folder.`, "ok");
      }
    }

    async function resetFolder(what) {
      const answer = await api.post("/api/appearance/reset-folder", { what });
      if (!ctx.signal.aborted) {
        showFolders(answer);
        ctx.toast(t`${FOLDER_TEXT[what].title}: back to default.`, "ok");
      }
    }

    async function openFolder(what) {
      const answer = await api.post("/api/appearance/open-folder", { what });
      if (answer && answer.preview) {
        ctx.toast(t`Preview mode: the folder ${answer.would_open} would have opened`, "info");
      }
    }

    // ------------------------------------------------------------ the look

    async function setPrefs(changes) {
      const answer = await api.post("/api/appearance/set", changes);
      takePrefs(answer);
      return answer;
    }

    function takePrefs(answer) {
      prefs = answer;
      shownPrefs = JSON.stringify(answer);
      ctx.applyAppearance(answer.look);
      showPicture();
    }

    function accentPicker() {
      const ids = prefs.accents.map((a) => a.id);
      const colours = accentColours(ids);
      let saved = prefs.prefs.accent;
      const group = h("div", { class: "swatches", role: "radiogroup", "aria-label": t("Accent color") });
      const items = prefs.accents.map((accent) => {
        const [a, b, c] = colours[accent.id] || [];
        const item = h("button", {
          type: "button", role: "radio", class: "swatch", title: accent.name, "aria-label": accent.name,
          dataset: { accent: accent.id },
          style: { "--sw-a": a ? `rgb(${a})` : null, "--sw-b": b ? `rgb(${b})` : null, "--sw-c": c ? `rgb(${c})` : null },
        }, h("span", { class: "swatch__dot", "aria-hidden": "true" }, ui.icon("check", { class: "swatch__check" })),
        h("span", { class: "swatch__name" }, accent.name));
        item.addEventListener("pointerenter", () => ctx.applyAppearance({ accent: accent.id }));
        item.addEventListener("pointerleave", () => ctx.applyAppearance({ accent: saved }));
        item.addEventListener("click", () => choose(accent.id));
        group.append(item);
        return item;
      });

      function paint() {
        items.forEach((item) => {
          const on = item.dataset.accent === saved;
          item.setAttribute("aria-checked", on ? "true" : "false");
          item.tabIndex = on ? 0 : -1;
        });
        const name = prefs.accents.find((a) => a.id === saved);
        current.textContent = name ? name.name : "";
      }

      async function choose(id) {
        if (id === saved) {
          return;
        }
        const before = saved;
        saved = id;
        paint();
        ctx.applyAppearance({ accent: id });
        try {
          await setPrefs({ accent: id });
        } catch (err) {
          saved = before;
          paint();
          ctx.applyAppearance({ accent: before });
          ui.report(err);
        }
      }

      group.addEventListener("keydown", (event) => {
        const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
        if (!step && event.key !== "Home" && event.key !== "End") {
          return;
        }
        event.preventDefault();
        const at = Math.max(0, ids.indexOf(saved));
        const next = event.key === "Home" ? 0 : event.key === "End" ? ids.length - 1
          : (at + step + ids.length) % ids.length;
        items[next].focus();
        choose(ids[next]);
      });

      const current = h("span", { class: "swatches__current" });
      paint();
      group.setValue = (id) => {
        saved = id;
        paint();
      };
      parts.accent = group;
      return ui.card({
        title: t("Accent color"),
        subtitle: t("Hover over a color to try it on; a click saves it."),
        icon: "palette",
        actions: current,
      }, group);
    }

    function backgroundThumb(id) {
      if (id === "banner") {
        return h("img", { class: "bg-thumb__img", src: "/img/banner.svg", alt: "", draggable: "false" });
      }
      if (id === "picture") {
        const pic = prefs.picture;
        if (pic.chosen && pic.ok) {
          return h("img", {
            class: "bg-thumb__img", alt: "", draggable: "false",
            src: api.media("/media/appearance/background", { v: `${pic.size}-${pic.name}` }),
          });
        }
        return h("span", { class: "bg-thumb__empty" }, ui.icon("image"));
      }
      return h("span", { class: `bg-thumb__art bg-thumb__art--${id}`, "aria-hidden": "true" },
        id === "dusk" ? h("span", { class: "bg-thumb__sun" }) : null);
    }

    function backgroundPicker() {
      const group = h("div", { class: "bg-choices", role: "radiogroup", "aria-label": t("Launcher background") });
      let saved = prefs.prefs.background;
      let items = [];

      function render() {
        items = prefs.backgrounds.map((bg) => {
          const disabled = bg.id === "picture" && !(prefs.picture.chosen && prefs.picture.ok) && !prefs.can_pick;
          const item = h("button", {
            type: "button", role: "radio", class: "bg-choice", dataset: { bg: bg.id },
            "aria-disabled": disabled ? "true" : null,
            title: disabled ? t("The folder picker does not open in preview mode.") : null,
          }, h("span", { class: "bg-thumb" }, backgroundThumb(bg.id)),
          h("span", { class: "bg-choice__name" }, bg.name));
          item.addEventListener("click", () => {
            if (!disabled) {
              choose(bg.id);
            }
          });
          return item;
        });
        group.replaceChildren(...items);
        paint();
      }

      function paint() {
        items.forEach((item) => {
          const on = item.dataset.bg === saved;
          item.setAttribute("aria-checked", on ? "true" : "false");
          item.tabIndex = on ? 0 : -1;
        });
      }

      async function choose(id) {
        if (id === "picture" && !(prefs.picture.chosen && prefs.picture.ok)) {
          await pickPicture();
          return;
        }
        if (id === saved) {
          return;
        }
        const before = saved;
        saved = id;
        paint();
        try {
          await setPrefs({ background: id });
        } catch (err) {
          saved = before;
          paint();
          ui.report(err);
        }
      }

      group.addEventListener("keydown", (event) => {
        const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
        if (!step) {
          return;
        }
        event.preventDefault();
        const ids = items.filter((item) => item.getAttribute("aria-disabled") !== "true").map((i) => i.dataset.bg);
        const at = Math.max(0, ids.indexOf(saved));
        const next = ids[(at + step + ids.length) % ids.length];
        const target = items.find((item) => item.dataset.bg === next);
        if (target) {
          target.focus();
        }
        if (next !== "picture" || (prefs.picture.chosen && prefs.picture.ok)) {
          choose(next);
        }
      });

      render();
      group.setValue = (id) => {
        saved = id;
        render();
      };
      parts.backgrounds = group;

      parts.pictureInfo = h("div", { class: "bg-picture" });
      return ui.card({
        title: t("Background"),
        subtitle: t("Behind all launcher pages. The picture is dimmed so that the text stays readable."),
        icon: "image",
      }, group, parts.pictureInfo);
    }

    function showPicture() {
      if (!parts.pictureInfo) {
        return;
      }
      const pic = prefs.picture;
      const pickLabel = pic.chosen ? t("Another picture…") : t("Choose picture…");
      const pick = ui.button({
        label: pickLabel, icon: "folder-open", size: "s",
        disabled: !prefs.can_pick,
        title: prefs.can_pick ? t("PNG, JPEG or WebP up to 40 MB") : t("The folder picker does not open in preview mode."),
        onClick: pickPicture,
      });
      const forget = pic.chosen ? ui.button({
        label: t("Remove picture"), icon: "x", kind: "ghost", size: "s",
        onClick: async () => {
          takePrefs(await api.post("/api/appearance/forget-picture", {}));
          parts.backgrounds.setValue(prefs.prefs.background);
        },
      }) : null;
      let line;
      if (!pic.chosen) {
        line = h("p", { class: "bg-picture__text" },
          t("Your own picture: PNG, JPEG or WebP up to 40 MB. The launcher remembers only the file path and copies it nowhere."));
      } else if (pic.ok) {
        line = h("p", { class: "bg-picture__text" },
          h("span", { class: "mono selectable" }, pic.name), ` · ${fmt.bytes(pic.size)}`);
      } else {
        line = h("p", { class: "bg-picture__text text-bad" }, t`${pic.name}: ${pic.problem} The "Twilight glow" background is shown now.`);
      }
      parts.pictureInfo.replaceChildren(line, h("div", { class: "bg-picture__actions" }, pick, forget));
    }

    async function pickPicture() {
      const answer = await api.post("/api/appearance/pick-picture", {});
      if (ctx.signal.aborted) {
        return;
      }
      takePrefs(answer);
      parts.backgrounds.setValue(answer.prefs.background);
      if (answer.chosen) {
        ctx.toast(t("The picture is chosen and shown as the background."), "ok");
      }
    }

    function interfaceCard() {
      const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
      const motion = ui.toggle({
        checked: prefs.prefs.motion === "on",
        ariaLabel: t("Interface animations"),
        onChange: (on) => setPrefs({ motion: on ? "on" : "off" }),
      });
      const motionField = ui.field({
        label: t("Animations"),
        hint: t("Smooth transitions and a soft glow of the main button. Turn them off if they distract you."),
        control: motion,
      });
      const noteReduced = () => motionField.setNote(reduced.matches
        ? { tone: "info", text: t("Animation effects are turned off in Windows, so the launcher does not show them whatever this is set to.") }
        : null);
      noteReduced();
      reduced.addEventListener("change", noteReduced);
      ctx.signal.addEventListener("abort", () => reduced.removeEventListener("change", noteReduced));

      const scale = ui.segmented({
        ariaLabel: t("Interface scale"),
        size: "s",
        value: prefs.prefs.ui_scale,
        options: prefs.ui_scales.map((value) => ({ value, label: SCALE_LABEL(value) })),
        onChange: (value) => setPrefs({ ui_scale: value }),
      });
      const compact = ui.toggle({
        checked: Boolean(prefs.prefs.compact),
        ariaLabel: t("Compact section bar"),
        onChange: (on) => setPrefs({ compact: on }),
      });
      parts.motion = motion;
      parts.scale = scale;
      parts.compact = compact;
      return ui.card({ title: t("Interface"), icon: "monitor" },
        motionField,
        ui.field({
          label: t("Interface scale"),
          hint: t("On top of the Windows scale: text, buttons and spacing larger or smaller."),
          control: scale,
        }),
        ui.field({
          label: t("Compact section bar"),
          hint: t("The left bar shows icons only; section names are in tooltips. If the window is narrower than ")
            + t("1100 pixels, the bar collapses like this even without this setting."),
          control: compact,
        }));
    }

    function showPrefs(next) {
      prefs = next;
      shownPrefs = JSON.stringify(next);
      if (parts.accent) {
        parts.accent.setValue(next.prefs.accent);
      }
      if (parts.backgrounds) {
        parts.backgrounds.setValue(next.prefs.background);
      }
      if (parts.motion) {
        parts.motion.setValue(next.prefs.motion === "on");
      }
      if (parts.scale) {
        parts.scale.setValue(next.prefs.ui_scale);
      }
      if (parts.notify) {
        parts.notify.setValue(next.prefs.notify_shaders);
      }
      if (parts.compact) {
        parts.compact.setValue(Boolean(next.prefs.compact));
      }
      showPicture();
    }

    // ------------------------------------------------------------ behaviour and language

    function behaviourCard() {
      const notify = ui.toggle({
        checked: prefs.prefs.notify_shaders,
        ariaLabel: t("Notify when shader preparation finishes"),
        onChange: (on) => setPrefs({ notify_shaders: on }),
      });
      parts.notify = notify;
      const windowsField = ui.field({
        label: t("Windows notification"),
        hint: t("The same message in the Windows notification center when the launcher window is minimized or in the background. Permission ")
          + t("is given by the launcher window's browser; each launcher run has its own address, so it may be needed again."),
        control: h("span"),
      });
      // What the browser of this window says (Notification.permission): nothing here is assumed.
      const showPermission = () => {
        const slot = windowsField.querySelector(".field__control") || windowsField.lastElementChild;
        let control;
        if (typeof Notification !== "function") {
          control = ui.unavailable(t("this window's browser cannot show Windows notifications."));
        } else if (Notification.permission === "granted") {
          control = ui.badge(t("allowed"), "ok");
        } else if (Notification.permission === "denied") {
          control = ui.unavailable(t("notifications are blocked in the site settings of the launcher window's browser."));
        } else {
          control = ui.button({
            label: t("Allow"), icon: "bell", size: "s",
            onClick: async () => {
              const answer = await Notification.requestPermission();
              showPermission();
              if (answer === "granted") {
                ctx.toast(t("Windows notifications allowed."), "ok");
              }
            },
          });
        }
        if (slot) {
          slot.replaceChildren(control);
        }
      };
      showPermission();
      return ui.card({ title: t("Behaviour"), icon: "bell" },
        ui.field({
          label: t("Notify when shader preparation finishes"),
          hint: t("When shader preparation before a launch took longer than 30 seconds, a message that it has finished ")
            + t("will appear on any launcher page."),
          control: notify,
        }),
        windowsField);
    }

    function languageCard() {
      const current = (prefs.prefs && prefs.prefs.language) || lang;
      const choices = (prefs.languages && prefs.languages.length ? prefs.languages
        : LANGUAGES.map((entry) => ({ id: entry.code, name: entry.name })));
      const select = ui.select({
        options: choices.map((entry) => ({ value: entry.id, label: entry.name })),
        value: current,
        ariaLabel: t("Interface language"),
        onChange: async (code) => {
          select.setDisabled(true);
          try {
            await setPrefs({ language: code });
          } catch (err) {
            ctx.toast(err && err.message ? err.message : String(err), "bad");
            select.setDisabled(false);
            return;
          }
          // The texts of every page are made when the page loads: a new language needs a reload.
          if (setLanguage(code)) {
            window.location.reload();
          } else {
            select.setDisabled(false);
          }
        },
      });
      return ui.card({ title: t("Language"), icon: "book" },
        ui.field({
          label: t("Interface language"),
          hint: t("English is the default. The launcher reloads to show the new language. The game's own texts are set in its settings."),
          control: select,
        }));
    }

    function storageCard() {
      parts.settingsDir = h("div", { class: "settings-path mono selectable" });
      const open = ui.button({
        label: t("Open folder"), icon: "folder", size: "s",
        onClick: () => openFolder("settings"),
      });
      return ui.card({ title: t("Where settings are kept"), icon: "save", actions: open },
        ui.kv([
          [t("COGNAC launcher"), parts.settingsDir, t("appearance.json and the files of other sections")],
          [t("Game, data and mods folders"), h("span", { class: "mono selectable" }, "%APPDATA%\\Leonida\\launcher.json"),
            t("a file shared with the old Leonida launcher")],
        ], { stack: true }));
    }

    // ------------------------------------------------------------ the page

    function build() {
      parts.folderBody = h("div", { class: "settings-folders" });
      const reset = ui.button({
        label: t("Reset appearance"), icon: "undo", kind: "ghost", size: "s",
        onClick: async () => {
          const sure = await ctx.confirm({
            title: t("Reset appearance?"),
            text: t("Color, background, animations, scale and messages will go back to the originals. The chosen picture will be forgotten ")
              + t("(the file itself stays where it is). Folders will not change."),
            confirmLabel: t("Reset"),
          });
          if (sure) {
            const answer = await api.post("/api/appearance/reset", { confirm: true });
            showPrefs(answer);
            ctx.applyAppearance(answer.look);
            ctx.toast(t("Appearance reset."), "ok");
          }
        },
      });

      host.replaceChildren(
        runtimes,
        ui.section({
          title: t("Folders"),
          description: t("Kept together with the old Leonida launcher: it sees the same folders. A path is chosen ")
            + t("only in the Windows dialog."),
        }, ui.card({ icon: "folder", title: t("Game, data and mods") }, parts.folderBody)),
        ui.section({ title: t("Appearance"), actions: reset },
          accentPicker(),
          ui.grid({ min: "34rem" }, backgroundPicker(), interfaceCard())),
        ui.section({ title: t("Behaviour and language") },
          ui.grid({ min: "34rem" }, behaviourCard(), languageCard())),
        ui.section({ title: t("Files") }, storageCard()),
      );
      parts.built = true;
      showFolders(folders);
      showPicture();
    }

    ctx.on("changed", (data) => {
      if (!data || !data.module || data.module === "appearance") {
        resync();
      }
    });
    ctx.on("lost", resync);

    start();
    return () => {
      // A preview left on by a pointer that never left a swatch: put the saved look back.
      const state = ctx.state();
      if (state && state.appearance) {
        ctx.applyAppearance(state.appearance);
      } else if (prefs) {
        ctx.applyAppearance(prefs.look);
      }
    };
  },
};
