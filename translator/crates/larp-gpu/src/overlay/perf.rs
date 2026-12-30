//! The performance panel, in the output's top left corner
//! ([`super::show_in_corner`]): the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it
//! runs, in brackets after the title's) and a graph of the last frames'
//! times, the same pair
//! for the slowest hundredth and thousandth of the last minute's frames and
//! for its longest frame, how busy the card is and what a frame copies, the
//! process's and the card's memory (the card's as use / the limit of the
//! kept textures / budget), what of the card's memory each of the layer's
//! pools holds (`crate::hostmem`), and the host pipelines made and being
//! made. Toggled with F9 (`larp_hle`'s
//! gameinput), shown from the start with `CONGAC_PERF_OVERLAY=1`. The
//! settings menu, in the middle, shows beside it.
//!
//! Hidden, a present reads one atomic here. Shown, each of the title's
//! frames at the host's present notes its time ([`frame`]), and four times a
//! second the panel is made anew from counts kept elsewhere: atomics, the
//! frame line's per-second figures ([`second`]) and the system's memory
//! queries; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Toggles of the panel so far, odd while it shows; [`UNREAD`] until the
/// environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let on = std::env::var("CONGAC_PERF_OVERLAY").is_ok_and(|v| !matches!(v.trim(), "" | "0"));
    let _ = TOGGLES.compare_exchange(UNREAD, u32::from(on), Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// Shows the panel if it is hidden, hides it if it shows.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    if TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1) % 2 == 0 {
        super::hide_corner();
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// Frames shown by a present beyond the one it was given: those Streamline's
/// frame generation adds to it.
pub(crate) fn presented_more(n: u64) {
    PRESENTS.fetch_add(n, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent, and the megabytes of title
/// memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// Live shader compilation progress shown inside the bottom of the perf overlay:
/// `(made, total, estimated_seconds_remaining)`.
static SHADER_PROGRESS: std::sync::Mutex<Option<(u64, u64, Option<f32>)>> = std::sync::Mutex::new(None);

/// Updates the shader compilation progress inside the performance overlay (no
/// separate top-center banner). Shows the corner overlay while compiling and
/// shrinks/hides it automatically once finished.
pub(crate) fn shader_progress(state: Option<(u64, u64, Option<f32>)>) {
    *SHADER_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = state;
    sampler::refresh_for_shaders(state.is_some());
}

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: f64, copied_mb: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::frame;

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, Ordering, PRESENTS, TOGGLES, toggles};

    /// The panel's width in characters. The graph has a bar for each three
    /// pixels of it before scaling ([`GRAPH`] frames).
    const COLUMNS: u16 = 30;
    const GRAPH: usize = COLUMNS as usize * 4;
    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The lows have a figure from this many frames on.
    const LOWS_LEAST: usize = 100;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`TOGGLES`] it was started at: shown again, it starts anew.
        toggles: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Refreshes the corner panel immediately when shader compilation progress
    /// changes (shows it even if F9 is toggled off, and hides it when done if
    /// F9 is still off).
    pub(super) fn refresh_for_shaders(compiling: bool) {
        let mut held = lock();
        let f9_on = toggles() % 2 == 1;
        if !compiling && !f9_on {
            super::super::hide_corner();
            return;
        }
        let now = Instant::now();
        let t = TOGGLES.load(Ordering::Acquire);
        let s = held.get_or_insert_with(|| Sampler {
            toggles: t,
            last: now,
            times: VecDeque::with_capacity(GRAPH),
            minute: VecDeque::new(),
            minute_ms: 0.0,
            refreshed: None,
            presents: VecDeque::with_capacity(PRESENT_SAMPLES),
        });
        super::super::show_in_corner(s.panel());
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        let compiling = super::SHADER_PROGRESS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if toggles() % 2 == 0 && !compiling {
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if t % 2 == 0 && !compiling {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.toggles != t) {
            *held = Some(Sampler {
                toggles: t,
                last: now,
                times: VecDeque::with_capacity(GRAPH + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            if s.times.len() > GRAPH {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        super::super::show_in_corner(s.panel());
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(text.chars().count() as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// Neutral graphite pool steps (matches Native F9 & FigCraft, zero rainbow bars).
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed | Pool::Textures => [0xc3, 0xb7, 0xa9],
            Pool::RayTracing | Pool::Geometry => [0x88, 0x88, 0x92],
            Pool::FrameGen | Pool::RayReconstruction => [0x72, 0x72, 0x7c],
            _ => [0x5e, 0x5e, 0x68],
        }
    }

    /// The rate frame generation presents at, in the head.
    const GENERATED: [u8; 3] = [0xff, 0xb4, 0x54];

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [0x9c, 0x90, 0x84];
    const OTHER: [u8; 3] = [136, 140, 150];
    const UNNAMED: [u8; 3] = [84, 92, 110];

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push(("heaps' free space", a.free[Place::Card as usize], FREE));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), UNNAMED)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, ("named by no pool", unnamed, UNNAMED));
        }
        let small: u64 = parts.iter().filter(|p| p.1 < ROW_LEAST).map(|p| p.1).sum();
        parts.retain(|p| p.1 >= ROW_LEAST);
        if small > 0 {
            parts.push(("the smaller ones", small, OTHER));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == UNNAMED { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
    }

    impl Sampler {
        fn panel(&self) -> Panel {
            // Clean NVIDIA-style translucent metric list: left-aligned light
            // labels, right-aligned vibrant green values + muted gray units.
            let metric = |label: &str, value: String, unit: &str, tone: Tone| -> Row {
                let ulen = unit.chars().count() as u16;
                let vlen = value.chars().count() as u16;
                let u_col = COLUMNS.saturating_sub(ulen);
                let v_col = u_col.saturating_sub(vlen + if ulen > 0 { 1 } else { 0 });
                let mut spans = vec![span(0, label, Tone::Text), span(v_col, value, tone)];
                if ulen > 0 {
                    spans.push(span(u_col, unit, Tone::Dim));
                }
                Row { band: Band::Plain, spans }
            };

            let metric_fg = |label: &str, fg_val: String, real_val: String, unit: &str| -> Row {
                Row {
                    band: Band::Plain,
                    spans: vec![
                        span(0, label, Tone::Text),
                        span(0, fg_val, Tone::Value),
                        span(0, format!("({real_val})"), Tone::Dim),
                        right(unit, Tone::Dim),
                    ],
                }
            };

            let each = crate::dlssfg::generated_each();
            let sl_mult = 0u32;
            let present_rate = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if t1 > t0 => {
                    Some((c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64())
                }
                _ => None,
            };
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }

            let mut rows: Vec<Row> = vec![Row {
                band: Band::Title,
                spans: vec![span(0, "Congac", Tone::Heading), right("Classic", Tone::Dim)],
            }];
            let mut fg_factor: Option<f32> = None;
            if n > 0 {
                let fps = n as f32 * 1000.0 / sum;
                let fg_fps: Option<f32> = if sl_mult > 1 {
                    fg_factor = Some(sl_mult as f32);
                    Some(fps * sl_mult as f32)
                } else if each > 0 {
                    let rate = present_rate.map(|r| r as f32).unwrap_or(fps * (each + 1) as f32);
                    let mult = if fps > 0.1 { (rate / fps).max(1.0) } else { (each + 1) as f32 };
                    fg_factor = Some(mult);
                    Some(rate)
                } else {
                    None
                };
                if let Some(fg) = fg_fps {
                    rows.push(metric_fg("FPS", format!("{fg:.0}"), format!("{fps:.0}"), "FPS"));
                } else {
                    rows.push(metric("FPS", format!("{fps:.0}"), "FPS", Tone::Value));
                }
            } else {
                rows.push(metric("FPS", "-".into(), "FPS", Tone::Dim));
            }

            let mut slowest: Vec<f32> = self.minute.iter().copied().collect();
            slowest.sort_by(|a, b| b.total_cmp(a));
            if slowest.len() >= LOWS_LEAST {
                let k = ((slowest.len() as f32 * 0.01).ceil() as usize).max(1);
                let low_ms = slowest[..k].iter().sum::<f32>() / k as f32;
                let low_fps = if low_ms > 0.0 { 1000.0 / low_ms } else { 0.0 };
                if let Some(mult) = fg_factor {
                    rows.push(metric_fg("99% FPS", format!("{:.0}", low_fps * mult), format!("{low_fps:.0}"), "FPS"));
                } else {
                    rows.push(metric("99% FPS", format!("{low_fps:.0}"), "FPS", Tone::Value));
                }
            } else {
                rows.push(metric("99% FPS", "-".into(), "FPS", Tone::Dim));
            }

            if n > 0 {
                rows.push(metric("Frame Time", format!("{:.1}", sum / n as f32), "ms", Tone::Value));
            } else {
                rows.push(metric("Frame Time", "-".into(), "ms", Tone::Dim));
            }

            let busy = f32::from_bits(BUSY.load(Ordering::Relaxed));
            if !busy.is_nan() {
                rows.push(metric("GPU Utilisation", format!("{busy:.0}"), "%", Tone::Value));
            }

            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let tone = if g[0][1] > g[0][0] { Tone::Fixed } else { Tone::Value };
                rows.push(metric("VRAM", format!("{:.1}/{:.1}", gb(g[0][1]), gb(g[0][0])), "GB", tone));
            }

            rows.push(metric("RAM", format!("{:.1}", gb(crate::host::private_resident())), "GB", Tone::Value));

            // Smooth anti-aliased area + line frame-time graph
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(16.7);
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let top = longest.max(1000.0 / 30.0);
            let bars: Vec<(u8, Tone)> = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row { band: Band::Bars(bars), spans: Vec::new() });

            // Integrated shader compilation progress + ETA (expands panel only while compiling)
            if let Some((made, total, eta_secs)) = *super::SHADER_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) {
                rows.push(Row { band: Band::Rule, spans: Vec::new() });
                let eta_txt = match eta_secs {
                    Some(s) if s >= 60.0 => {
                        let m = (s / 60.0).floor() as u32;
                        let r = (s as u32) % 60;
                        format!("~{m}m {r:02}s")
                    }
                    Some(s) => format!("~{}s", (s.ceil() as u32).max(1)),
                    None => "...".to_string(),
                };
                rows.push(metric("Shaders", format!("{made}/{total}"), &eta_txt, Tone::Value));
                let filled = if total == 0 {
                    u16::MAX
                } else {
                    ((made.min(total) * u64::from(u16::MAX)) / total) as u16
                };
                rows.push(Row {
                    band: Band::Meter {
                        parts: vec![(filled, [132, 214, 0])],
                        mark: None,
                        thick: 4,
                    },
                    spans: Vec::new(),
                });
            }

            Panel { columns: COLUMNS, rows }
        }
    }
}
