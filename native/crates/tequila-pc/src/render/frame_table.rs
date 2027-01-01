//! `LARP_FRAME_TABLE=<file.csv>`: a line for each frame the window was shown, for whoever looks for what makes some of them long. Nothing of it is done
//! without that.
//!
//! What a frame's line has of the card is of the last frame the card was done with by then ([`super::tickhold`]), one or two before it. The waits are those
//! of all threads together since the line before ([`super::slow::On`]): several of them may stand at once, so they may add up to more than the frame took.
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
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

/// Of the last frame the card was done with: how long after the one before it, how long the card stood without work before its lists, and how long after
/// its tick began; in microseconds.
static CARD: [AtomicI64; 3] = [const { AtomicI64::new(0) }; 3];

pub(super) fn card_done(took: i64, idle: i64, since_tick: i64) {
    CARD.iter().zip([took, idle, since_tick]).for_each(|(to, us)| to.store(us, Relaxed));
}

struct Table {
    file: std::fs::File,
    text: String,
    shown: u64,
    at_us: u64,
    worked: u64,
    before: Counted,
    memory: [u64; 4],
}

fn head() -> String {
    let mut line = "frame,at_ms,frame_ms,in_world,cpu_ms,card_ms,card_idle_ms,tick_to_card_done_ms,draws,late_draws,new_pipelines".to_owned();
    WAITS.iter().for_each(|w| _ = write!(line, ",wait_{w}_ms"));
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
        Some(Table { file, text: String::new(), shown: 0, at_us: 0, worked: worked(), before: counted(), memory: [0; 4] })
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
        row(&mut self.text, now.frames, self.at_us, took, cpu, CARD.each_ref().map(|us| us.load(Relaxed)), &self.before, &now, self.memory, state);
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
fn row(to: &mut String, frame: u64, at_us: u64, took: Duration, cpu: u64, card: [i64; 3], before: &Counted, now: &Counted, memory: [u64; 4], state: [bool; 2]) {
    let _ = write!(
        to,
        "{frame},{:.3},{:.3},{},{:.2}",
        at_us as f64 / 1e3,
        took.as_secs_f64() * 1e3,
        u8::from(super::frames::world_drawn()),
        cpu as f64 / 1e4
    );
    card.iter().for_each(|&us| _ = write!(to, ",{:.2}", us as f64 / 1e3));
    let since = |of: fn(&Counted) -> u64| of(now).saturating_sub(of(before));
    let _ = write!(to, ",{},{},{}", since(|c| c.draws), since(|c| c.late), since(|c| c.pipelines));
    now.held.iter().zip(&before.held).for_each(|(now, before)| _ = write!(to, ",{:.2}", now.saturating_sub(*before) as f64 / 1e6));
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
    fn saves_a_partial_batch_only_once() {
        let path = std::env::temp_dir().join(format!("congac-frame-tail-{}-{}.csv", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let file = std::fs::File::create_new(&path).unwrap();
        let mut table = Table { file, text: "17,33.0,2\n".into(), shown: 1, at_us: 0, worked: 0, before: Counted::default(), memory: [0; 4] };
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
        row(&mut line, 7, 40_000, Duration::from_micros(33_400), 1_200_000, [31_000, 250, 60_000], &before, &now, [6000, 11000, 300, 9000], [true, false]);
        let columns = |line: &str| line.trim_end().split(',').map(str::to_owned).collect::<Vec<_>>();
        let (head, line) = (columns(&head()), columns(&line));
        assert_eq!(head.len(), line.len());
        assert_eq!(head.last().unwrap(), "nr_dispatch");
        let of = |name: &str| line[head.iter().position(|h| h == name).unwrap()].as_str();
        assert_eq!([of("frame"), of("at_ms"), of("frame_ms"), of("cpu_ms")], ["7", "40.000", "33.400", "120.00"]);
        assert_eq!([of("card_ms"), of("card_idle_ms"), of("tick_to_card_done_ms")], ["31.00", "0.25", "60.00"]);
        assert_eq!([of("draws"), of("late_draws"), of("new_pipelines")], ["3500", "2", "1"]);
        assert_eq!([of("wait_programs_ms"), of("wait_textures_ms")], ["0.00", "1.50"]);
        assert_eq!([of("vram_mib"), of("ram_mib"), of("ray_tracing"), of("ray_reconstruction")], ["6000", "9000", "1", "0"]);
    }
}
