//! What the panel shows, read from the running renderer: every value is
//! what the part itself says of its state now, never the settings' word
//! for it; what is not known says so.

use std::time::Instant;

use super::super::cognac::Cause;
use super::config::{Act, Config, Mode};
use super::layout::gib;
use super::sensors::{self, Card, Engines, Memory, Sensors, Threads};
use super::stats::Reading;
use crate::host::Host;
use crate::hostmem::{Place, Pool};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    Live,
    Paused,
    #[default]
    Waiting,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tone {
    #[default]
    Plain,
    On,
    Off,
    Warn,
    Bad,
    Accent,
}

pub(super) type Row = (&'static str, String, Tone);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Section {
    /// Its name in the settings' file ([`super::config::SECTIONS`]).
    pub key: &'static str,
    pub title: &'static str,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Analysis {
    pub verdict: &'static str,
    pub tone: Tone,
    /// The dearest stage and its time.
    pub dearest: String,
    pub target: f32,
}

impl Default for Analysis {
    fn default() -> Self {
        Analysis { verdict: "INSUFFICIENT DATA", tone: Tone::Off, dearest: String::new(), target: 33.33 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Snapshot {
    pub state: State,
    /// The key that shows and hides the panel.
    pub key: String,
    pub fps: Option<f32>,
    pub ms: Option<f32>,
    /// With frame generation: the frames shown, and whose they are.
    pub generated: Option<(Option<f32>, String)>,
    pub low_1: Option<f32>,
    pub low_01: Option<f32>,
    pub cpu_ms: Option<f32>,
    pub gpu_ms: Option<f32>,
    pub percentiles: Option<[f32; 4]>,
    pub hitches: u64,
    pub freezes: u64,
    pub hitches_per_minute: Option<f32>,
    pub analysis: Analysis,
    pub warning: Option<String>,
    pub card: Card,
    pub display: Vec<Row>,
    /// Used and the budget it is held against, in bytes.
    pub vram: (u64, u64),
    /// The budget is the launch's own, not the system's.
    pub budget_set: bool,
    pub ram: u64,
    pub build: String,
    pub details: Vec<Section>,
}

/// What is known from the start on.
struct Machine {
    card: String,
    driver: String,
    processor: String,
    physical: u64,
    refresh: Option<u32>,
}

pub(super) struct Reader {
    sensors: Sensors,
    machine: Machine,
    began: Instant,
    /// The neural model's and the upscaler's counts at the last look, and
    /// when each last went on.
    neural: (u64, Option<Instant>),
    upscaled: (u64, Option<Instant>),
    presents: Option<(Instant, u64)>,
    shown: Option<f32>,
    latency: Option<crate::reflex::Measured>,
    latency_at: Option<Instant>,
    /// The device was lost: looked at each second.
    lost: (Option<Instant>, bool),
}

/// The build as the panel says it: `v1.4.0.9-city` is 1.4.0.9.
fn build() -> String {
    let name = crate::host::build_name();
    let name = name.strip_prefix('v').unwrap_or(name);
    name.split('-').next().unwrap_or(name).to_owned()
}

/// The profile by its key in the launcher (`COGNAC_PROFILE_NAME`), beside
/// the console the title was told it runs on.
fn profile(key: Option<&str>, console: &str) -> String {
    let console = console.trim_start_matches("Xbox ");
    let Some(key) = key.map(str::trim).filter(|k| !k.is_empty()) else { return console.to_owned() };
    // As the launcher's list has it.
    if let Some(city) = crate::cardmem::CITY.iter().find(|c| c.key == key) {
        return city.name.into();
    }
    if key == crate::cardmem::RAY_TRACED {
        return "RTX 3060 — 1440p RT".into();
    }
    if key == crate::cardmem::OPTIMIZED {
        return "RTX 3060 Optimized 1440p".into();
    }
    if key == crate::cardmem::OPTIMIZED_RT {
        return "RTX 3060 Optimized 1440p — Quality RT".into();
    }
    let words: Vec<String> = key
        .split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            // (1440p, 25: as they are.)
            w if w.starts_with(|c: char| c.is_ascii_digit()) => w.to_owned(),
            w => w[..1].to_ascii_uppercase() + &w[1..],
        })
        .collect();
    let name = words.join(" ");
    // A profile named after the other console does not run as one.
    if name.starts_with("Series ") && !name.starts_with(console) {
        return format!("{console} ({name})");
    }
    name
}

/// NVIDIA's version as it writes it: 61088 is 610.88.
fn driver(version: Option<u32>) -> String {
    version.map_or_else(|| "N/A".into(), |v| format!("{}.{:02}", v / 100, v % 100))
}

impl Reader {
    pub(super) fn new(host: &Host) -> Reader {
        // SAFETY: a plain query of the device.
        let luid = unsafe { host.device.GetAdapterLuid() };
        let hw = crate::hwinfo::detect();
        Reader {
            sensors: Sensors::new(luid),
            machine: Machine {
                card: hw.gpu.clone(),
                driver: driver(host.nvidia_driver_version()),
                processor: sensors::processor(),
                physical: hw.vram_mb << 20,
                refresh: hw.display.map(|d| d.refresh_hz).filter(|&hz| hz > 0),
            },
            began: Instant::now(),
            neural: (0, None),
            upscaled: (0, None),
            presents: None,
            shown: None,
            latency: None,
            latency_at: None,
            lost: (None, false),
        }
    }

    pub(super) fn read(&mut self, host: &Host, c: &Config, r: &Reading, feed: &Feed, output: (u32, u32), top: (f32, u32)) -> Snapshot {
        let detailed = c.mode == Mode::Advanced;
        self.sensors.read(detailed || c.shows("cpu") || c.shows("analysis"), detailed);
        let now = Instant::now();
        let going = |seen: &mut (u64, Option<Instant>), count: u64| {
            if count != seen.0 {
                *seen = (count, Some(now));
            }
            seen.1.is_some_and(|at| now.duration_since(at).as_secs_f32() < 3.0)
        };
        let neural = crate::nr::standing();
        let neural_runs = going(&mut self.neural, neural.runs);
        let (dispatches, failed) = crate::dlss::overlay_dispatches();
        let upscaling = going(&mut self.upscaled, dispatches);
        if self.latency_at.is_none_or(|at| now.duration_since(at).as_millis() >= 480) {
            self.latency = crate::reflex::measured();
            self.latency_at = Some(now);
        }
        if self.lost.0.is_none_or(|at| now.duration_since(at).as_secs() >= 1) {
            // SAFETY: a plain query of the device.
            self.lost = (Some(now), unsafe { host.device.GetDeviceRemovedReason() }.is_err());
        }
        let (per, name, _, _) = super::super::perf::generation();
        let presents = super::super::perf::presents();
        if let Some((at, was)) = self.presents {
            let passed = now.duration_since(at).as_secs_f32();
            if passed >= 0.45 {
                self.shown = Some((presents - was) as f32 / passed);
                self.presents = Some((now, presents));
            }
        } else {
            self.presents = Some((now, presents));
        }
        let engines = self.sensors.engines;
        let share = |ms: f32, e: &Engines| (ms / e.over_ms).clamp(0.0, 1.0);
        // The driver's own measure of the card's work on a frame where Reflex
        // gives it, else the 3D engine's running time spread over the frames.
        let engine_ms = engines.zip(r.ms).map(|(e, ms)| share(e.graphics, &e) * ms);
        let gpu_ms = self.latency.map(|l| l.card).or(engine_ms);
        let busiest = self.sensors.threads.as_ref().and_then(|t| t.busiest.clone());
        let cpu_ms = busiest.as_ref().zip(r.ms).map(|((_, share), ms)| share * ms);
        let figures = crate::cardmem::last_figures();
        let vram = figures.map_or((0, 0), |f| (f.used, f.budget));
        let state = match () {
            _ if self.lost.1 => State::Error,
            _ if r.ms.is_none() || feed.quiet => State::Waiting,
            _ if feed.playing == Some(false) => State::Paused,
            _ => State::Live,
        };
        let generated = (per > 1).then(|| (self.shown, format!("{name} FG {per}x")));
        let sizes = crate::dlss::overlay_sizes().filter(|_| upscaling);
        let signals = Signals {
            r,
            cpu: busiest.as_ref().map(|b| b.1),
            gpu: engines.map(|e| share(e.graphics, &e)),
            load: self.sensors.card.load,
            over_budget: vram.1 > 0 && vram.0 > vram.1,
            faults: self.sensors.faults_a_second,
            cap: feed.cap,
            cpu_ms,
            gpu_ms,
        };
        let target = 1000.0 / c.target_fps.max(1) as f32;
        let analysis = if c.shows("analysis") || detailed { analyse(&signals, target) } else { Analysis::default() };
        let warning = c.warnings.then(|| warn(&self.sensors.card, r, vram, state, target)).flatten();
        let display = display_rows(output, sizes, feed, Upscaling { neural, neural_runs, failed });
        let mut s = Snapshot {
            state,
            key: c.keys[Act::Toggle as usize].text(),
            fps: r.fps,
            ms: r.ms,
            generated,
            low_1: r.low_1,
            low_01: r.low_01,
            cpu_ms,
            gpu_ms,
            percentiles: r.percentiles,
            hitches: r.hitches,
            freezes: r.freezes,
            hitches_per_minute: r.hitches_per_minute,
            analysis,
            warning,
            card: self.sensors.card.clone(),
            display,
            vram,
            budget_set: figures.is_some_and(|f| f.budget < f.system),
            ram: self.sensors.memory.resident,
            build: build(),
            details: Vec::new(),
        };
        if detailed {
            s.details = self.details(host, c, r, feed, &s, Upscaling { neural, neural_runs, failed }, sizes, engine_ms, top);
        }
        s
    }

    #[allow(clippy::too_many_arguments)]
    fn details(
        &self,
        host: &Host,
        c: &Config,
        r: &Reading,
        feed: &Feed,
        s: &Snapshot,
        up: Upscaling,
        sizes: Option<[u32; 4]>,
        engine_ms: Option<f32>,
        (graph_top, frame_number): (f32, u32),
    ) -> Vec<Section> {
        let plain = |name: &'static str, value: String| {
            let tone = if value == "N/A" { Tone::Off } else { Tone::Plain };
            (name, value, tone)
        };
        let count = |name: &'static str, n: u64, bad: Tone| (name, n.to_string(), if n > 0 { bad } else { Tone::Plain });
        let card = &self.sensors.card;
        let memory = &self.sensors.memory;
        let threads: Option<&Threads> = self.sensors.threads.as_ref();
        let engines = self.sensors.engines;
        let per_frame = |ms: f32| engines.zip(r.ms).map(|(e, frame)| ms / e.over_ms * frame);
        let warp = crate::framewarp::overlay_stats();

        let mut out = Vec::new();
        out.push(Section {
            key: "cpu_timing",
            title: "CPU TIMING",
            rows: vec![
                plain("Busiest thread", unit(s.cpu_ms, 1, " ms")),
                plain("Its name", threads.and_then(|t| t.busiest.as_ref()).map_or("N/A".into(), |b| format!("{} {:.0}%", b.0, b.1 * 100.0))),
                plain("Submit prep", unit(feed.prep_ms, 1, " ms")),
                plain("Threads active", threads.map_or("N/A".into(), |t| format!("{} / {}", t.active, t.all))),
                plain("All threads", threads.map_or("N/A".into(), |t| format!("{:.1} cores", t.sum))),
                plain("Draw calls", feed.draws.to_string()),
            ],
        });
        out.push(Section {
            key: "gpu_timing",
            title: "GPU TIMING",
            rows: vec![
                plain("Work per frame", unit(s.gpu_ms, 1, " ms")),
                plain("Measured by", if self.latency.is_some() { "Reflex report" } else if engine_ms.is_some() { "Engine time" } else { "N/A" }.into()),
                plain("3D engine", unit(engine_ms, 1, " ms")),
                (
                    "Other programs",
                    unit(engines.and_then(|e| per_frame(e.others)), 1, " ms"),
                    if engines.is_some_and(|e| e.others > e.over_ms * 0.05) { Tone::Warn } else { Tone::Plain },
                ),
                plain("Compute engines", unit(engines.and_then(|e| per_frame(e.compute)), 1, " ms")),
                plain("Copy engines", unit(engines.and_then(|e| per_frame(e.copy)), 1, " ms")),
                plain("Queues occupied", unit(feed.busy, 0, " %")),
                plain("Fence wait", unit(feed.fence_ms, 1, " ms")),
                plain("Neural model", unit(up.neural.model_ms, 1, " ms")),
                plain("Tick to GPU done", unit(self.latency.map(|l| l.tick_to_done), 1, " ms")),
                plain("Submit to GPU start", unit(self.latency.map(|l| l.queued), 1, " ms")),
                plain("Warp pass", unit(warp.map(|w| w.gpu_us as f32 / 1000.0).filter(|v| *v > 0.0), 2, " ms")),
                plain("Input age at warp", unit(warp.map(|w| w.age_ms).filter(|v| *v > 0.0), 1, " ms")),
            ],
        });
        let [graphics, compute, _] = crate::pipeline::kept_and_capped();
        let [_, _, making, waiting] = crate::pipeline::host_counts();
        let (loaded, made, psos_ms, blocked, cached) = crate::pipeline::overlay_cache_counts();
        let (compiling, errors, translation_ns) = crate::pipeline::overlay_shader_counts();
        let hits = (loaded + made > 0).then(|| 100.0 * loaded as f32 / (loaded + made) as f32);
        out.push(Section {
            key: "pipelines",
            title: "SHADERS / PSO",
            rows: vec![
                plain("Resident PSO", (graphics + compute).to_string()),
                plain("Indexed cache", cached.map_or("N/A".into(), |n| n.to_string())),
                count("Being made", making, Tone::Warn),
                count("Queued", waiting, Tone::Warn),
                count("Shader jobs", u64::from(compiling), Tone::Warn),
                count("Shader errors", errors, Tone::Bad),
                plain("Cache hits", unit(hits, 1, " %")),
                count("Draws waiting", blocked, Tone::Bad),
                plain("Translated in", spent(translation_ns as f64 / 1e6)),
                plain("Made in play", spent(psos_ms)),
            ],
        });
        let by = |cause: Cause| r.by_cause[cause as usize];
        out.push(Section {
            key: "stalls",
            title: "STALLS",
            rows: vec![
                plain("Stutters", r.hitches.to_string()),
                count("Freezes", r.freezes, Tone::Warn),
                count("Pipeline", by(Cause::Pipeline), Tone::Warn),
                count("GPU fence", by(Cause::GpuWait), Tone::Warn),
                count("Memory", by(Cause::Memory), Tone::Warn),
                count("Streaming", by(Cause::Streaming), Tone::Warn),
                count("CPU submission", by(Cause::CpuPrep), Tone::Warn),
                plain("Unknown", by(Cause::Unknown).to_string()),
                plain("Longest", unit((r.longest_us > 0).then(|| r.longest_us as f32 / 1000.0), 0, " ms")),
                plain("Last", r.last.map_or("N/A".into(), |(us, cause)| format!("{} ms {}", us / 1000, cause_name(cause)))),
            ],
        });
        let sensor = |v: Option<f32>, digits, name| unit(v, digits, name);
        out.push(Section {
            key: "graphics",
            title: "GPU SENSORS",
            rows: vec![
                (
                    "Temperature",
                    sensor(card.celsius, 0, " °C"),
                    if card.celsius.is_none() { Tone::Off } else if card.celsius >= Some(83.0) { Tone::Warn } else { Tone::Plain },
                ),
                // (No public interface has it on this card: NVAPI's call for it is not documented.)
                plain("Hotspot", "N/A".into()),
                plain("Memory temp", sensor(card.memory_celsius, 0, " °C")),
                plain("Fan", sensor(card.fan, 0, " %")),
                plain("Memory clock", sensor(card.memory_mhz, 0, " MHz")),
                plain("Memory bus load", sensor(card.memory_load, 0, " %")),
                plain("Voltage", sensor(card.millivolts, 0, " mV")),
                plain("Power limit", sensor(card.limit_watts, 0, " W")),
                (
                    "Clocks held by",
                    card.held.map_or_else(|| "Nothing".into(), |h| h.0.into()),
                    if card.held.is_some_and(|h| h.1) { Tone::Warn } else { Tone::Plain },
                ),
                plain("Source", card.source.into()),
            ],
        });
        out.push(Section { key: "display", title: "DISPLAY / IMAGE", rows: self.image(sizes, up, s) });
        out.push(Section { key: "memory_detail", title: "MEMORY DETAIL", rows: self.memory(host, s, memory) });
        let session = r.session;
        out.push(Section {
            key: "system",
            title: "SESSION / SYSTEM",
            rows: vec![
                plain("Session", clock(session.us / 1_000_000)),
                plain("Average FPS", unit(session.mean(), 1, "")),
                plain("Slowest second", unit(session.slowest, 1, "")),
                plain("Fastest second", unit(session.fastest, 1, "")),
                plain("Frame number", frame_number.to_string()),
                plain("Graph top", format!("{graph_top:.0} ms · {} s", c.seconds)),
                plain("Limit", s.analysis.verdict.to_owned()),
                plain("Over target", unit(s.ms.map(|ms| (ms - s.analysis.target).max(0.0)), 1, " ms")),
                plain("GPU", self.machine.card.trim_start_matches("NVIDIA ").to_owned()),
                plain("Driver", self.machine.driver.clone()),
                plain("CPU", self.machine.processor.trim_start_matches("AMD ").trim_end_matches(" 8-Core Processor").to_owned()),
                plain("RAM", format!("{:.1} / {:.1} GiB", gib(memory.used), gib(memory.installed))),
                plain("Renderer", crate::host::build_name().to_owned()),
                plain("Process up", clock(self.began.elapsed().as_secs())),
            ],
        });
        out
    }

    fn image(&self, sizes: Option<[u32; 4]>, up: Upscaling, s: &Snapshot) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        let scale = sizes.map_or("N/A".into(), |[w, _, ow, _]| format!("{:.1} %", 100.0 * w as f32 / ow.max(1) as f32));
        rows.push(("Render scale", scale, Tone::Plain));
        rows.push(match sizes {
            // The buffers are made in whole blocks of 16: what is drawn in is less.
            Some([_, h, _, _]) if h % 16 != 0 => ("Buffer height", format!("{} for {h}", h.next_multiple_of(16)), Tone::Plain),
            Some([_, h, _, _]) => ("Buffer height", h.to_string(), Tone::Plain),
            None => ("Buffer height", "N/A".into(), Tone::Off),
        });
        let own = crate::dlss::upscaler() == 0;
        let is_dlss = crate::dlss::upscaler() == 1;
        rows.push(if is_dlss && sizes.is_some() {
            let same = sizes.is_some_and(|[w, _, ow, _]| w == ow);
            ("DLSS SR", format!("{} {}", if same { "DLAA" } else { "On, preset" }, crate::dlss::overlay_preset()), Tone::On)
        } else {
            ("DLSS SR", if own { "Off" } else { "Not running" }.into(), Tone::Off)
        });
        let (value, tone) = neural_state(up);
        rows.push(("Neural rendering", value, tone));
        rows.push(match &s.generated {
            Some((_, name)) => ("Frame generation", name.clone(), Tone::On),
            None => ("Frame generation", "Off".into(), Tone::Off),
        });
        rows.push(("Ray reconstruction", "Not in this build".into(), Tone::Off));
        let (vsync, tearing) = crate::host::present_mode();
        rows.push(("V-Sync", if vsync { "On" } else if tearing { "Off, tearing" } else { "Off" }.into(), Tone::Plain));
        rows.push(("Window", window().into(), Tone::Plain));
        let hdr = crate::hdr::hdr_active();
        rows.push(("Colour", if hdr { "HDR10" } else { "SDR" }.into(), if hdr { Tone::On } else { Tone::Plain }));
        rows.push(("Refresh rate", self.machine.refresh.map_or("N/A".into(), |hz| format!("{hz} Hz")), Tone::Plain));
        rows.push(match crate::rt::counters() {
            Some(_) => ("Ray tracing", "On".into(), Tone::On),
            None => ("Ray tracing", "Off".into(), Tone::Off),
        });
        rows.push(("Warp turn", unit(crate::framewarp::overlay_stats().map(|w| w.warp_deg), 2, "°"), Tone::Plain));
        rows
    }

    fn memory(&self, host: &Host, s: &Snapshot, memory: &Memory) -> Vec<Row> {
        let plain = |name: &'static str, value: String| (name, value, Tone::Plain);
        let account = crate::hostmem::now();
        let pool = |p: Pool| account.pools[p as usize][Place::Card as usize];
        let named = [Pool::Textures, Pool::Streamed, Pool::Geometry, Pool::RayTracing, Pool::Copies, Pool::Bind, Pool::AliasPool, Pool::FedHeap];
        let other: u64 = crate::hostmem::POOLS.iter().filter(|p| !named.contains(p)).map(|&p| pool(p)).sum();
        let shared = host.video_memory_groups().map_or(0, |g| g[1][1]);
        let faults = self.sensors.faults_a_second.map_or("N/A".into(), |f| format!("{:.0} / s", f));
        vec![
            plain("Physical VRAM", size(self.machine.physical)),
            plain("Whole card used", self.sensors.card.memory.map_or("N/A".into(), |m| size(m.0))),
            plain("Budget", size(s.vram.1)),
            (
                "Budget left",
                if s.vram.0 > s.vram.1 { format!("-{}", size(s.vram.0 - s.vram.1)) } else { size(s.vram.1 - s.vram.0) },
                if s.vram.0 > s.vram.1 { Tone::Bad } else { Tone::Plain },
            ),
            // Each pool once; what the heaps hold unused and what no pool names is apart.
            plain("Render targets", size(pool(Pool::Textures) + pool(Pool::AliasPool))),
            plain("Streamed textures", size(pool(Pool::Streamed))),
            plain("Geometry", size(pool(Pool::Geometry))),
            plain("Ray tracing", size(pool(Pool::RayTracing))),
            plain("Graphics heap", size(pool(Pool::FedHeap))),
            plain("Memory copies", size(pool(Pool::Copies))),
            plain("Binding tables", size(pool(Pool::Bind))),
            plain("Other pools", size(other)),
            plain("Free in heaps", size(account.free[Place::Card as usize])),
            plain("Unassigned", size(s.vram.0.saturating_sub(account.total(Place::Card)))),
            plain("Shared GPU memory", size(shared)),
            plain("Page faults", faults),
            plain("Working set", size(memory.resident)),
            plain("Private commit", size(memory.commit)),
            (
                "System commit",
                format!("{:.1} / {:.1} GiB", gib(memory.commit_all), gib(memory.commit_limit)),
                if memory.commit_limit > 0 && memory.commit_all as f64 > memory.commit_limit as f64 * 0.95 { Tone::Warn } else { Tone::Plain },
            ),
            plain("Evictions", "N/A".into()),
        ]
    }
}

/// What the present and the title's input tell the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Feed {
    /// No frame was presented lately.
    pub quiet: bool,
    /// The title is in play, where that is known.
    pub playing: Option<bool>,
    pub busy: Option<f32>,
    pub prep_ms: Option<f32>,
    pub fence_ms: Option<f32>,
    pub draws: u64,
    /// The frame rate the title is held to.
    pub cap: Option<f32>,
}

#[derive(Clone, Copy)]
struct Upscaling {
    neural: crate::nr::Standing,
    neural_runs: bool,
    failed: u64,
}

/// DLSS 5's neural rendering: running only while frames are evaluated.
fn neural_state(up: Upscaling) -> (String, Tone) {
    match up.neural {
        n if !n.asked => ("Off".into(), Tone::Off),
        n if n.starting => ("Starting".into(), Tone::Warn),
        n if n.for_generation => ("Off with frame generation".into(), Tone::Warn),
        n if !n.there => ("Unavailable".into(), Tone::Bad),
        n if n.paused => ("Paused".into(), Tone::Warn),
        _ if up.neural_runs => ("Running".into(), Tone::On),
        n if n.runs == 0 => ("Not started".into(), Tone::Warn),
        _ => ("Idle".into(), Tone::Off),
    }
}

fn display_rows(output: (u32, u32), sizes: Option<[u32; 4]>, feed: &Feed, up: Upscaling) -> Vec<Row> {
    let by = |w: u32, h: u32| format!("{w} × {h}");
    let console = crate::console::current().name();
    let key = crate::cardmem::city().map(|c| c.key.to_owned()).or_else(|| std::env::var("COGNAC_PROFILE_NAME").ok());
    let mut rows = vec![("Profile", profile(key.as_deref(), console), Tone::Plain), ("Output", by(output.0, output.1), Tone::Plain)];
    let idle = feed.playing == Some(false);
    rows.push(match sizes {
        Some([w, h, ..]) => ("Render", by(w, h), Tone::Plain),
        None => ("Render", if idle { "Menu" } else { "N/A" }.into(), Tone::Off),
    });
    rows.push(upscaler_row(crate::dlss::upscaler(), sizes, idle, up));
    let (asked, active, why) = crate::reflex::standing();
    rows.push(match (asked, active) {
        (0, _) => ("Reflex", "Off".into(), Tone::Off),
        (n, true) => ("Reflex", if n == 2 { "On + Boost" } else { "On" }.into(), Tone::On),
        (_, false) if why.is_some() => ("Reflex", "Unavailable".into(), Tone::Bad),
        (_, false) => ("Reflex", "Waiting".into(), Tone::Warn),
    });
    use crate::framewarp::WarpState as W;
    rows.push(match crate::framewarp::overlay_stats().map(|s| s.state) {
        None => ("Frame Warp", "Off".into(), Tone::Off),
        // (Ready: armed, and nothing to warp in the last frame.)
        Some(W::Active | W::Ready) => ("Frame Warp", "On".into(), Tone::On),
        Some(W::MissingDll) if !crate::framewarp::prepared() => ("Frame Warp", "Not started with the game".into(), Tone::Warn),
        Some(W::MissingDll) => ("Frame Warp", "Unavailable".into(), Tone::Bad),
        Some(W::NgxFailed) => ("Frame Warp", "Initialization failed".into(), Tone::Bad),
        Some(W::BlockedByFg | W::FieldRefused | W::Stretched) => ("Frame Warp", "Paused".into(), Tone::Warn),
        Some(W::CalibratingMouse) => ("Frame Warp", "Calibrating".into(), Tone::Warn),
    });
    rows
}

/// The upscaler's row. "DLSS 5" only while its neural model evaluates
/// frames: upscaling alone is DLSS.
fn upscaler_row(which: u32, sizes: Option<[u32; 4]>, idle: bool, up: Upscaling) -> Row {
    let name = match which {
        0 => return ("Upscaler", "Game's own".into(), Tone::Plain),
        1 => "DLSS",
        2 => "FSR",
        _ => "FSR (Ditto)",
    };
    let Some([w, _, ow, _]) = sizes else {
        let (value, tone) = if up.failed > 0 { ("Failed", Tone::Bad) } else { ("Standing by", Tone::Off) };
        return ("Upscaler", format!("{name}: {}", value.to_lowercase()), if idle { Tone::Off } else { tone });
    };
    if which != 1 {
        return ("Upscaler", name.into(), Tone::Plain);
    }
    let n = up.neural;
    match n {
        _ if n.asked && up.neural_runs => ("Upscaler", "DLSS 5".into(), Tone::Plain),
        _ if n.asked && n.starting => ("Upscaler", "DLSS (5 starting)".into(), Tone::Plain),
        _ if n.asked && n.for_generation => ("Upscaler", "DLSS (5 off with FG)".into(), Tone::Warn),
        // The upscaler itself works then: only the model over its picture is not there.
        _ if n.asked && !n.there => ("Upscaler", "DLSS (no DLSS 5)".into(), Tone::Warn),
        _ if n.asked && n.paused => ("Upscaler", "DLSS (5 paused)".into(), Tone::Warn),
        _ if w == ow => ("Upscaler", "DLAA".into(), Tone::Plain),
        _ => ("Upscaler", "DLSS".into(), Tone::Plain),
    }
}

/// How the window stands on its screen.
fn window() -> &'static str {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW, GetWindowRect, WS_CAPTION};
    let Some(hwnd) = crate::host::shown_window() else { return "N/A" };
    // SAFETY: plain queries of a window of this process and its monitor.
    unsafe {
        let framed = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let mut at = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(hwnd, &mut at).is_err() || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool() {
            return "N/A";
        }
        let s = screen.rcMonitor;
        let whole = at.left <= s.left && at.top <= s.top && at.right >= s.right && at.bottom >= s.bottom;
        if framed || !whole { "Windowed" } else { "Borderless" }
    }
}

fn cause_name(cause: Cause) -> &'static str {
    match cause {
        Cause::Unknown => "unknown",
        Cause::Pipeline => "pipeline",
        Cause::GpuWait => "GPU fence",
        Cause::Streaming => "streaming",
        Cause::CpuPrep => "CPU submit",
        Cause::Memory => "memory",
    }
}

fn unit(v: Option<f32>, digits: usize, name: &str) -> String {
    v.filter(|v| v.is_finite()).map_or_else(|| "N/A".into(), |v| format!("{v:.digits$}{name}"))
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.2} GiB", gib(bytes)) } else { format!("{} MiB", bytes >> 20) }
}

fn spent(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.1} s", ms / 1000.0) }
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// What is measured beside the frame times, for the analysis.
struct Signals<'a> {
    r: &'a Reading,
    /// The busiest thread's and the 3D engine's share of the time.
    cpu: Option<f32>,
    gpu: Option<f32>,
    load: Option<f32>,
    over_budget: bool,
    faults: Option<f32>,
    cap: Option<f32>,
    cpu_ms: Option<f32>,
    gpu_ms: Option<f32>,
}

/// What holds the frame rate. A wait is named only when it explains much of
/// the graph's span, and a limit only when two measures agree.
fn analyse(s: &Signals, target: f32) -> Analysis {
    let mut a = Analysis { target, ..Analysis::default() };
    let (Some(ms), Some([p50, p95, ..])) = (s.r.ms, s.r.percentiles) else { return a };
    let (cpu, gpu) = (s.cpu.unwrap_or(0.0), s.gpu.unwrap_or(0.0));
    a.dearest = match (s.gpu_ms, s.cpu_ms) {
        (Some(g), Some(c)) if g >= c => format!("GPU work {g:.1} ms"),
        (_, Some(c)) => format!("Busiest thread {c:.1} ms"),
        (Some(g), None) => format!("GPU work {g:.1} ms"),
        _ => String::new(),
    };
    let of = |cause: Cause| s.r.explained[cause as usize];
    let gpu_full = gpu >= 0.90 && s.load.is_none_or(|l| l >= 90.0);
    let capped = s.cap.is_some_and(|cap| cap > 0.0 && (ms - 1000.0 / cap).abs() < 1000.0 / cap * 0.04);
    (a.verdict, a.tone) = if of(Cause::Pipeline) >= 0.12 {
        ("SHADER COMPILATION", Tone::Bad)
    } else if of(Cause::Streaming) >= 0.12 {
        ("STREAMING STALL", Tone::Bad)
    } else if of(Cause::Memory) >= 0.12 && (s.over_budget || s.faults.is_some_and(|f| f > 50_000.0)) {
        ("MEMORY PRESSURE", Tone::Bad)
    } else if capped && !gpu_full && cpu < 0.90 {
        ("FRAME LIMITER", Tone::On)
    } else if gpu_full {
        ("GPU LIMITED", Tone::Accent)
    } else if cpu >= 0.90 && gpu < 0.85 {
        ("CPU LIMITED", Tone::Warn)
    } else if of(Cause::GpuWait) >= 0.35 {
        ("GPU FENCE WAIT", Tone::Warn)
    } else if p95 > p50 * 1.6 {
        ("FRAME PACING ISSUE", Tone::Warn)
    } else if s.cpu.is_none() && s.gpu.is_none() {
        ("INSUFFICIENT DATA", Tone::Off)
    } else {
        ("BALANCED", Tone::On)
    };
    a
}

fn warn(card: &Card, r: &Reading, vram: (u64, u64), state: State, target: f32) -> Option<String> {
    if state == State::Error {
        return Some("GPU device lost".into());
    }
    if vram.1 > 0 && vram.0 > vram.1 {
        return Some(format!("VRAM over budget by {}", size(vram.0 - vram.1)));
    }
    if let Some((what, true)) = card.held {
        return Some(format!("GPU throttled: {what}"));
    }
    if r.hitches_per_minute.is_some_and(|n| n >= 12.0) {
        return Some(format!("Repeated stutters: {:.0} a minute", r.hitches_per_minute.unwrap_or(0.0)));
    }
    if let (Some(ms), Some([p50, ..])) = (r.ms, r.percentiles)
        && ms > p50 * 1.5
        && ms > target
    {
        return Some(format!("Frame time up to {ms:.0} ms"));
    }
    None
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The picture's own figures, to lay the panel beside it. In tests alone.
    pub(in super::super) fn of_the_picture() -> Snapshot {
        let row = |n, v: &str, t| (n, v.to_owned(), t);
        Snapshot {
            state: State::Live,
            key: "F9".into(),
            fps: Some(16.47),
            ms: Some(60.7),
            low_1: Some(11.8),
            low_01: Some(10.7),
            cpu_ms: Some(24.6),
            gpu_ms: Some(56.2),
            percentiles: Some([58.2, 69.2, 75.9, 93.2]),
            card: Card { load: Some(99.0), watts: Some(165.0), core_mhz: Some(2598.0), celsius: Some(71.0), source: "NVML", ..Card::default() },
            display: vec![
                row("Profile", "Series X Performance", Tone::Plain),
                row("Output", "2560 × 1440", Tone::Plain),
                row("Render", "1920 × 1080", Tone::Plain),
                row("Upscaler", "DLSS 5", Tone::Plain),
                row("Reflex", "On + Boost", Tone::On),
                row("Frame Warp", "On", Tone::On),
            ],
            vram: ((7.54 * (1u64 << 30) as f64) as u64, 8 << 30),
            ram: (16.32 * (1u64 << 30) as f64) as u64,
            build: "1.4.0.9".into(),
            ..Snapshot::default()
        }
    }

    fn reading(ms: f32, percentiles: [f32; 4]) -> Reading {
        Reading { ms: Some(ms), fps: Some(1000.0 / ms), percentiles: Some(percentiles), ..Reading::default() }
    }

    fn signals(r: &Reading) -> Signals<'_> {
        Signals { r, cpu: Some(0.4), gpu: Some(0.5), load: Some(60.0), over_budget: false, faults: Some(900.0), cap: None, cpu_ms: Some(20.0), gpu_ms: Some(30.0) }
    }

    #[test]
    fn a_limit_needs_measures_that_agree() {
        let r = reading(76.4, [75.0, 80.0, 90.0, 95.0]);
        let base = signals(&r);
        assert_eq!(analyse(&base, 33.33).verdict, "BALANCED");
        assert_eq!(analyse(&Signals { gpu: Some(0.98), load: Some(99.0), ..signals(&r) }, 33.33).verdict, "GPU LIMITED");
        // The engine busy with another program's work does not make the title card-bound.
        assert_eq!(analyse(&Signals { gpu: Some(0.98), load: Some(50.0), ..signals(&r) }, 33.33).verdict, "BALANCED");
        assert_eq!(analyse(&Signals { cpu: Some(0.97), ..signals(&r) }, 33.33).verdict, "CPU LIMITED");
        assert_eq!(analyse(&Signals { over_budget: true, ..signals(&r) }, 33.33).verdict, "BALANCED", "memory over its budget alone is no cause");
        let mut waits = r;
        waits.explained[Cause::Pipeline as usize] = 0.2;
        assert_eq!(analyse(&signals(&waits), 33.33).verdict, "SHADER COMPILATION");
        let held = reading(25.0, [25.0, 25.5, 26.0, 27.0]);
        assert_eq!(analyse(&Signals { cap: Some(40.0), ..signals(&held) }, 25.0).verdict, "FRAME LIMITER");
        assert_eq!(analyse(&signals(&reading(20.0, [18.0, 40.0, 50.0, 60.0])), 25.0).verdict, "FRAME PACING ISSUE");
        assert_eq!(analyse(&signals(&Reading::default()), 25.0).verdict, "INSUFFICIENT DATA");
    }

    #[test]
    fn dlss_5_is_named_only_while_its_model_runs() {
        let n = crate::nr::Standing { asked: true, there: true, runs: 10, ..Default::default() };
        let up = |neural, neural_runs| Upscaling { neural, neural_runs, failed: 0 };
        let sizes = Some([1920, 1080, 2560, 1440]);
        let value = |u| upscaler_row(1, sizes, false, u).1;
        assert_eq!(value(up(n, true)), "DLSS 5");
        assert_eq!(value(up(n, false)), "DLSS");
        assert_eq!(value(up(crate::nr::Standing { asked: false, ..n }, false)), "DLSS");
        assert_eq!(value(up(crate::nr::Standing { there: false, ..n }, false)), "DLSS (no DLSS 5)");
        assert_eq!(value(up(crate::nr::Standing { there: false, starting: true, ..n }, false)), "DLSS (5 starting)");
        assert_eq!(value(up(crate::nr::Standing { for_generation: true, ..n }, false)), "DLSS (5 off with FG)");
        assert_eq!(upscaler_row(1, Some([2560, 1440, 2560, 1440]), false, up(crate::nr::Standing { asked: false, ..n }, false)).1, "DLAA");
        assert_eq!(upscaler_row(1, None, false, up(n, true)).1, "DLSS: standing by");
        assert_eq!(upscaler_row(2, sizes, false, up(n, true)).1, "FSR");
    }

    #[test]
    fn names_are_said_as_people_know_them() {
        assert_eq!(profile(Some("series-x-performance"), "Xbox Series X"), "Series X Performance");
        assert_eq!(profile(Some("series-x-performance"), "Xbox Series S"), "Series S (Series X Performance)");
        assert_eq!(profile(Some("1440p-balanced"), "Xbox Series X"), "1440p Balanced");
        assert_eq!(profile(Some("rtx3060-1440p-rt"), "Xbox Series X"), "RTX 3060 — 1440p RT");
        assert_eq!(profile(Some("rtx3060-1440p"), "Xbox Series X"), "RTX 3060 Optimized 1440p");
        assert_eq!(profile(Some("rtx3060-1440p-quality"), "Xbox Series X"), "RTX 3060 Optimized 1440p — Quality RT");
        assert_eq!(profile(Some("city-stable-20"), "Xbox Series X"), "RTX 3060 — City Stable 20");
        assert_eq!(profile(Some("city-smooth-60"), "Xbox Series X"), "RTX 3060 — City Smooth 60");
        assert_eq!(profile(None, "Xbox Series X"), "Series X");
        assert_eq!(driver(Some(61088)), "610.88");
        assert_eq!(driver(None), "N/A");
        assert_eq!(clock(3_725), "1:02:05");
    }
}
