//! `LARP_FRAME_TABLE=<file.csv>`: a line for each frame the window was shown, for whoever looks for what makes some of them long. Nothing of it is done
//! without that.
//!
//! What a frame's line has of the card is of the last frame the card was done with by then ([`super::tickhold`]), one or two before it. The waits are those
//! of all threads together since the line before ([`super::slow::On`]): several of them may stand at once, so they may add up to more than the frame took.
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

use super::figures::{Counted, counted};
use super::slow::KINDS;

/// So many frames are written at once, and so often it is asked how much memory there is.
const TOGETHER: u64 = 128;
const MEMORY: u64 = 16;

/// In the order of [`super::slow::On`].
const WAITS: [&str; KINDS] = [
    "programs", "textures", "making_textures", "mapping", "heaps", "buffers", "pages", "lists", "card", "screen", "memory", "driver", "compiled",
    "stood", "report", "targets", "window",
];

/// Copy a completion as a unit. Fence callbacks can arrive between two reads of
/// independent atomics. The tick numbers let an offline reader join them to presents.
#[derive(Default, Clone, Copy)]
struct Completion {
    frame: u64,
    span: i64,
    us: [i64; 3],
}

#[derive(Default, Clone, Copy)]
struct Tick {
    frame: u64,
    began: i64,
    held: i64,
}

static CARD: Mutex<Option<Completion>> = Mutex::new(None);
static TICK: Mutex<Option<Tick>> = Mutex::new(None);

pub(super) fn card_done(frame: u64, span: i64, took: i64, idle: i64, since_tick: i64) {
    if recording() {
        *CARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(Completion { frame, span, us: [took, idle, since_tick] });
    }
}

pub(super) fn presented(frame: u64, began: i64, held: i64) {
    if recording() {
        *TICK.lock().unwrap_or_else(PoisonError::into_inner) = Some(Tick { frame, began, held });
    }
}

// Sample the camera that travelled with the submitted openNR inputs, not the
// most recently recorded camera (the next frame can already be in flight).
type Eye = [f64; 3];
static SAMPLE: Mutex<Option<(Eye, bool)>> = Mutex::new(None);

pub(super) fn recording() -> bool {
    matches!(TABLE.get(), Some(Some(_)))
}

pub(super) fn camera(at: Eye, cut: bool) {
    *SAMPLE.lock().unwrap_or_else(PoisonError::into_inner) = Some((at, cut));
}

#[derive(Default)]
struct Motion {
    tick: Option<Tick>,
    previous: Option<Eye>,
}

impl Motion {
    fn step(&mut self, sample: Option<(Eye, bool)>, elapsed: Duration) -> Option<[f64; 2]> {
        let before = std::mem::replace(&mut self.previous, sample.map(|s| s.0));
        let (now, cut) = sample?;
        if cut || elapsed.is_zero() {
            return None;
        }
        let distance = now.into_iter().zip(before?).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
        Some([distance, distance / elapsed.as_secs_f64()])
    }
}

struct Table {
    file: std::fs::File,
    text: String,
    shown: u64,
    at_us: u64,
    worked: u64,
    before: Counted,
    memory: [u64; 4],
    motion: Motion,
    activity: [u64; 12],
}

fn head() -> String {
    let mut line = "frame,at_ms,frame_ms,in_world,cpu_ms,card_ms,card_idle_ms,tick_to_card_done_ms,draws,late_draws,new_pipelines".to_owned();
    WAITS.iter().for_each(|w| _ = write!(line, ",wait_{w}_ms"));
    line.push_str(",camera_delta_m,camera_speed_m_s,buffers_made,stream_ranges_out,buffer_bytes,textures_loaded,mip_grows,texture_read_bytes");
    line.push_str(",targets_made,blas_builds,blas_updates,tlas_builds,rt_triangles,rt_apart_lists");
    line.push_str(",tick_id,card_tick_id,card_tick_span,tick_gap_ms,tick_hold_ms,camera_tick_m_s");
    line.push_str(",gpu_temp_c,gpu_clock_mhz,gpu_load_pct,gpu_power_w,gpu_sample_age_ms");
    line + ",vram_mib,vram_budget_mib,shared_mib,ram_mib,ray_tracing,ray_reconstruction,menu,loading,nr_dispatch\n"
}

/// All threads' time on the processor, in tenths of a microsecond.
fn worked() -> u64 {
    let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [born, gone, kernel, user] = &mut times;
    // SAFETY: this process, and room for the four answers.
    unsafe { GetProcessTimes(GetCurrentProcess(), born, gone, kernel, user) };
    times[2..].iter().map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)).sum()
}

fn ram() -> u64 {
    // SAFETY: plain numbers.
    let mut said: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: this process, and room for the answer.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut said, size) };
    said.WorkingSetSize as u64
}

impl Table {
    fn open() -> Option<Table> {
        let path = std::env::var_os("LARP_FRAME_TABLE").filter(|p| !p.is_empty())?;
        let mut file = std::fs::File::create(&path)
            .inspect_err(|why| tracing::warn!("LARP_FRAME_TABLE: {} cannot be written: {why}", std::path::Path::new(&path).display()))
            .ok()?;
        file.write_all(head().as_bytes()).ok()?;
        Some(Table { file, text: String::new(), shown: 0, at_us: 0, worked: worked(), before: counted(), memory: [0; 4], motion: Motion::default(), activity: super::hooks::activity() })
    }

    fn one(&mut self, took: Duration) {
        if self.shown.is_multiple_of(MEMORY) {
            let [used, room, beside] = super::card::memory().unwrap_or_default();
            self.memory = [used, room, beside, ram()].map(|bytes| bytes >> 20);
        }
        self.shown += 1;
        self.at_us += took.as_micros() as u64;
        let (now, worked) = (counted(), worked());
        let state = [super::hooks::rays(), super::rr::on()];
        let cpu = worked.saturating_sub(std::mem::replace(&mut self.worked, worked));
        let sample = SAMPLE.lock().unwrap_or_else(PoisonError::into_inner).take();
        let motion = self.motion.step(sample, took);
        let card = CARD.lock().unwrap_or_else(PoisonError::into_inner).unwrap_or_default();
        let tick = TICK.lock().unwrap_or_else(PoisonError::into_inner).take();
        let previous = std::mem::replace(&mut self.motion.tick, tick);
        let counts = super::hooks::activity();
        let activity = std::array::from_fn(|i| counts[i].saturating_sub(self.activity[i]));
        self.activity = counts;
        row(
            &mut self.text, now.frames, self.at_us, took, cpu, (card, tick, previous), &self.before, &now,
            self.memory, state, motion, activity, crate::panels::gpu_sample(),
        );
        self.before = now;
        if self.shown.is_multiple_of(TOGETHER) {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            if let Err(why) = self.file.write_all(self.text.as_bytes()) {
                tracing::warn!("frame table: {why}");
            }
            self.text.clear();
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "each is a column or some")]
fn row(
    to: &mut String, frame: u64, at_us: u64, took: Duration, cpu: u64,
    (card, tick, previous): (Completion, Option<Tick>, Option<Tick>),
    before: &Counted, now: &Counted, memory: [u64; 4], state: [bool; 2],
    motion: Option<[f64; 2]>, activity: [u64; 12], sensors: [Option<u32>; 5],
) {
    let _ = write!(
        to,
        "{frame},{:.3},{:.3},{},{:.2}",
        at_us as f64 / 1e3,
        took.as_secs_f64() * 1e3,
        u8::from(super::frames::world_drawn()),
        cpu as f64 / 1e4
    );
    card.us.iter().for_each(|&us| _ = write!(to, ",{:.2}", us as f64 / 1e3));
    let since = |of: fn(&Counted) -> u64| of(now).saturating_sub(of(before));
    let _ = write!(to, ",{},{},{}", since(|c| c.draws), since(|c| c.late), since(|c| c.pipelines));
    now.held.iter().zip(&before.held).for_each(|(now, before)| _ = write!(to, ",{:.2}", now.saturating_sub(*before) as f64 / 1e6));
    if let Some([delta, speed]) = motion {
        let _ = write!(to, ",{delta:.5},{speed:.4}");
    } else {
        to.push_str(",,");
    }
    activity.iter().for_each(|n| _ = write!(to, ",{n}"));
    // A long present makes the apparent motion slow and the following frame fast.
    // Report tick-relative speed separately and only across consecutive valid ticks.
    let gap = tick.zip(previous).and_then(|(now, old)| {
        let us = now.began - old.began;
        (old.frame.checked_add(1) == Some(now.frame) && old.began > 0 && us > 0).then_some(us)
    });
    to.push(',');
    if let Some(t) = tick {
        let _ = write!(to, "{}", t.frame);
    }
    if card.frame != 0 {
        let _ = write!(to, ",{},{}", card.frame, card.span);
    } else {
        to.push_str(",,");
    }
    for us in [gap, tick.map(|t| t.held)] {
        to.push(',');
        if let Some(us) = us {
            let _ = write!(to, "{:.3}", us as f64 / 1e3);
        }
    }
    to.push(',');
    if let (Some(us), Some([delta, _])) = (gap, motion) {
        let _ = write!(to, "{:.4}", delta * 1e6 / us as f64);
    }
    for value in sensors {
        to.push(',');
        if let Some(n) = value {
            let _ = write!(to, "{n}");
        }
    }
    memory.iter().for_each(|mib| _ = write!(to, ",{mib}"));
    state.iter().for_each(|&on| _ = write!(to, ",{}", u8::from(on)));
    let _ = writeln!(to, ",{},{},{}", u8::from(crate::panels::open()), u8::from(since(|c| c.draws) < super::frames::WORLD), super::neural::take_dispatch());
}

static TABLE: OnceLock<Option<Mutex<Table>>> = OnceLock::new();

/// Static buffers have no destructor at process exit. Keep the tail of short captures.
pub(crate) fn flush_frames() {
    if let Some(Some(table)) = TABLE.get() && let Ok(mut table) = table.try_lock() {
        table.flush();
    }
}

/// The window was shown another one, so long after the one before it.
pub(super) fn shown(took: Duration) {
    if let Some(table) = TABLE.get_or_init(|| Table::open().map(Mutex::new)) {
        table.lock().unwrap_or_else(PoisonError::into_inner).one(took);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_uses_present_intervals_and_never_bridges_a_cut_or_missing_view() {
        let mut m = Motion::default();
        let t = Duration::from_millis(50);
        let a = Some(([0.0; 3], false));
        assert_eq!(m.step(a, t), None);
        assert_eq!(m.step(Some(([3.0, 0.0, 4.0], false)), t), Some([5.0, 100.0]));
        assert_eq!(m.step(Some(([0.0; 3], true)), t), None);
        assert_eq!(m.step(a, t), Some([0.0; 2]));
        assert_eq!(m.step(None, t), None);
        assert_eq!(m.step(a, t), None);
        assert_eq!(m.step(a, Duration::ZERO), None);
    }

    #[test]
    fn saves_a_partial_batch_only_once() {
        let path = std::env::temp_dir().join(format!("congac-frame-tail-{}-{}.csv", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let file = std::fs::File::create_new(&path).unwrap();
        let mut table = Table { file, text: "17,33.0,2\n".into(), shown: 1, at_us: 0, worked: 0, before: Counted::default(), memory: [0; 4], motion: Motion::default(), activity: crate::render::hooks::activity() };
        table.flush();
        table.flush();
        drop(table);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(text, "17,33.0,2\n");
    }

    #[test]
    fn a_line_has_as_many_columns_as_the_head_and_only_what_came_since_the_last() {
        let before = Counted { draws: 1000, held: [5_000_000; KINDS], ..Default::default() };
        let mut now = Counted { frames: 7, draws: 4500, late: 2, pipelines: 1, ..before };
        now.held[1] += 1_500_000;
        let mut line = String::new();
        let completion = Completion { us: [31_000, 250, 60_000], ..Default::default() };
        row(
            &mut line, 7, 40_000, Duration::from_micros(33_400), 1_200_000, (completion, None, None),
            &before, &now, [6000, 11000, 300, 9000], [true, false], Some([0.15, 4.49]), [7; 12], [None; 5],
        );
        let columns = |line: &str| line.trim_end().split(',').map(str::to_owned).collect::<Vec<_>>();
        let (head, line) = (columns(&head()), columns(&line));
        assert_eq!(head.len(), line.len());
        assert_eq!(head.last().unwrap(), "nr_dispatch");
        let of = |name: &str| line[head.iter().position(|h| h == name).unwrap()].as_str();
        assert_eq!([of("frame"), of("at_ms"), of("frame_ms"), of("cpu_ms")], ["7", "40.000", "33.400", "120.00"]);
        assert_eq!([of("card_ms"), of("card_idle_ms"), of("tick_to_card_done_ms")], ["31.00", "0.25", "60.00"]);
        assert_eq!([of("camera_delta_m"), of("camera_speed_m_s"), of("blas_updates")], ["0.15000", "4.4900", "7"]);
        assert_eq!([of("draws"), of("late_draws"), of("new_pipelines")], ["3500", "2", "1"]);
        assert_eq!([of("wait_programs_ms"), of("wait_textures_ms")], ["0.00", "1.50"]);
        assert_eq!([of("vram_mib"), of("ram_mib"), of("ray_tracing"), of("ray_reconstruction")], ["6000", "9000", "1", "0"]);
    }
}
