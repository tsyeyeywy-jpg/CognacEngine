
use super::limit::Limit;
use super::metrics::{Snapshot, Vram};
use super::{Cause, words};
use crate::overlay::painted::canvas::{Align, Canvas, Face};
use larp_core::i18n::text;

const WIDTH: u32 = 394;
const HEIGHT: u32 = 713 + LIMIT as u32;
const PAD: f32 = 14.0;
const ROW: f32 = 17.0;
/// The height of the section on what limits the frame rate: its heading and
/// its rows. The sections under it stand this much lower.
const LIMIT: f32 = 23.0 + 5.0 * ROW;
const BACKDROP: [u8; 3] = [18, 21, 27];
const TEXT: [u8; 3] = [229, 237, 244];
const MUTED: [u8; 3] = [156, 172, 188];
const DIM: [u8; 3] = [110, 129, 144];
const ACCENT: [u8; 3] = [107, 228, 211];
const LINE: [u8; 3] = [54, 72, 86];
const WARN: [u8; 3] = [252, 203, 99];
const HOT: [u8; 3] = [255, 128, 101];
const GOOD: [u8; 3] = [110, 227, 168];

pub(super) struct Layout {
    scale: f32,
    output: (u32, u32),
}

impl Layout {
    pub(super) fn for_output((width, height): (u32, u32)) -> Self {
        let scale = (height as f32 / 1080.0).sqrt().clamp(0.68, 1.65)
            .min(width.saturating_sub(32) as f32 / WIDTH as f32)
            .min(height.saturating_sub(32) as f32 / HEIGHT as f32);
        Self { scale: scale.max(0.10), output: (width, height) }
    }

    fn px(&self, units: f32) -> u32 {
        (units * self.scale).round() as u32
    }

    pub(super) fn size(&self) -> (u32, u32) {
        (self.px(WIDTH as f32), self.px(HEIGHT as f32))
    }

    pub(super) fn graph(&self) -> [u32; 4] {
        [self.px(PAD), self.px(112.0), self.px(WIDTH as f32 - PAD), self.px(162.0)]
    }

    pub(super) fn paint<'a>(&'a self, canvas: &'a mut Option<Canvas>, snapshot: &Snapshot) -> &'a [u8] {
        let (width, height) = self.size();
        if canvas.as_ref().is_none_or(|c| (c.w, c.h) != (width, height)) {
            *canvas = Some(Canvas::new(width, height));
        }
        let c = canvas.as_mut().expect("created above");
        c.face = Face::Mono;
        c.k = self.scale;
        let mut paint = Paint { layout: self, c };
        paint.background();
        paint.readout(snapshot);
        // The D3D12 blend pass takes straight alpha; retain the same worker
        // pixel storage and convert it in place before updating the upload.
        for p in paint.c.px.chunks_exact_mut(4) {
            let a = u32::from(p[3]).max(1);
            for channel in &mut p[..3] {
                *channel = (u32::from(*channel) * 255).div_ceil(a).min(255) as u8;
            }
        }
        &paint.c.px
    }
}

struct Paint<'a> {
    layout: &'a Layout,
    c: &'a mut Canvas,
}

impl Paint<'_> {
    fn rect(&mut self, left: f32, top: f32, right: f32, bottom: f32, [r, g, b]: [u8; 3], a: u8) {
        let [x0, y0, x1, y1] = [left, top, right, bottom].map(|n| self.layout.px(n));
        let premul = |c| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        let pixel = [premul(r), premul(g), premul(b), a];
        let w = self.c.w as usize;
        for y in y0..y1.min(self.c.h) {
            let offset = y as usize * w;
            for p in self.c.px[(offset + x0.min(self.c.w) as usize) * 4..(offset + x1.min(self.c.w) as usize) * 4]
                .chunks_exact_mut(4)
            {
                p.copy_from_slice(&pixel);
            }
        }
    }

    fn background(&mut self) {
        let w = WIDTH as f32;
        let h = HEIGHT as f32;
        self.c.px.fill(0);
        self.rect(3.0, 0.0, w - 3.0, h, BACKDROP, 231);
        self.rect(0.0, 3.0, 3.0, h - 3.0, BACKDROP, 231);
        self.rect(w - 3.0, 3.0, w, h - 3.0, BACKDROP, 231);
        self.rect(3.0, 0.0, 75.0, 2.0, ACCENT, 255);
        self.rect(PAD, 112.0, w - PAD, 162.0, [12, 16, 21], 243);
        self.rect(PAD, 136.0, w - PAD, 137.0, [29, 38, 47], 245);
        self.rect(PAD, 161.0, w - PAD, 162.0, LINE, 255);
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f32, y: f32, font: f32, weight: i32, color: [u8; 3], align: Align, text: &str) {
        let k = self.layout.scale;
        self.c.text(x * k, y * k, font * k, weight, color, 1.0, align, text);
    }

    fn heading(&mut self, y: f32, title: &str) {
        self.rect(PAD, y, WIDTH as f32 - PAD, y + 1.0, LINE, 255);
        self.text(PAD, y + 4.0, 12.0, 700, ACCENT, Align::Left, title);
    }

    fn pair(&mut self, y: f32, left: f32, right: f32, label: &str, value: &str, lc: [u8; 3], vc: [u8; 3]) {
        self.text(left, y, 12.0, 400, lc, Align::Left, label);
        self.text(right, y, 12.0, 400, vc, Align::Right, value);
    }

    fn row(&mut self, y: f32, label: &str, value: &str, color: [u8; 3]) {
        self.pair(y, PAD, WIDTH as f32 - PAD, label, value, MUTED, color);
    }

    fn split(&mut self, y: f32, a: (&str, &str, [u8; 3]), b: (&str, &str, [u8; 3])) {
        self.pair(y, PAD, 188.0, a.0, a.1, MUTED, a.2);
        self.pair(y, 207.0, WIDTH as f32 - PAD, b.0, b.1, MUTED, b.2);
    }

    fn readout(&mut self, s: &Snapshot) {
        let t = s.timing;
        let right = WIDTH as f32 - PAD;
        self.text(PAD, 10.0, 12.0, 700, ACCENT, Align::Left, "COGNAC");
        self.text(right, 10.0, 11.0, 400, MUTED, Align::Right, "D3D12");
        if let Some(clock) = &s.clock {
            self.text(right - 45.0, 10.0, 12.0, 400, TEXT, Align::Right, clock);
        }
        self.text(PAD, 25.0, 43.0, 700, TEXT, Align::Left, &number(t.current, 0, ""));
        self.text(125.0, 50.0, 15.0, 400, MUTED, Align::Left, "FPS");
        self.text(right, 28.0, 11.0, 400, MUTED, Align::Right, "LAST FRAME");
        self.text(right, 43.0, 24.0, 700, frame_color(t.last_ms), Align::Right, &number(t.last_ms, 1, " ms"));

        let resolution = s.render.map_or_else(|| "N/A".to_owned(), |[rw, rh, ow, _oh]| {
            format!("{rw}x{rh}  /  {:.0}%", 100.0 * rw as f32 / ow as f32)
        });
        self.row(78.0, "Internal / scale", &resolution, TEXT);
        let (w, h) = self.layout.output;
        self.row(95.0, "Output | 192-frame graph", &format!("{w}x{h}"), DIM);
        self.split(166.0, ("Average FPS", &number(t.average, 1, ""), TEXT),
                   ("Max frame", &number(t.longest, 1, " ms"), frame_color(t.longest)));
        self.split(183.0, ("1% low", &number(t.low, 1, " FPS"), TEXT),
                   ("0.1% low", &number(t.low_tenth, 1, " FPS"), TEXT));

        self.heading(204.0, text("f9.limit.title"));
        self.row(223.0, text("f9.limit.row"), words::state(s.limit.limit), limit_color(s.limit.limit));
        self.row(240.0, text("f9.why.row"), &words::why(&s.limit), TEXT);
        self.row(257.0, text("f9.ram.row"), &words::pc_memory(&s.left), short_color(s.left.pc_short.is_some(), TEXT));
        self.row(274.0, text("f9.pipelines.row"), &words::pipelines(&s.held_up, s.pipeline.pending),
                 count_color(s.held_up.frames));
        self.row(291.0, words::REFLEX, &s.reflex.said(), if s.reflex == words::Reflex::On { GOOD } else { TEXT });

        self.heading(204.0 + LIMIT, "SYSTEM / RENDER");
        self.split(223.0 + LIMIT, ("CPU process", &number(s.cpu.usage.map(|v| v as f32), 1, "%"), TEXT),
                   ("GPU queues", &number(s.gpu_busy, 0, "%"), utilization(s.gpu_busy)));
        self.split(240.0 + LIMIT, ("CPU submit", &number(s.cpu_prep, 1, " ms"), TEXT),
                   ("GPU queue time", &number(s.gpu_ms, 1, " ms"), TEXT));
        let threads = s.cpu.threads.map_or_else(|| "N/A".to_owned(), |(running, total)| format!("{running}/{total}"));
        self.split(257.0 + LIMIT, ("Draw calls", &s.draw_calls.to_string(), TEXT),
                   ("Active threads", &threads, TEXT));
        let hottest = s.cpu.hottest.as_ref().map_or_else(|| "N/A".into(), |(id, name, usage)| {
            if name.is_empty() { format!("#{id}  {usage:.0}%") } else { format!("{}  {usage:.0}%", name.chars().take(25).collect::<String>()) }
        });
        self.row(274.0 + LIMIT, "Busiest thread", &hottest, TEXT);
        let [ram, commit] = s.memory.map_or(["N/A".to_owned(), "N/A".to_owned()], |(ram, commit)| [bytes(ram), bytes(commit)]);
        self.split(291.0 + LIMIT, ("RAM resident", &ram, TEXT), ("Private commit", &commit, TEXT));

        self.heading(312.0 + LIMIT, "GRAPHICS MEMORY");
        self.memory(331.0 + LIMIT, s.vram.as_ref(), short_color(s.left.card_short.is_some(), GOOD));

        self.heading(474.0 + LIMIT, "SHADERS / PIPELINES");
        let p = &s.pipeline;
        self.split(493.0 + LIMIT, ("Resident PSO", &p.resident.to_string(), TEXT),
                   ("Indexed cache", &p.cached.map_or("N/A".to_owned(), |n| n.to_string()), TEXT));
        self.split(510.0 + LIMIT, ("Pending PSO", &p.pending.to_string(), count_color(p.pending)),
                   ("PSO blob hits", &number(p.hit_rate.map(|v| v as f32), 1, "%"), TEXT));
        self.split(527.0 + LIMIT, ("Shader jobs", &p.compiling.to_string(), count_color(u64::from(p.compiling))),
                   ("Shader queue", "N/A", DIM));
        self.split(544.0 + LIMIT, ("Shader errors", &p.errors.to_string(), if p.errors > 0 { HOT } else { TEXT }),
                   ("PSO waiters", &p.blocked.to_string(), if p.blocked > 0 { HOT } else { TEXT }));
        self.split(561.0 + LIMIT, ("Shader build time", &work_time(p.translation_ms), TEXT),
                   ("In-play PSO build", &work_time(p.psos_ms), TEXT));

        self.heading(583.0 + LIMIT, "STUTTER DIAGNOSTICS");
        self.split(602.0 + LIMIT, ("Stutters", &t.stutters.to_string(), count_color(t.stutters)),
                   ("Severe", &t.severe.to_string(), if t.severe > 0 { HOT } else { TEXT }));
        let last = t.last_stall.map(|(us, _)| us as f32 / 1000.0);
        let longest = (t.longest_stall > 0).then_some(t.longest_stall as f32 / 1000.0);
        self.split(619.0 + LIMIT, ("Longest stall", &number(longest, 0, " ms"), frame_color(longest)),
                   ("Last stall", &number(last, 0, " ms"), frame_color(last)));
        self.row(636.0 + LIMIT, "Last stall cause", t.last_stall.map_or("N/A", |(_, cause)| match cause {
            Cause::Unknown => "Unknown",
            Cause::Pipeline => "Pipeline wait",
            Cause::GpuWait => "GPU fence wait",
            Cause::Streaming => "Streaming queue",
            Cause::CpuPrep => "CPU submission",
            Cause::Memory => "Memory (page faults)",
        }), if t.last_stall.is_some_and(|(_, cause)| cause == Cause::Pipeline) { HOT } else { TEXT });
        self.split(653.0 + LIMIT, ("CPU prep stalls", &t.bottlenecks[Cause::CpuPrep as usize].to_string(), TEXT),
                   ("GPU wait stalls", &t.bottlenecks[Cause::GpuWait as usize].to_string(), TEXT));
        self.split(670.0 + LIMIT, ("Streaming stalls", &t.bottlenecks[Cause::Streaming as usize].to_string(), TEXT),
                   ("Pipeline stalls", &t.bottlenecks[Cause::Pipeline as usize].to_string(),
                    if t.bottlenecks[Cause::Pipeline as usize] > 0 { HOT } else { TEXT }));
        self.split(687.0 + LIMIT, ("Memory stalls", &t.bottlenecks[Cause::Memory as usize].to_string(), TEXT),
                   ("Unknown stalls", &t.bottlenecks[Cause::Unknown as usize].to_string(), TEXT));
    }

    fn memory(&mut self, y: f32, mem: Option<&Vram>, available: [u8; 3]) {
        let value = |f: fn(&Vram) -> u64| mem.map_or("N/A".to_owned(), |m| bytes(f(m)));
        self.split(y, ("Local allocated", &value(|m| m.used), TEXT), ("Local budget", &value(|m| m.budget), TEXT));
        self.split(y + ROW, ("Available VRAM", &value(|m| m.available), available), ("Shared GPU", &value(|m| m.shared), TEXT));
        self.split(y + ROW * 2.0, ("Atlas / alias", &value(|m| m.atlas), [237, 195, 120]),
                   ("Graphics heap", &value(|m| m.heap), [137, 197, 244]));
        self.split(y + ROW * 3.0, ("Texture objects", &value(|m| m.objects), [249, 164, 115]),
                   ("Streamed textures", &value(|m| m.streaming), [114, 194, 245]));
        self.split(y + ROW * 4.0, ("Geometry", &value(|m| m.geometry), [191, 168, 245]),
                   ("Ray tracing", &value(|m| m.ray_tracing), [250, 152, 171]));
        self.split(y + ROW * 5.0, ("Free heap space", &value(|m| m.free), [139, 203, 214]),
                   ("Other pools", &value(|m| m.other), [166, 191, 156]));
        self.row(y + ROW * 6.0, "Unassigned local memory", &value(|m| m.unnamed), DIM);
        self.split(y + ROW * 7.0, ("Memory copies", &value(|m| m.copies), [135, 207, 175]),
                   ("Binding tables", &value(|m| m.bind), [156, 170, 230]));
    }
}

/// A state is no fault by itself: marked are the waits that stall, and dim
/// is what is not known yet.
fn limit_color(limit: Limit) -> [u8; 3] {
    match limit {
        Limit::Gpu | Limit::Cpu | Limit::Mixed => TEXT,
        Limit::Cap => GOOD,
        Limit::Pipelines | Limit::Streaming | Limit::Memory => HOT,
        Limit::NotEnough(_) => DIM,
    }
}

/// Memory that has been short for a while ([`super::notice`]) is marked.
fn short_color(short: bool, usual: [u8; 3]) -> [u8; 3] {
    if short { WARN } else { usual }
}

fn utilization(value: Option<f32>) -> [u8; 3] {
    match value {
        Some(v) if v >= 97.0 => WARN,
        Some(_) => GOOD,
        None => DIM,
    }
}

fn frame_color(value: Option<f32>) -> [u8; 3] {
    match value {
        Some(v) if v >= 50.0 => HOT,
        Some(v) if v >= 25.0 => WARN,
        Some(_) => GOOD,
        None => DIM,
    }
}

fn count_color(count: u64) -> [u8; 3] {
    if count == 0 { TEXT } else { WARN }
}

fn number(v: Option<f32>, decimals: usize, unit: &str) -> String {
    v.map_or_else(|| "N/A".into(), |v| format!("{v:.decimals$}{unit}"))
}

fn bytes(n: u64) -> String {
    if n >= 1 << 30 { format!("{:.2} GiB", n as f64 / (1u64 << 30) as f64) }
    else { format!("{:.0} MiB", n as f64 / (1u64 << 20) as f64) }
}

fn work_time(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.1} s", ms / 1000.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_rasterizes_at_each_output_size() {
        use crate::overlay::cognac::limit::Verdict;
        use crate::overlay::cognac::metrics::{Cpu, Pipeline};
        use crate::overlay::cognac::notice::{HeldUp, Memory};
        let out = std::env::var_os("COGNAC_PANEL_PICTURES");
        if out.is_some() {
            // The pictures in COGNAC_LANGUAGE's language, as the panel's.
            larp_core::i18n::initialize(None);
        }
        let snapshot = Snapshot {
            clock: Some(larp_core::i18n::format("f9.clock.weather", &[&"14:35", &text("f9.weather.tropical_storm")])),
            reflex: words::Reflex::Asked(text("status.reflex_next_frame").to_owned()),
            timing: super::super::Timings { current: Some(60.0), average: Some(57.0), last_ms: Some(16.7),
                low: Some(54.0), low_tenth: Some(48.0), longest: Some(82.0), stutters: 4, severe: 1,
                longest_stall: 82_000, last_stall: Some((82_000, Cause::Pipeline)), bottlenecks: [1, 3, 0, 0, 0, 2] },
            limit: Verdict { limit: Limit::Mixed, share: 9.6, ms: 5.7, busy: Some(99.0), pace_us: 8_333 },
            left: Memory { card: Some([7 << 30, 11 << 30]), pc: Some([10 << 30, 21 << 30]), ..Memory::default() },
            held_up: HeldUp { frames: 3, longest_us: 244_100, last: None },
            cpu: Cpu { usage: Some(18.4), threads: Some((17, 64)), hottest: Some((1634, "game-render".to_owned(), 72.5)) },
            memory: Some((7 << 30, 9 << 30)),
            vram: Some(Vram { used: 7 << 30, budget: 11 << 30, available: 4 << 30, shared: 640 << 20,
                atlas: 480 << 20, heap: 174 << 20, objects: 740 << 20, streaming: 2 << 30,
                geometry: 840 << 20, ray_tracing: 410 << 20, free: 310 << 20,
                copies: 647 << 20, bind: 190 << 20, other: 237 << 20, unnamed: 200 << 20 }),
            gpu_busy: Some(94.0), gpu_ms: Some(15.7), cpu_prep: Some(2.7), draw_calls: 6730,
            render: Some([1280, 720, 1920, 1080]),
            pipeline: Pipeline { resident: 6588, cached: Some(89_500), pending: 13,
                hit_rate: Some(98.2), compiling: 3, translation_ms: 145.2, psos_ms: 3_500.0,
                errors: 0, blocked: 1 },
        };
        let mut canvas = None;
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let layout = Layout::for_output((w, h));
            let (pw, ph) = layout.size();
            let rgba = layout.paint(&mut canvas, &snapshot);
            assert_eq!(rgba.len(), (pw * ph * 4) as usize);
            assert!(rgba.chunks_exact(4).any(|p| p[3] == 231));
            assert!(rgba.chunks_exact(4).any(|p| p[0] > 200 && p[3] > 240));
            if let Some(dir) = &out {
                let mut ppm = format!("P6 {pw} {ph} 255\n").into_bytes();
                for p in rgba.chunks_exact(4) {
                    let a = u16::from(p[3]);
                    ppm.extend(p[..3].iter().map(|&n| ((u16::from(n) * a + 50 * (255 - a)) / 255) as u8));
                }
                std::fs::write(std::path::Path::new(dir).join(format!("cognac-f9-{w}x{h}.ppm")), ppm).unwrap();
            }
        }
    }

    #[test]
    fn layout_fits_supported_outputs_with_a_margin() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let layout = Layout::for_output((w, h));
            let (pw, ph) = layout.size();
            let [x0, y0, x1, y1] = layout.graph();
            assert!(pw + 24 < w && ph + 24 < h);
            assert!(x0 < x1 && x1 < pw && y0 < y1 && y1 < ph);
        }
    }
}

