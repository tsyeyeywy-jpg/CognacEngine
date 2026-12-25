//! The driver's own threads ("D3D Background Thread"), which compile shaders
//! again for minutes after a start. In the drive of 1.4.2.9 they held two to
//! four of the PC's eight cores for six minutes. Over seven runs (1,298 s with
//! them at work, 1,720 s without) the frame took the same time either way (37.6
//! and 37.2 ms, less what the draws take), but had 506 page faults against 17,
//! and stood for over 200 ms 1.06 times a minute against 0.45.
//!
//! On one core they took half of that (1.7 processors, not 3.4) and the frame
//! +0.31 +/- 1.83 ms, so the city profiles ask for it. Whether it takes the
//! freezes away only play can say.
//!
//! COGNAC_DRIVER_THREADS=one pins (the default with a city profile), free leaves
//! them alone (the default without one), auto runs the A/B test.
//! off asks the system to stop the work: Windows allows it in its developer mode
//! alone, and whether the card is slower with the shaders it then keeps is not
//! known. Refused, it is one.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    OpenThread, SetThreadAffinityMask, THREAD_QUERY_INFORMATION, THREAD_SET_INFORMATION,
};

/// Fewer cores than this and one of them is too much to ask.
const CORES_LEAST: usize = 6;
/// A stretch, and what of its start is not counted.
const STRETCH: Duration = Duration::from_millis(3000);
const SETTLES: Duration = Duration::from_millis(400);
/// Less of a processor than this and there is nothing to compare.
const WORKS: f64 = 0.3;
const FRAMES_LEAST: u64 = 15;
/// Free, on one core, on one core, free: a scene that gets heavier or
/// lighter meanwhile weighs on both alike.
const ORDER: [bool; 4] = [false, true, true, false];
const BLOCKS: [usize; 2] = [8, 24];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    One,
    Free,
    Compare,
    Off,
}

fn way(value: Option<&str>, city: bool) -> Way {
    match value.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("one") || v == "1" => Way::One,
        Some(v) if v.eq_ignore_ascii_case("auto") => Way::Compare,
        Some(v) if v.eq_ignore_ascii_case("off") => Way::Off,
        // (The profile and not the launcher asks: a variable more in the environment
        // is another identity of the warm pipelines, `pipeline::manifest`.)
        None if city => Way::One,
        _ => Way::Free,
    }
}

/// The device was made: with `off`, its background work is stopped where the
/// system allows it.
pub(crate) fn device_made(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;
    if asked() != Way::Off {
        return;
    }
    let stopped = device.cast::<ID3D12Device6>().and_then(|device| {
        // SAFETY: a live device; no event and no answer are asked for.
        unsafe {
            device.SetBackgroundProcessingMode(
                D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK,
                D3D12_MEASUREMENTS_ACTION_DISCARD_PREVIOUS,
                None,
                None,
            )
        }
    });
    match stopped {
        Ok(()) => {
            STOPPED.store(true, Relaxed);
            tracing::info!("driver threads: the system stopped the driver's background work");
        }
        Err(e) => tracing::info!("driver threads: on one core, the system did not stop them (Windows developer mode only): {e}"),
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

fn asked() -> Way {
    way(std::env::var("COGNAC_DRIVER_THREADS").ok().as_deref(), crate::cardmem::city().is_some())
}

/// Frames of the world, their time in microseconds, and whether something
/// else (a load, a menu) came between them.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static TOOK_US: AtomicU64 = AtomicU64::new(0);
static BROKEN: AtomicBool = AtomicBool::new(false);

/// At each of the title's presents.
pub(crate) fn frame() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static START: std::sync::OnceLock<Option<Instant>> = std::sync::OnceLock::new();
    let Some(start) = START.get_or_init(|| {
        let way = match asked() {
            Way::Off if !STOPPED.load(Relaxed) => Way::One,
            Way::Free | Way::Off => return None,
            way => way,
        };
        begin(way);
        (way == Way::Compare).then(Instant::now)
    }) else { return };
    let now = start.elapsed().as_micros() as u64;
    let took = now.saturating_sub(LAST.swap(now, Relaxed));
    if !crate::frame::rendered_world() || took > 500_000 {
        BROKEN.store(true, Relaxed);
        return;
    }
    FRAMES.fetch_add(1, Relaxed);
    TOOK_US.fetch_add(took, Relaxed);
}

fn begin(way: Way) {
    let core = match core() {
        Ok(core) => core,
        Err(why) => return tracing::info!("driver threads: left as they are: {why}"),
    };
    if way == Way::One {
        tracing::info!("driver threads: on the last core (COGNAC_DRIVER_THREADS=free leaves them alone)");
    }
    let run = move || Keeper { core, everywhere: 0, threads: Vec::new(), listed: None, on_one: None }.run(way);
    let _ = std::thread::Builder::new().name("larp-driver-threads".into()).spawn(run);
}

/// The processors of the last core, by the system's own list. (The first
/// ones take the devices' interrupts; where cores differ, the last ones are
/// the small ones.)
fn core() -> Result<usize, String> {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut len = 0;
    // SAFETY: asks for the size alone.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len) };
    let mut room = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: room of the size asked for, aligned for the entries' masks.
    let told = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, room.as_mut_ptr().cast(), &mut len) };
    if len == 0 || told == 0 {
        return Err("the system would not describe its cores".into());
    }
    let (mut at, mut cores) = (0usize, Vec::new());
    while at < len as usize {
        // SAFETY: an entry the call wrote, which says its own size.
        let (size, groups, mask) = unsafe {
            let entry = &*room.as_ptr().cast::<u8>().add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
            let core = &entry.Anonymous.Processor;
            (entry.Size as usize, core.GroupCount, core.GroupMask[0])
        };
        if size == 0 || groups != 1 || mask.Group != 0 {
            return Err("its processors are in more than one group".into());
        }
        cores.push(mask.Mask);
        at += size;
    }
    if cores.len() < CORES_LEAST {
        return Err(format!("{} cores are too few to give one of them up", cores.len()));
    }
    cores.into_iter().max_by_key(|mask| mask.leading_zeros().wrapping_neg()).ok_or_else(|| "no cores".into())
}

/// Ours are the comparisons of the shaders' forms: nothing waits for them.
fn compiles(name: &str) -> bool {
    name.starts_with("D3D Background Thread") || name == "program forms"
}

struct Compiling {
    id: u32,
    handle: HANDLE,
}

impl Drop for Compiling {
    fn drop(&mut self) {
        // SAFETY: the handle this owns.
        unsafe { CloseHandle(self.handle) };
    }
}

struct Keeper {
    core: usize,
    /// The processors the threads had before.
    everywhere: usize,
    threads: Vec<Compiling>,
    listed: Option<Instant>,
    on_one: Option<bool>,
}

/// What a stretch showed.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// Milliseconds a frame, the processors the threads took; none where the
    /// title did something else.
    frame: Option<f64>,
    processors: f64,
}

impl Keeper {
    fn list(&mut self) {
        if self.listed.is_some_and(|at| at.elapsed() < Duration::from_secs(10)) {
            return;
        }
        self.listed = Some(Instant::now());
        let mut ids = Vec::new();
        crate::overlay::monitor::own_threads(|id, _| ids.push(id));
        self.threads.retain(|t| ids.contains(&t.id));
        for id in ids {
            if self.threads.iter().any(|t| t.id == id) || !compiles(&crate::stall::name_of(id)) {
                continue;
            }
            // SAFETY: a thread of this process, closed by its owner.
            let handle = unsafe { OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, 0, id) };
            if !handle.is_null() {
                self.threads.push(Compiling { id, handle });
                // The new one goes where the others are.
                self.on_one = None;
            }
        }
    }

    fn put(&mut self, one: bool) {
        self.list();
        if self.on_one == Some(one) {
            return;
        }
        for t in &self.threads {
            let to = if one { self.core } else { self.everywhere };
            if to == 0 {
                continue;
            }
            // SAFETY: a thread's handle held here, processors the system named.
            let was = unsafe { SetThreadAffinityMask(t.handle, to) };
            if self.everywhere == 0 {
                self.everywhere = was;
            }
        }
        self.on_one = Some(one);
    }

    fn cycles(&self) -> u64 {
        self.threads.iter().map(|t| crate::overlay::monitor::thread_cycles(t.handle)).sum()
    }

    fn stretch(&mut self, one: bool) -> Seen {
        self.put(one);
        std::thread::sleep(SETTLES);
        let clock = || {
            // SAFETY: x86-64 has it.
            unsafe { std::arch::x86_64::_rdtsc() }
        };
        let (worked, began) = (self.cycles(), clock());
        (FRAMES.store(0, Relaxed), TOOK_US.store(0, Relaxed), BROKEN.store(false, Relaxed));
        std::thread::sleep(STRETCH - SETTLES);
        let (frames, took) = (FRAMES.load(Relaxed), TOOK_US.load(Relaxed));
        let whole = frames >= FRAMES_LEAST && !BROKEN.load(Relaxed);
        Seen {
            frame: whole.then(|| took as f64 / 1000.0 / frames as f64),
            processors: self.cycles().saturating_sub(worked) as f64 / clock().saturating_sub(began).max(1) as f64,
        }
    }

    fn run(mut self, way: Way) {
        let mut stays = (way == Way::One).then_some(true);
        let (mut differences, mut free, mut work) = (Vec::new(), 0.0, [0.0; 2]);
        loop {
            if let Some(one) = stays {
                self.put(one);
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
            // On one core while there is nothing to see or to compare.
            if self.stretch(true).processors < WORKS / 2.0 {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            let mut seen = Vec::with_capacity(ORDER.len());
            for one in ORDER {
                let s = self.stretch(one);
                if s.frame.is_none() || (!one && s.processors < WORKS) {
                    break;
                }
                seen.push(s);
            }
            let Some([a, b, c, d]) = <[Seen; 4]>::try_from(seen).ok() else { continue };
            let mean = |x: Seen, y: Seen| (x.frame.unwrap_or(0.0) + y.frame.unwrap_or(0.0)) / 2.0;
            differences.push(mean(b, c) - mean(a, d));
            free += mean(a, d);
            work[0] += (a.processors + d.processors) / 2.0;
            work[1] += (b.processors + c.processors) / 2.0;
            let n = differences.len() as f64;
            if differences.len() % 4 == 0 || decide(&differences).is_some() {
                let (by, give) = spread(&differences);
                tracing::info!(
                    "driver threads: compared {n} times over a drive: {:.1} ms a frame with them anywhere ({:.1} \
                     processors), {by:+.2} ms (±{give:.2}) on one core ({:.1})",
                    free / n,
                    work[0] / n,
                    work[1] / n
                );
            }
            if let Some(one) = decide(&differences) {
                tracing::info!("driver threads: {} for the rest of the run", if one { "on one core" } else { "anywhere" });
                stays = Some(one);
            }
        }
    }
}

/// The mean, and twice its standard error.
fn spread(of: &[f64]) -> (f64, f64) {
    let n = of.len().max(1) as f64;
    let mean = of.iter().sum::<f64>() / n;
    let squares = of.iter().map(|v| (v - mean).powi(2)).sum::<f64>();
    (mean, 2.0 * (squares / (n - 1.0).max(1.0) / n).sqrt())
}

/// Whether one core it is, once `differences` (one core less anywhere, in
/// milliseconds a frame) say so: early where they stand out, else at the
/// end, and then one core unless it was the slower one.
fn decide(differences: &[f64]) -> Option<bool> {
    let (mean, give) = spread(differences);
    match differences.len() {
        n if n < BLOCKS[0] => None,
        n if n < BLOCKS[1] => (mean.abs() > give * 1.25).then_some(mean < 0.0),
        _ => Some(mean < give / 2.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_core_is_the_city_profiles_and_a_request_wins() {
        assert_eq!(way(None, true), Way::One);
        assert_eq!(way(Some("free"), true), Way::Free);
        for (value, want) in [
            (None, Way::Free),
            (Some(""), Way::Free),
            (Some("auto"), Way::Compare),
            (Some(" One "), Way::One),
            (Some("free"), Way::Free),
            (Some("0"), Way::Free),
            (Some("off"), Way::Off),
        ] {
            assert_eq!(way(value, false), want, "{value:?}");
        }
        assert!(compiles("D3D Background Thread 3") && !compiles("title-render") && !compiles(""));
    }

    #[test]
    fn it_decides_by_what_stands_out() {
        let of = |mean: f64, swing: f64, n: usize| -> Vec<f64> {
            (0..n).map(|i| mean + if i % 2 == 0 { swing } else { -swing }).collect()
        };
        assert_eq!(decide(&of(-3.0, 1.0, 7)), None);
        assert_eq!(decide(&of(-3.0, 1.0, 8)), Some(true));
        assert_eq!(decide(&of(3.0, 1.0, 8)), Some(false));
        // Lost in the swing of the scenes: to the end, and then one core.
        assert_eq!(decide(&of(-0.5, 6.0, 16)), None);
        assert_eq!(decide(&of(-0.5, 6.0, 24)), Some(true));
        assert_eq!(decide(&of(0.2, 6.0, 24)), Some(true));
        assert_eq!(decide(&of(2.9, 6.0, 24)), Some(false));
    }

    /// A thread of the driver's name goes to the one core and back.
    #[test]
    fn a_compiling_thread_is_moved_and_let_go() {
        let Ok(core) = core() else { return };
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        // A thread gives itself its name before it runs what it was made for.
        let (named, runs) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::Builder::new()
            .name("D3D Background Thread 0".into())
            .spawn(move || {
                named.send(()).unwrap();
                let _ = wait.recv();
            })
            .unwrap();
        runs.recv().unwrap();
        let mut k = Keeper { core, everywhere: 0, threads: Vec::new(), listed: None, on_one: None };
        k.put(true);
        assert!(!k.threads.is_empty());
        let mask = |k: &Keeper| {
            // SAFETY: the handle is held; the mask is put back at once.
            unsafe {
                let was = SetThreadAffinityMask(k.threads[0].handle, core);
                SetThreadAffinityMask(k.threads[0].handle, was);
                was
            }
        };
        assert_eq!(mask(&k), core);
        assert!(core.count_ones() <= 2 && k.everywhere & core == core && k.everywhere != core);
        k.put(false);
        assert_eq!(mask(&k), k.everywhere);
        drop(stop);
        worker.join().unwrap();
    }
}
