//! A benchmark: every title frame between two presses of its key, and the
//! sensors' figures beside them, written as a table of the frames (CSV) and
//! a summary (JSON) on the monitor's thread once it ends. It goes on with
//! the panel hidden, so that the panel's own cost can be measured.

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant, SystemTime};

use super::super::cognac::Cause;
use super::config::{Act, Config};
use super::snapshot::Snapshot;
use super::stats::{self, Summary, Window};

static RUNNING: AtomicBool = AtomicBool::new(false);
/// A benchmark that nobody ends stops by itself.
const LONGEST: Duration = Duration::from_secs(1_800);

pub(super) fn running() -> bool {
    RUNNING.load(Acquire)
}

pub(super) fn toggle() {
    RUNNING.fetch_xor(true, AcqRel);
}

/// The mean and the most of a figure over the benchmark.
#[derive(Clone, Copy, Default)]
struct Over {
    sum: f64,
    n: u32,
    most: f64,
}

impl Over {
    fn add(&mut self, v: Option<f64>) {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            (self.sum, self.n, self.most) = (self.sum + v, self.n + 1, self.most.max(v));
        }
    }

    fn json(&self) -> String {
        if self.n == 0 { "null".into() } else { format!("{{\"mean\": {:.2}, \"max\": {:.2}}}", self.sum / f64::from(self.n), self.most) }
    }
}

const FIGURES: [&str; 9] =
    ["gpu_load_percent", "gpu_watts", "gpu_mhz", "gpu_celsius", "gpu_ms", "cpu_ms", "vram_used_mib", "vram_card_mib", "ram_mib"];

#[derive(Default)]
pub(super) struct Bench {
    began: Option<Instant>,
    /// What was shown while it ran, in order.
    modes: Vec<String>,
    over: [Over; FIGURES.len()],
    build: String,
    display: Vec<(&'static str, String)>,
    /// What the last one came to, and until when it is said.
    said: Option<(Instant, String)>,
}

impl Bench {
    /// Starts and ends as the key asked.
    pub(super) fn follow(&mut self, window: &mut Window) {
        if self.began.is_some_and(|b| b.elapsed() > LONGEST) {
            RUNNING.store(false, Release);
        }
        match (running(), self.began) {
            (true, None) => {
                *self = Bench { began: Some(Instant::now()), ..Bench::default() };
                window.bench = Some(Vec::with_capacity(16_384));
            }
            (false, Some(_)) => self.stop(window),
            _ => {}
        }
    }

    pub(super) fn sample(&mut self, s: &Snapshot) {
        if self.began.is_none() {
            return;
        }
        let mode = if super::wanted() { super::config::get().mode.key().to_owned() } else { "hidden".to_owned() };
        if self.modes.last() != Some(&mode) {
            self.modes.push(mode);
        }
        let mib = |b: u64| (b > 0).then_some(b as f64 / (1u64 << 20) as f64);
        let of = |v: Option<f32>| v.map(f64::from);
        let card = &s.card;
        let now = [
            of(card.load), of(card.watts), of(card.core_mhz), of(card.celsius), of(s.gpu_ms), of(s.cpu_ms),
            mib(s.vram.0), card.memory.and_then(|m| mib(m.0)), mib(s.ram),
        ];
        for (o, v) in self.over.iter_mut().zip(now) {
            o.add(v);
        }
        self.build.clone_from(&s.build);
        self.display = s.display.iter().map(|(n, v, _)| (*n, v.clone())).collect();
    }

    /// The panel's line while it runs, and for a while after.
    pub(super) fn line(&self, c: &Config) -> Option<String> {
        if let Some(b) = self.began {
            let s = b.elapsed().as_secs();
            return Some(format!("Benchmark {}:{:02} · {} ends it", s / 60, s % 60, c.keys[Act::Benchmark as usize].text()));
        }
        self.said.as_ref().filter(|(until, _)| *until > Instant::now()).map(|s| s.1.clone())
    }

    pub(super) fn stop(&mut self, window: &mut Window) {
        if self.began.take().is_none() {
            return;
        }
        let frames = window.bench.take().unwrap_or_default();
        let Some(summary) = stats::summary(&frames) else {
            self.said = Some((Instant::now() + Duration::from_secs(8), "Benchmark: too few frames".into()));
            return;
        };
        let said = match self.write(&frames, &summary) {
            Ok(path) => {
                tracing::info!(path = %path.display(), fps = summary.fps, frames = summary.frames, "F9 monitor: benchmark written");
                format!("{:.1} FPS · 1% {:.1} · saved", summary.fps, summary.low_1.unwrap_or(f32::NAN))
            }
            Err(error) => {
                tracing::warn!(%error, "F9 monitor: the benchmark could not be written");
                format!("{:.1} FPS · not saved", summary.fps)
            }
        };
        self.said = Some((Instant::now() + Duration::from_secs(12), said));
    }

    fn write(&self, frames: &[(u32, Cause)], s: &Summary) -> std::io::Result<PathBuf> {
        let folder = super::config::path()
            .and_then(|p| p.parent().map(|d| d.join("benchmarks")))
            .ok_or_else(|| std::io::Error::other("no data folder"))?;
        std::fs::create_dir_all(&folder)?;
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let path = folder.join(format!("f9-{stamp}.json"));
        std::fs::write(path.with_extension("csv"), table(frames))?;
        std::fs::write(&path, self.json(frames, s))?;
        Ok(path)
    }

    fn json(&self, frames: &[(u32, Cause)], s: &Summary) -> String {
        let number = |v: Option<f32>| v.map_or("null".to_owned(), |v| format!("{v:.2}"));
        let quoted = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""));
        let mut out = String::from("{\n");
        let mut line = |name: &str, value: String| {
            let _ = writeln!(out, "  \"{name}\": {value},");
        };
        line("build", quoted(&self.build));
        line("overlay", format!("[{}]", self.modes.iter().map(|m| quoted(m)).collect::<Vec<_>>().join(", ")));
        for (name, value) in &self.display {
            line(&name.to_ascii_lowercase().replace(' ', "_"), quoted(value));
        }
        line("frames", s.frames.to_string());
        line("seconds", format!("{:.2}", s.seconds));
        line("fps", format!("{:.2}", s.fps));
        line("low_1", number(s.low_1));
        line("low_01", number(s.low_01));
        for (name, v) in ["p50_ms", "p95_ms", "p99_ms", "max_ms"].into_iter().zip(s.percentiles) {
            line(name, format!("{v:.2}"));
        }
        line("frames_over_100_ms", s.over_100.to_string());
        for (name, o) in FIGURES.into_iter().zip(&self.over) {
            line(name, o.json());
        }
        for cause in Cause::ALL {
            let us: u64 = frames.iter().filter(|f| f.1 == cause).map(|f| u64::from(f.0)).sum();
            line(&format!("ms_in_frames_{}", word(cause)), format!("{:.1}", us as f64 / 1000.0));
        }
        out.push_str("  \"format\": 1\n}\n");
        out
    }
}

fn word(cause: Cause) -> &'static str {
    match cause {
        Cause::Unknown => "unexplained",
        Cause::Pipeline => "pipeline",
        Cause::GpuWait => "gpu_wait",
        Cause::Streaming => "streaming",
        Cause::CpuPrep => "cpu_prep",
        Cause::Memory => "memory",
    }
}

fn table(frames: &[(u32, Cause)]) -> String {
    let mut out = String::with_capacity(frames.len() * 24 + 32);
    out.push_str("frame,time_ms,frame_ms,cause\n");
    let mut at = 0u64;
    for (i, (us, cause)) in frames.iter().enumerate() {
        at += u64::from(*us);
        let _ = writeln!(out, "{},{:.3},{:.3},{}", i + 1, at as f64 / 1000.0, f64::from(*us) / 1000.0, word(*cause));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_benchmark_says_its_frames_and_reads_as_json() {
        let frames: Vec<_> = (0..200).map(|i| (if i == 50 { 150_000 } else { 50_000 }, if i == 50 { Cause::Pipeline } else { Cause::Unknown })).collect();
        let s = stats::summary(&frames).unwrap();
        let mut b = Bench { build: "1.0 \"x\"".into(), modes: vec!["full".into()], ..Bench::default() };
        b.over[0].add(Some(90.0));
        b.over[0].add(Some(100.0));
        let json = b.json(&frames, &s);
        assert!(json.contains("\"gpu_load_percent\": {\"mean\": 95.00, \"max\": 100.00}"), "{json}");
        assert!(json.contains("\"frames_over_100_ms\": 1") && json.contains("\"gpu_watts\": null"), "{json}");
        assert!(json.contains("\"build\": \"1.0 \\\"x\\\"\""), "{json}");
        let csv = table(&frames);
        assert_eq!(csv.lines().count(), 201);
        assert!(csv.lines().nth(51).unwrap().ends_with("150.000,pipeline"), "{csv}");
    }
}
