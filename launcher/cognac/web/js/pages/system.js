// Cognac Launcher — page "Оборудование" (owner: MONITOR).
// What this PC can do, read through the system's own interfaces by backend/gpu_probe.py (DXGI and Direct3D 12
// CheckFeatureSupport, NVML, IOCTL_STORAGE_QUERY_PROPERTY, EnumDisplaySettings, GetSystemPowerStatus): the card, its
// driver and features, the processor, memory, drives and screens; the runtime's requirements; and "Подобрать
// профиль" (Auto Detect & Optimize), which says why it picks a profile and applies it only when asked.
// Backend: GET /api/hardware/capabilities, POST /api/hardware/capabilities/refresh and /api/hardware/optimize.

import { words as w } from "../presets.js";
import { t } from "../i18n.js";

const KIND_TEXT = { nvme: "NVMe", ssd: "SSD", hdd: t("HDD (hard disk)"), unknown: t("not detected") };
const ARCH_TEXT = { turing: "Turing (RTX 20)", ampere: "Ampere (RTX 30)", ada: "Ada Lovelace (RTX 40)",
  blackwell: "Blackwell (RTX 50)" };
const VENDOR_TEXT = { nvidia: "NVIDIA", amd: "AMD", intel: "Intel", other: t("other") };

export default {
  id: "system",
  title: "Настройка ПК",
  icon: "cpu",
  order: 16,

  async mount(el, ctx) {
    const { ui, fmt, api } = ctx;
    const { h } = ui;
    let answer = null;

    const refreshBtn = ui.button({ label: t("Check again"), icon: "refresh", onClick: refresh });
    const applyBtn = ui.button({ label: t("Pick and apply"), icon: "sparkles", kind: "primary", onClick: apply });
    const ve = await api.get("/api/runtimes/cognac",null,{signal:ctx.signal});
    el.append(ui.pageHeader({
      title: w("My PC","Мой ПК"),
      subtitle: ve.active ? "Диагностика драйвера, памяти, шейдеров и файлов сборки. Настройки Windows не меняются." : t("What the graphics card, processor, memory and drives of this PC can do — from the system's own answers, not from ")
        + t("the model name — and which graphics profile suits them."),
      actions: ve.active ? null : ui.row(refreshBtn, applyBtn),
    }));
    const summary=h("div",{class:"hardware-summary"}),setup=h("div");
    el.append(summary,setup);
    let serial=0;
    async function describe(){
      const index=++serial;
      const [pc,info]=await Promise.all([api.get("/api/hardware/pc",null,{signal:ctx.signal}),
        api.get("/api/hardware/facts",null,{signal:ctx.signal})]);
      if(ctx.signal.aborted||index!==serial)return;
      const os=info.facts?.os||{},adapter=pc.adapter;
      const gb=n=>Number.isFinite(n)?fmt.num(n,1)+" "+w("GiB","ГиБ"):null;
      const row=(ic,title,text,sub)=>h("div",{class:"hw-line"},ui.icon(ic),h("div",{},
        h("small",{},title),h("strong",{},text||"—"),h("small",{},sub.filter(Boolean).join(" · "))));
      const select=pc.adapters.length>1?ui.select({value:pc.selected_by==="auto"?"":pc.selected,
        ariaLabel:w("GPU for recommendations","Видеокарта для подбора"),
        options:[{label:w("Automatic","Автоматически"),value:""},...pc.adapters.map(a=>({value:a.id,label:a.name,hint:a.kind_name}))],
        onChange:async adapter=>{
          await api.post("/api/hardware/pc/select",{adapter});
          await describe();
        }}):null;
      summary.replaceChildren(
        h("div",{class:"hw-summary-head"},h("strong",{},w("Detected hardware","Обнаруженные устройства")),
          h("small",{},pc.fixture?w("Test data","Тестовые данные"):pc.source==="registry"?w("Windows registry","Реестр Windows"):pc.source.toUpperCase()),
          ...(select?[h("span",{},w("Recommendations for","Подбор настроек для")),select]:[])),
        row("gpu",w("Graphics card","Видеокарта"),adapter?.name,[gb(adapter?.vram_gb),adapter?.driver&&w("Driver ","Драйвер ")+adapter.driver]),
        row("cpu",w("Processor","Процессор"),pc.cpu.name,[pc.cpu.cores&&pc.cpu.cores+w(" cores"," ядер"),pc.cpu.threads&&pc.cpu.threads+w(" threads"," потоков")]),
        row("memory",w("Memory","Оперативная память"),gb(pc.ram.total_gb),[gb(pc.ram.free_gb)&&w("Free ","Свободно ")+gb(pc.ram.free_gb)]),
        row("windows",w("Operating system","Операционная система"),os.name,[os.version,os.build]));
      if(pc.adapters.length>1)summary.append(h("p",{},w("The selection guides recommendations. Windows chooses the GPU for the game.",
        "Этот выбор влияет на рекомендации. Карту для игры выбирает Windows.")));
    }
    ctx.on("changed",event=>{if(event?.module==="hardware")describe().catch(ui.report);});
    await describe();
    if (ve.active) { await (await import("../cognac.js")).pc(setup,ctx,describe); return; }
    const body = h("div", { class: "stack" }, ui.skeleton({ height: "12rem" }));
    el.append(body);

    async function load() {
      try {
        answer = await api.get("/api/hardware/capabilities", null, { signal: ctx.signal });
      } catch (err) {
        if (!err.aborted) {
          body.replaceChildren(ui.banner({ kind: "bad", title: t("Information not received"), text: err.message }));
        }
        return;
      }
      render();
    }

    async function refresh() {
      const started = await api.post("/api/hardware/capabilities/refresh", {});
      const job = await ctx.trackJob(started.job, () => {});
      if (job.state === "done" && job.result && !job.result.ok) {
        ctx.toast(job.result.error || t("The query failed."), "bad");
      }
      await load();
    }

    async function apply() {
      const explained = answer && answer.explain;
      if (!explained) {
        ctx.toast(t("Information about this PC has not been collected yet."), "warn");
        return;
      }
      const yes = await ctx.confirm({
        title: t`Apply the "${explained.name}" profile?`,
        text: t`${explained.reason}\n\nThe profile can be changed at any time on the "Graphics" page; diagnostic `
          + t("settings stay as they are."),
        confirmLabel: t("Apply"),
      });
      if (!yes) {
        return;
      }
      const result = await api.post("/api/hardware/optimize", { apply: true });
      if (result.applied) {
        ctx.toast(t`Profile "${result.profile_name || explained.name}" selected.`, "ok");
      }
      await load();
    }

    const yesNo = (value, yes = t("present", 1), no = t("no")) => (value === true ? yes : value === false ? no : "—");
    const okChip = (ok) => (ok === true ? ui.chip({ label: t("yes"), tone: "ok", icon: "check" })
      : ok === false ? ui.chip({ label: t("no"), tone: "bad", icon: "x" }) : ui.chip({ label: t("unknown") }));

    function explainCard(explained) {
      if (!explained) {
        return ui.card({ title: t("Profile selection"), icon: "sparkles" },
          ui.emptyState({ compact: true, icon: "clock",
            title: answer.reading ? t("Information is still being collected") : t("Selection not available"),
            text: answer.reading ? t("The system query takes a few seconds after the launcher starts.")
              : t("The graphics card's capabilities were not read, and a profile is not picked from the card's name alone. ")
                + t("Press \"Check again\" or choose a profile on the \"Graphics\" page.") }));
      }
      const parts = [];
      if (explained.blockers.length) {
        parts.push(ui.banner({ kind: "bad", title: t("The runtime will not run on this PC"),
          text: h("ul", { class: "sy-list" }, explained.blockers.map((t) => h("li", {}, t))) }));
      }
      parts.push(h("p", { class: "sy-reason" }, explained.reason));
      parts.push(ui.table({
        dense: true,
        columns: [
          { key: "label", label: t("What was taken into account") },
          { key: "value", label: t("Value"), render: (r) => r.value || "—" },
          { key: "effect", label: t("Effect"), render: (r) => h("span", { class: r.tone ? `sy-tone-${r.tone}` : "" },
            r.effect || "") },
        ],
        rows: explained.factors,
      }));
      if (explained.warnings.length) {
        parts.push(ui.banner({ kind: "warn", title: t("Please note"),
          text: h("ul", { class: "sy-list" }, explained.warnings.map((t) => h("li", {}, t))) }));
      }
      if (explained.suggest && explained.suggest.fps_cap) {
        parts.push(h("p", { class: "muted" }, t`A frame limit of ${explained.suggest.fps_cap} fps will be set if `
          + t("the profile suggests it.")));
      }
      const current = ctx.state() && ctx.state().config;
      return ui.card({
        title: t("Profile selection"), icon: "sparkles",
        subtitle: explained.measured ? t("This card has measurements on the owner's PC (RTX 3060 12 GB).")
          : t("This card has no measurements: the choice is made by its capabilities, not by frame numbers."),
        actions: ui.row(ui.chip({ label: `${explained.name}`, tone: "accent" }),
          ui.button({ label: t("Choose manually"), size: "s", kind: "ghost", onClick: () => ctx.go("graphics") })),
      }, ...parts, current && current.profile_name
        ? h("p", { class: "muted" }, t`Currently selected: ${current.profile_name}.`) : null);
    }

    function gpuCard(gpu, caps) {
      if (!gpu) {
        return ui.card({ title: t("Graphics card"), icon: "gpu" }, ui.banner({ kind: "warn",
          text: (caps.errors && (caps.errors.dxgi || caps.errors.d3d12)) || t("No graphics card with Direct3D 12 was found.") }));
      }
      const rows = [
        [t("Model"), gpu.name, VENDOR_TEXT[gpu.vendor] || null],
        [t("Video memory"), Number.isFinite(gpu.vram_gb) ? t`${fmt.num(gpu.vram_gb, 1)} GB` : null],
        [t("Driver"), gpu.driver, gpu.driver_umd && gpu.driver_umd !== gpu.driver ? gpu.driver_umd : null],
        [t("Direct3D level"), gpu.feature_level],
        [t("Shader model"), gpu.shader_model],
        [t("Mesh shaders"), gpu.mesh_shaders ? t`tier ${gpu.mesh_shaders}` : t("no")],
        [t("Ray tracing (DXR)"), gpu.raytracing_tier ? t`tier ${gpu.raytracing_tier}` : t("no"),
          t("the runtime does not use it: the game traverses its own BVH")],
        [t("Architecture"), ARCH_TEXT[gpu.architecture] || gpu.architecture],
        [t("DLSS (upscaling)"), yesNo(gpu.dlss, t("supported by the card"), t("no")),
          gpu.dlss ? t("needs a build with DLSS: checked on the \"Installation\" page") : null],
        [t("DLSS frame generation", 1), yesNo(gpu.dlss_frame_generation, t("supported by the card"), t("no")),
          gpu.dlss_frame_generation ? null : t("only RTX 40 and RTX 50")],
        [t("Memory bus"), gpu.memory_bus_bits ? t`${gpu.memory_bus_bits} bit` : null],
        [t("Bandwidth"), gpu.bandwidth_gbs ? t`${fmt.int(gpu.bandwidth_gbs)} GB/s` : null,
          gpu.bandwidth_gbs ? t("from the bus width and the highest memory clock from NVML") : null],
        [t("Connection"), gpu.pcie],
        [t("Laptop"), yesNo(gpu.laptop, t("yes"), t("no")), gpu.laptop_why],
      ];
      return ui.card({ title: t("Graphics card"), icon: "gpu" }, ui.kv(rows),
        gpu.d3d12_error ? ui.banner({ kind: "warn", text: `Direct3D 12: ${gpu.d3d12_error}` }) : null);
    }

    function requirementsCard(caps) {
      return ui.card({ title: t("Runtime requirements"), icon: "shield",
        subtitle: t("d3d12\\README.md: Windows 10/11 x64, AVX2, Direct3D 12 with shader model 6.6 and mesh shaders.") },
      ui.table({
        dense: true,
        columns: [
          { key: "label", label: t("Requirement") },
          { key: "value", label: t("This PC has"), render: (r) => r.value || "—" },
          { key: "ok", label: t("Met"), render: (r) => okChip(r.ok) },
          { key: "note", label: "", render: (r) => (r.note ? h("span", { class: "muted" }, r.note) : "") },
        ],
        rows: caps.requirements || [],
      }));
    }

    function cpuCard(caps, workers) {
      const cpu = caps.cpu || {};
      const ram = caps.ram || {};
      const gbText = (v, d = 1) => (Number.isFinite(v) ? t`${fmt.num(v, d)} GB` : null);
      return ui.card({ title: t("Processor and memory"), icon: "memory" }, ui.kv([
        [t("Processor"), cpu.name],
        [t("Cores and threads"), Number.isFinite(cpu.cores) ? t`${cpu.cores} cores, ${cpu.threads} threads` : null],
        ["AVX2", yesNo(cpu.avx2)],
        ["AVX-512", yesNo(cpu.avx512f)],
        [t("RAM"), gbText(ram.total_gb, 0), Number.isFinite(ram.free_gb) ? t`${fmt.num(ram.free_gb, 1)} GB free` : null],
        [t("Committable memory (commit)"), gbText(ram.commit_limit_gb, 0),
          Number.isFinite(ram.commit_free_gb) ? t`${fmt.num(ram.commit_free_gb, 1)} GB free` : null],
        [t("Shader build processes"), workers ? String(workers.count) : null, workers ? workers.rule : null],
      ]));
    }

    function drivesCard(caps) {
      return ui.card({ title: t("Drives"), icon: "hard-drive" }, ui.table({
        dense: true, empty: t("No drives found."),
        columns: [
          { key: "drive", label: t("Drive") },
          { key: "kind", label: t("Type"), render: (r) => KIND_TEXT[r.kind] || "—" },
          { key: "model", label: t("Model"), render: (r) => r.model || "—" },
          { key: "free_gb", label: t("Free"), align: "right",
            render: (r) => (Number.isFinite(r.free_gb) ? t`${fmt.num(r.free_gb, 1)} of ${fmt.num(r.total_gb, 0)} GB` : "—") },
        ],
        rows: caps.drives || [],
      }));
    }

    function displaysCard(caps) {
      return ui.card({ title: t("Displays"), icon: "monitor" }, ui.table({
        dense: true, empty: t("No displays found."),
        columns: [
          { key: "monitor", label: t("Display"), render: (r) => r.monitor || r.device },
          { key: "mode", label: t("Mode"), render: (r) => t`${r.width}×${r.height}, ${r.refresh_hz} Hz` },
          { key: "adapter", label: t("Graphics card"), render: (r) => r.adapter || "—" },
          { key: "primary", label: "", render: (r) => (r.primary ? ui.chip({ label: t("primary"), tone: "accent" }) : "") },
        ],
        rows: caps.displays || [],
      }));
    }

    function render() {
      const caps = answer.capabilities;
      refreshBtn.setDisabled(Boolean(answer.reading));
      applyBtn.setDisabled(!answer.explain || answer.explain.blockers.length > 0);
      const parts = [explainCard(answer.explain)];
      if (!caps) {
        parts.push(ui.banner({ kind: answer.reading ? "info" : "warn",
          title: answer.reading ? t("Querying the system…") : t("PC capabilities were not read"), text: answer.error }));
        body.replaceChildren(...parts);
        return;
      }
      parts.push(requirementsCard(caps));
      parts.push(h("div", { class: "grid sy-two" }, gpuCard(caps.gpu, caps), cpuCard(caps, answer.workers)));
      // By its id, not by its name: a second card of the same model is another card.
      const others = (caps.gpus || []).filter((g) => !caps.gpu || (g.id ? g.id !== caps.gpu.id : g.name !== caps.gpu.name));
      if (others.length) {
        parts.push(ui.card({ title: t("Other graphics cards"), icon: "gpu" }, ui.kv(others.map((g) => [g.name,
          Number.isFinite(g.vram_gb) ? t`${fmt.num(g.vram_gb, 1)} GB` : null,
          g.kind === "integrated" ? t("integrated or secondary") : null]))));
      }
      parts.push(h("div", { class: "grid sy-two" }, drivesCard(caps), displaysCard(caps)));
      const errors = Object.entries(caps.errors || {});
      if (errors.length) {
        parts.push(ui.card({ title: t("What could not be read"), icon: "alert" },
          ui.kv(errors.map(([key, text]) => [key, String(text)]))));
      }
      parts.push(h("p", { class: "muted" }, t`Read: ${fmt.date(caps.read_at)}.`));
      body.replaceChildren(...parts);
    }

    ctx.on("changed", (data) => {
      if (!data || !data.module || data.module === "hardware" || data.module === "config") {
        load();
      }
    });
    await load();
    return () => {};
  },
};
