// Cognac Launcher — page "Подбор настроек".
// This PC as backend/machine.py reads it (every adapter, the one a calculation is for, the one the runtime really
// used; processor, memory, monitor, drives; what the active runtime can do), a configuration named by hand, the
// player's wish (goal, output, frame cap), the plan as changes old → new with reasons, and the launch check: what
// the page shows, what the file holds and what a start gives the runtime. Nothing here starts the game.
// Backend: GET /api/tuning/state, /api/tuning/launch-check; POST /api/tuning/wish, /manual, /select, /apply, /undo,
// /save-profile, /profile/apply, /profile/delete (backend/tuning.py). The texts are Russian, as the Cognac pages are.

const NONE = "__none";          // «Моей модели нет»
const STATE_TONE = { yes: "ok", no: "bad", unknown: "warn" };

export default {
  id: "tuning",
  title: "Подбор настроек",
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
      title: "Подбор настроек",
      subtitle: "Настройки графики под это оборудование и вашу цель: что изменится, почему, и что на самом деле дойдёт до игры.",
      actions: ui.button({ label: "Обновить данные", icon: "refresh", onClick: () => load(true) }),
    }), body);

    const gb = (value, digits = 0) => (Number.isFinite(value) ? `${fmt.num(value, digits)} ГБ` : null);
    const mbAsGb = (value) => (Number.isFinite(value) ? `${fmt.num(value / 1024, 1)} ГБ` : null);

    async function load(refresh) {
      try {
        data = await api.get("/api/tuning/state", refresh ? { refresh: 1 } : null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          body.replaceChildren(ui.banner({ kind: "bad", title: "Данные не получены", text: err.message }));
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
        ariaLabel: "Видеокарта для подбора", value: pc.selected, block: true,
        options: adapters.map((x) => ({ value: x.id, label: `${x.name} · ${x.kind_name}${x.vram_gb ? ` · ${x.vram_gb} ГБ` : ""}` })),
        onChange: (id) => post("select", { adapter: id }),
      }) : null;
      const screens = pc.displays || [];
      const screenPick = screens.length > 1 ? ui.select({
        ariaLabel: "Монитор", value: pc.display ? pc.display.device : null,
        options: screens.map((s) => ({ value: s.device, label: `${s.monitor || s.device} · ${s.width}×${s.height}, ${s.refresh_hz} Гц` })),
        onChange: (device) => post("select", { display: device }),
      }) : null;
      const sameCard = used.known && a && (used.matches || []).includes(a.id);
      const drive = (d) => (d ? [d.path ? fmt.path(d.path, 46) : null, Number.isFinite(d.free_gb)
        ? `свободно ${fmt.num(d.free_gb, 1)} из ${fmt.num(d.total_gb, 0)} ГБ` : "нет данных"] : [null, "папка не задана"]);
      const game = drive(pc.drives && pc.drives.game);
      const cache = drive(pc.drives && pc.drives.cache);
      const rows = a ? [
        ["Видеокарта", pick || a.name, `${a.vendor_name} · ${a.kind_name} · ${a.class_name}`],
        ["Собственная видеопамять", a.vram_gb !== null && a.vram_gb !== undefined ? `${fmt.num(a.vram_gb, a.vram_gb < 2 ? 1 : 0)} ГБ`
          : null, a.vram_source ? { nvml: "по NVML", dxgi: "по DXGI (DedicatedVideoMemory)", registry: "по реестру" }[a.vram_source] : "не определена"],
        ["Общая память системы", mbAsGb(a.shared_mb), a.shared_mb ? "память ОЗУ, доступная адаптеру: в видеопамять не засчитывается" : null],
        ["Драйвер", a.driver, a.driver_windows && a.driver_windows !== a.driver ? `Windows: ${a.driver_windows}` : null],
        ["Идентификатор", h("span", { class: "mono" }, a.id), a.luid ? `LUID ${a.luid}` : null],
      ] : [["Видеокарта", null, "Windows не сообщила ни об одном аппаратном адаптере"]];
      rows.push(
        ["Адаптер последнего запуска", used.known ? used.name : "неизвестно",
          used.known ? `${sameCard ? "совпадает с выбранным" : "не тот, для которого идёт подбор"}${used.when ? ` · ${fmt.date(used.when)}` : ""}`
            : used.why],
        ["Процессор", pc.cpu.name, Number.isFinite(pc.cpu.cores) ? `${pc.cpu.cores} ядер, ${pc.cpu.threads} потоков`
          : (Number.isFinite(pc.cpu.threads) ? `${pc.cpu.threads} потоков` : null)],
        ["Оперативная память", gb(pc.ram.installed_gb), Number.isFinite(pc.ram.free_gb) ? `свободно ${fmt.num(pc.ram.free_gb, 1)} ГБ` : null],
        ["Монитор", screenPick || (pc.display ? `${pc.display.width}×${pc.display.height}, ${pc.display.refresh_hz} Гц` : null),
          pc.display ? (pc.display.monitor || pc.display.device) : "не определён"],
        ["Диск игры", game[1], game[0]],
        ["Диск кэша", cache[1], cache[0]],
      );
      const checks = ui.table({
        dense: true,
        columns: [
          { key: "label", label: "Проверка" },
          { key: "state", label: "Состояние", render: (r) => ui.chip({ label: r.state_text, tone: STATE_TONE[r.state] }) },
          { key: "text", label: "Что известно", render: (r) => h("span", {}, r.text,
            r.manual ? h("span", { class: "muted" }, " Выберите вручную ниже.") : null) },
        ],
        rows: pc.checks || [],
      });
      return ui.card({ title: "Оборудование", icon: "cpu",
        subtitle: { fixture: "Тестовые данные", dxgi: "Прочитано через DXGI, Direct3D 12 и NVML", registry: "Из реестра Windows: опрос DXGI ещё не ответил",
          none: "Оборудование не прочитано" }[pc.source] },
      ui.kv(rows), (pc.notes || []).map((text) => h("p", { class: "muted" }, text)),
      h("h3", { class: "tu-sub" }, "Возможности в активном рантайме"), checks);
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
        ui.field({ label: "Видеокарта", hint: "Если вашей карты нет в списке, выберите «Моей модели нет» и укажите её класс и память.",
          control: ui.select({ value: manual.card || NONE, disabled: !manual.enabled, block: true,
            options: [{ value: NONE, label: "Моей модели нет" }, ...lists.cards.map((c) => ({ value: c.value, label: c.label }))],
            onChange: (value) => send(value === NONE ? { card: "", vram_gb: null } : { card: value, vram_gb: null }) }) }),
        card ? null : ui.field({ label: "Класс видеокарты", control: ui.select({ value: manual.class || "unknown", disabled: !manual.enabled,
          options: lists.classes, onChange: (value) => send({ class: value }) }) }),
        ui.field({ label: "Собственная видеопамять", hint: "Память самой карты. Общая память системы сюда не входит.",
          control: ui.select({ value: manual.vram_gb === null || manual.vram_gb === undefined ? "" : String(manual.vram_gb),
            disabled: !manual.enabled || (!card && ["integrated", "unknown"].includes(manual.class || "unknown")), placeholder: "не указана",
            options: vramList.map((v) => ({ value: String(v), label: `${v} ГБ` })), onChange: (value) => send({ vram_gb: Number(value) }) }) }),
        ui.field({ label: "Процессор", control: ui.select({ value: manual.cpu || "", disabled: !manual.enabled, placeholder: "как определено",
          options: lists.cpu, onChange: (value) => send({ cpu: value }) }) }),
        ui.field({ label: "Оперативная память", control: ui.select({ value: manual.ram_gb ? String(manual.ram_gb) : "", disabled: !manual.enabled,
          placeholder: "как определено", options: lists.ram.map((v) => ({ value: String(v), label: `${v} ГБ` })),
          onChange: (value) => send({ ram_gb: Number(value) }) }) }),
      ];
      return ui.card({ title: "Ручной выбор", icon: "edit",
        subtitle: "Расчёт пойдёт для указанной конфигурации. Диагностика выше продолжит показывать реальное оборудование.",
        actions: ui.toggle({ checked: manual.enabled, label: "Считать для другой конфигурации", onChange: (on) => send({ enabled: on }) }) },
      ...controls);
    }

    // ---------------------------------------------------------------- the wish

    function wishCard(wish) {
      return ui.card({ title: "Цель", icon: "target" },
        ui.field({ label: "Что важнее", hint: "«Плавность» и «Баланс» снижают масштаб рендера; разрешение вывода остаётся вашим.",
          control: ui.segmented({ value: wish.goal, options: wish.goals, onChange: (goal) => post("wish", { goal }) }) }),
        ui.field({ label: "Разрешение", hint: "Размер картинки на выходе. Подбор его сам не меняет.",
          control: ui.segmented({ value: wish.target, options: wish.targets, onChange: (target) => post("wish", { target }) }) }),
        ui.field({ label: "Желаемый лимит FPS", hint: "Это цель, а не обещание и не замер.",
          control: ui.select({ value: wish.fps_cap === null ? "" : String(wish.fps_cap), placeholder: "не задан",
            options: wish.caps.map((c) => ({ value: String(c.value), label: `${c.label} кадров/с` })),
            onChange: (value) => post("wish", { fps_cap: Number(value) }) }) }));
    }

    // ---------------------------------------------------------------- the plan

    async function apply() {
      const keys = data.plan.changes.filter((c) => !unticked.has(c.key)).map((c) => c.key);
      const picked = data.plan.changes.filter((c) => keys.includes(c.key));
      if (!picked.length) {
        ctx.toast("Не отмечено ни одной строки.", "warn");
        return;
      }
      const yes = await ctx.confirm({ title: "Применить выбранные настройки?",
        text: `${data.plan.label}. ${data.plan.restart_note} Прежние значения сохранятся: их вернёт кнопка «Вернуть предыдущие настройки».`,
        items: picked.map((c) => `${c.label}: ${c.old_text} → ${c.new_text}`), confirmLabel: "Применить" });
      if (yes) {
        await post("apply", { confirm: true, keys });
        unticked = new Set();
        ctx.toast("Настройки сохранены: подействуют со следующего запуска.", "ok");
        if (drawSwitches) {
          drawSwitches();
        }
      }
    }

    async function saveProfile() {
      const box = ui.input({ value: `${data.plan.goal_name} ${data.plan.output_name}`, maxLength: 40, ariaLabel: "Имя профиля", block: true });
      const ok = await ui.modal({ title: "Сохранить как профиль", icon: "save", body: h("div", { class: "stack" },
        h("p", { class: "muted" }, "Сохраняются значения из подбора, а не текущие настройки игры. Файл настроек игры при этом не меняется."), box),
      actions: [{ label: "Отмена", value: false }, { label: "Сохранить", kind: "primary", value: true, autofocus: true }] }).open();
      if (ok) {
        await post("save-profile", { name: (box.control || box).value });
        ctx.toast("Профиль сохранён.", "ok");
      }
    }

    async function undo() {
      const u = data.undo;
      const yes = await ctx.confirm({ title: "Вернуть предыдущие настройки?", text: "Вернутся значения, которые были до последнего применения.",
        items: u.changes.map((c) => `${c.label}: ${c.now_text} → ${c.back_text}`), confirmLabel: "Вернуть" });
      if (yes) {
        await post("undo", { confirm: true });
        ctx.toast("Прежние настройки возвращены.", "ok");
        if (drawSwitches) {
          drawSwitches();
        }
      }
    }

    function planCard(plan) {
      const parts = [];
      if (plan.prompt) {
        parts.push(ui.banner({ kind: "warn", title: "Уточните конфигурацию", text: plan.prompt }));
      }
      if (plan.warnings.length) {
        parts.push(ui.banner({ kind: "warn", title: "Обратите внимание",
          text: h("ul", { class: "tu-list" }, plan.warnings.map((text) => h("li", {}, text))) }));
      }
      parts.push(h("ul", { class: "tu-list muted" }, plan.reasons.map((r) => h("li", { class: r.tone ? `tu-tone-${r.tone}` : "" }, r.text))));
      if (plan.changes.length) {
        parts.push(ui.table({
          dense: true,
          columns: [
            { key: "take", label: "", width: "2.5rem", render: (r) => h("input", { type: "checkbox", checked: !unticked.has(r.key),
              "aria-label": `Применить: ${r.label}`, onChange: (e) => { if (e.target.checked) { unticked.delete(r.key); } else { unticked.add(r.key); } } }) },
            { key: "label", label: "Параметр", render: (r) => h("span", {}, r.label,
              r.restart ? h("span", { class: "tu-restart", title: "Действует после перезапуска игры" }, " ⟳") : null) },
            { key: "old_text", label: "Сейчас" },
            { key: "new_text", label: "Станет", render: (r) => h("strong", {}, r.new_text) },
            { key: "why", label: "Почему", render: (r) => h("span", { class: "muted" }, r.why || "") },
          ],
          rows: plan.changes,
        }));
        parts.push(h("p", { class: "muted" }, `⟳ ${plan.restart_note}${data.game_running ? " Игра сейчас запущена: изменения увидите после перезапуска." : ""}`));
      } else {
        parts.push(ui.emptyState({ compact: true, icon: "check-circle", title: "Менять нечего",
          text: "Настройки игры уже совпадают с подбором для этой цели." }));
      }
      const m = data.measured;
      parts.push(ui.grid({ min: "16rem" },
        ui.stat({ label: "Цель: лимит FPS", value: String(plan.fps_cap.value), unit: "кадров/с", hint: "ограничение сверху, не результат" }),
        ui.stat({ label: "Замер", value: m.available ? fmt.fps(m.fps) : null, unit: "кадров/с", why: m.text,
          hint: m.available ? `${m.profile || ""}${m.when ? ` · ${fmt.date(m.when)}` : ""}${m.frame_generation ? " · базовый FPS, без кадров генерации" : ""}` : null }),
        ui.stat({ label: "Вывод и рендер", value: `${plan.output_name}`, hint: plan.render ? `рендер ${plan.render.replace("x", "×")}` : "рендер игры", plain: true })));
      parts.push(ui.row(
        ui.button({ label: "Применить", icon: "check", kind: "primary", disabled: !plan.changes.length, onClick: apply }),
        ui.button({ label: "Сохранить как профиль", icon: "save", onClick: saveProfile }),
        ui.button({ label: "Вернуть предыдущие настройки", icon: "undo", disabled: !data.undo || data.undo.other_runtime || !data.undo.changes.length,
          title: data.undo ? (data.undo.other_runtime ? "Сохранено для другого рантайма" : "") : "Подбор ещё ничего не применял", onClick: undo })));
      if (!data.can_write) {
        parts.push(h("p", { class: "muted" }, "Режим просмотра: «Применить» ответит отказом, файл настроек игры не меняется."));
      }
      if (data.saved.length) {
        parts.push(h("h3", { class: "tu-sub" }, "Сохранённые профили"), ui.table({
          dense: true,
          columns: [
            { key: "name", label: "Профиль" },
            { key: "summary", label: "Значения", render: (r) => h("span", { class: "muted" }, r.summary) },
            { key: "act", label: "", render: (r) => ui.row(
              ui.button({ label: "Применить", size: "s", onClick: async () => {
                if (await ctx.confirm({ title: `Применить профиль «${r.name}»?`, text: `${r.summary}. ${data.plan.restart_note}`, confirmLabel: "Применить" })) {
                  await post("profile/apply", { name: r.name, confirm: true });
                } } }),
              ui.button({ label: "Удалить", size: "s", kind: "ghost", onClick: async () => {
                if (await ctx.confirm({ title: `Удалить профиль «${r.name}»?`, text: "Удаляется только запись лаунчера; настройки игры не меняются.", danger: true, confirmLabel: "Удалить" })) {
                  await post("profile/delete", { name: r.name, confirm: true });
                } } })) },
          ],
          rows: data.saved,
        }));
      }
      const who = plan.adapter ? `${plan.adapter.name}${plan.by_hand ? " (указана вручную)" : ""}` : "адаптер не определён";
      return ui.card({ title: "Что изменится", icon: "sliders", subtitle: `Расчёт для: ${who}, ${plan.output_name}, цель «${plan.goal_name}».`,
        actions: ui.chip({ label: plan.label, tone: plan.measured_basis ? "ok" : (plan.basis === "general" ? "warn" : "accent") }) }, ...parts);
    }

    // ---------------------------------------------------------------- the launch check

    async function runCheck() {
      check = await api.get("/api/tuning/launch-check", null, { signal: ctx.signal });
      render();
    }

    function checkCard() {
      const parts = [h("p", { class: "muted" }, "Сравнивает три места: что показывает страница, что записано в cognac-settings.json и что запуск передаст "
        + "Cognac.exe. Игра не запускается: показывается сама команда.")];
      if (!check) {
        parts.push(ui.button({ label: "Проверить", icon: "search", onClick: runCheck }));
      } else if (!check.active) {
        parts.push(ui.banner({ kind: "info", text: check.text }));
      } else {
        for (const p of check.problems) {
          parts.push(ui.banner({ kind: "bad", title: "Запуск остановится", text: `${p.text} ${p.fix || ""}` }));
        }
        parts.push(h("p", { class: "tu-effective" }, check.effective), h("p", { class: "muted" }, check.mode));
        const env = check.user_env;
        const overridden = Object.entries(env.overridden || {});
        const own = Object.entries(env.own || {});
        if (overridden.length || own.length || env.user_ps1) {
          parts.push(ui.banner({ kind: "info", title: "Ваш user.env",
            text: h("ul", { class: "tu-list" },
              overridden.map(([name, pair]) => h("li", {}, `${name}=${pair[0]} — при запуске из лаунчера побеждает профиль: ${pair[1] === null || pair[1] === undefined ? "переменная снимается" : pair[1]}`)),
              own.map(([name, value]) => h("li", {}, `${name}=${value} — останется в силе: настройки лаунчера эту переменную не задают`)),
              env.user_ps1 ? h("li", {}, "В папке рантайма есть user.ps1: это скрипт, заранее прочитать его нельзя; он выполняется до настроек профиля.") : null) }));
        }
        parts.push(ui.table({
          dense: true,
          columns: [
            { key: "label", label: "Настройка" },
            { key: "page_text", label: "На странице" },
            { key: "file_text", label: "В файле", render: (r) => h("span", { class: r.state === "differs" ? "tu-tone-bad" : "" }, r.file_text) },
            { key: "start", label: "При запуске", render: (r) => (r.start ? h("span", { class: "mono" }, r.start)
              : h("span", { class: "muted" }, r.why || "не передаётся")) },
            { key: "last", label: "Последний запуск", render: (r) => (r.last_state === null || r.last_state === undefined ? h("span", { class: "muted" }, "—")
              : h("span", { class: r.last_state === "ok" ? "tu-tone-ok" : "tu-tone-warn" }, r.last_state === "ok" ? "так же" : `было: ${r.last === null || r.last === undefined ? "не задано" : r.last}`)) },
          ],
          rows: check.rows,
        }));
        if (check.options.length) {
          parts.push(h("p", { class: "muted" }, `В файл настроек игры (${check.preset}) будут дописаны строки: ${check.options.join("; ")}.`));
        }
        for (const note of check.notes) {
          parts.push(h("p", { class: "muted" }, note));
        }
        const last = check.last;
        parts.push(h("p", {}, last ? `Последний запуск (${fmt.date(last.when)}): вывод ${last.resolution ? last.resolution.replace("x", "×") : "не записан"}`
          + `${last.render ? `, рендер ${last.render.replace("x", "×")} (${last.upscaler})` : ", масштабирование в журнале не отмечено"}`
          + ` · совпало ${last.matches} из ${last.total} переменных.` : "Журнала последнего запуска нет: сравнить с тем, что получил рантайм, пока не с чем."));
        if (check.command) {
          parts.push(h("h3", { class: "tu-sub" }, "Команда запуска (ничего не запускается)"), h("pre", { class: "mono selectable tu-command" }, check.command.map((word) => (/\s/.test(word) ? `"${word}"` : word)).join(" ")));
        }
        parts.push(ui.button({ label: "Проверить снова", icon: "refresh", size: "s", onClick: runCheck }));
      }
      return ui.card({ title: "Проверка запуска", icon: "shield-check" }, ...parts);
    }

    // ---------------------------------------------------------------- the page

    function render() {
      const pc = data.pc;
      const parts = [];
      if (pc.fixture) {
        parts.push(ui.banner({ kind: "info", title: "Тестовые данные оборудования", text: `${pc.fixture.note}: ${pc.fixture.title}.` }));
      }
      // (What must be said before a start, a chosen upscaler without its library, is shown by the shell on every page.)
      parts.push(hardwareCard(pc));
      if (!data.active) {
        parts.push(ui.banner({ kind: "info", title: "Подбор работает для рантайма Cognac",
          text: "Активный рантайм — не пакет Cognac. Оборудование показано, а настройки подбираются на странице «Графика».",
          actions: ui.button({ label: "Выбрать рантайм", size: "s", onClick: () => ctx.go("settings") }) }));
        body.replaceChildren(...parts);
        return;
      }
      parts.push(h("div", { class: "grid tu-two" }, manualCard(data.manual), wishCard(data.wish)));
      parts.push(planCard(data.plan));
      parts.push(ui.card({ title: "Отдельные переключатели", icon: "bolt",
        subtitle: "Генерация кадров, Reflex 2 Frame Warp и Neural Rendering подбором не включаются: каждая — отдельное решение." }, switchBox));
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
