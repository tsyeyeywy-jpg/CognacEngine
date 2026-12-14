// Cognac Launcher — page "О лаунчере" (owner: SETTINGS).
// The emblem and wordmark, the versions (launcher, the checkout's commit, the runtime's builds), what the launcher is
// and is not, the credits (read at run time from d3d12/README.md and the core's ABOUT) and the licence (the
// repository's LICENSE, shown in a dialog). Links are shown as text to copy: the launcher's window opens nothing
// outside itself. The backend is backend/appearance.py: GET /api/appearance/about and /api/appearance/licence.

import { t } from "../i18n.js";

const BUILD_NAMES = { play: t("Game build (play)"), diag: t("Diagnostic build (diag)") };
const FEATURE_NAMES = { dlss: "DLSS", diagnostics: t("diagnostics"), mimalloc: "mimalloc" };

export default {
  id: "about",
  title: t("About"),
  icon: "info",
  order: 100,
  mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;

    el.append(ui.pageHeader({
      title: t("About"),
      subtitle: t("Versions, authors and license. An unofficial project."),
    }));
    const host = h("div", { class: "about" },
      ui.card({}, ui.skeleton({ height: "9rem" })), ui.card({}, ui.skeleton({ lines: 5 })));
    el.append(host);

    async function copy(text) {
      try {
        await navigator.clipboard.writeText(text);
        ctx.toast(t("Copied."), "ok", { timeout: 2500 });
      } catch {
        ctx.toast(t("Could not copy: select the text and press Ctrl+C."), "warn");
      }
    }

    function copyable(text, label) {
      return h("span", { class: "about-copy" },
        h("span", { class: "about-copy__text mono selectable" }, text),
        ui.iconButton({ icon: "copy", label: label || t("Copy"), size: "s", onClick: () => copy(text) }));
    }

    function hero(info) {
      const launcher = info.launcher;
      return ui.card({ class: "about-hero" },
        h("div", { class: "about-hero__art" },
          h("img", { class: "about-hero__logo", src: "/img/logo.svg", alt: "", draggable: "false" })),
        h("div", { class: "about-hero__text" },
          h("img", { class: "about-hero__word", src: "/img/wordmark.svg", alt: "Cognac", draggable: "false" }),
          h("p", { class: "about-hero__name" }, `${launcher.name} `, ui.num(launcher.version)),
          h("p", { class: "about-hero__lead" }, info.unofficial),
          h("div", { class: "about-hero__chips" },
            ui.chip({ label: info.licence.id, icon: "shield-check", tone: "accent" }),
            ui.chip({ label: t("No internet (except the DLSS files, on request)"), icon: "wifi-off",
              title: t("The only download is the DLSS files from NVIDIA's GitHub, with a button on the \"Tools\" page") }),
            ui.chip({ label: t("No game files"), icon: "lock" }),
            ui.chip({ label: t("Only 127.0.0.1"), icon: "shield" }))));
    }

    function featureChips(features) {
      if (!features || !features.length) {
        return h("span", { class: "muted" }, t("build contents not recorded"));
      }
      return h("span", { class: "about-features" },
        features.map((name) => ui.badge(FEATURE_NAMES[name] || name, name === "dlss" ? "ok" : null)));
    }

    function versions(info) {
      const core = info.core;
      const commit = core.commit
        ? h("span", {}, copyable(core.commit, t("Copy commit")),
          core.commit_date ? h("span", { class: "muted" }, t` from ${core.commit_date}`) : null)
        : null;
      const builds = core.builds.map((build) => [
        BUILD_NAMES[build.name] || build.name,
        build.present
          ? h("span", { class: "about-build" },
            h("span", {}, t`built ${fmt.date(build.built)} · ${fmt.bytes(build.size)}`),
            featureChips(build.features))
          : h("span", { class: "muted" }, t("not built")),
        build.exe,
      ]);
      return ui.card({ title: t("Versions"), icon: "package" },
        ui.kv([
          [t("Launcher"), h("span", {}, "Cognac Launcher ", ui.num(info.launcher.version))],
          [t("Runtime"), core.name],
          [t("Repository commit"), commit, core.commit ? null : t("git did not answer: not a repository or git is not installed")],
          ...builds,
          [t("NVIDIA DLSS files"), core.dlss_files
            ? h("span", { class: "text-ok" }, t("present"))
            : h("span", { class: "text-warn" }, t("missing: you can download them on the \"Tools\" page")), core.dlss_path],
          [t("Package manifest"), core.package ? `game\\xbox-${core.package}.json` : null,
            core.package ? t("sizes and SHA-256 of the files of your copy, without game content") : t("no manifest")],
          ["Python", info.launcher.python],
          [t("System"), info.launcher.platform],
        ]));
    }

    function whatItIs(info) {
      return ui.card({ title: t("What this is and what is not here"), icon: "shield-check" },
        h("ul", { class: "about-list" }, info.what_it_is.map((line) => h("li", {}, line))),
        ui.banner({ kind: "info", title: t("Unofficial project"), text: info.unofficial }));
    }

    function creditItem(item) {
      return h("li", { class: "about-credit" },
        h("p", { class: "about-credit__text" }, item.text),
        item.links.length
          ? h("div", { class: "about-credit__links" },
            item.links.map((link) => copyable(link.url, t`Copy address: ${link.text}`)))
          : null);
    }

    function credits(info) {
      const list = info.credits;
      const body = list.length
        ? h("ul", { class: "about-credits" }, list.map(creditItem))
        : ui.emptyState({ icon: "heart", title: t("Author list not read"),
          text: t("README.md and d3d12\\README.md have no Credits section."), compact: true });
      return ui.card({
        title: t("Authors and thanks"),
        subtitle: t("The launcher stands on the work of these people and projects. The text is taken from the repository's README.md and d3d12\\README.md ")
          + t("(in English, as there)."),
        icon: "heart",
      }, body,
      h("p", { class: "about-note" },
        t("Links do not open from the launcher window: copy the address and open it in a browser.")));
    }

    async function showLicence() {
      const data = await api.get("/api/appearance/licence");
      // The dialog lives outside .page-about (it is put on <body>), so its few looks are set here, from tokens.
      const text = h("pre", {
        class: "mono selectable", tabindex: "0", "aria-label": t("License text"),
        style: { margin: "0", whiteSpace: "pre-wrap", overflowWrap: "anywhere", color: "var(--text-2)",
          fontSize: "var(--text-s)", lineHeight: "1.5" },
      }, data.text);
      await ui.modal({
        title: t`License: ${data.id}`,
        icon: "file-text",
        size: "xl",
        body: [h("p", { class: "muted" }, t`The file ${data.file} from the repository root, unchanged.`), text],
        actions: [{ label: t("Close"), kind: "primary", value: true, autofocus: true }],
      }).open();
    }

    function licence(info) {
      const lic = info.licence;
      return ui.card({
        title: t("License"),
        icon: "file-text",
        actions: lic.present
          ? ui.button({ label: t("License text"), icon: "file-text", kind: "primary", onClick: showLicence })
          : null,
      },
      h("p", { class: "about-text" }, lic.notice),
      lic.present ? null : ui.banner({ kind: "warn", text: t("There is no LICENSE file in the repository root.") }),
      ui.kv([
        [t("License"), lic.id],
        [t("Documentation"), h("span", {}, info.docs.map((doc, i) => [i ? ", " : "", h("span", { class: "mono" }, doc)]))],
        [t("Launcher settings"), h("span", {}, info.launcher.settings_files.map((file, i) =>
          [i ? ", " : "", h("span", { class: "mono" }, file)]))],
      ]));
    }

    async function start() {
      try {
        const info = await api.get("/api/appearance/about");
        if (ctx.signal.aborted) {
          return;
        }
        host.replaceChildren(
          hero(info),
          ui.grid({ min: "28rem" }, versions(info), whatItIs(info)),
          credits(info),
          licence(info),
        );
      } catch (err) {
        if (!ctx.signal.aborted) {
          host.replaceChildren(ui.banner({
            kind: "bad",
            title: t("Information did not load"),
            text: err && err.message ? err.message : String(err),
            actions: ui.button({ label: t("Retry"), icon: "refresh", size: "s", onClick: start }),
          }));
        }
      }
    }

    start();
    return () => {};
  },
};
