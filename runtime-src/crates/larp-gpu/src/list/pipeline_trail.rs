//! What a crash report says of pipelines: the last ones each recording
//! thread set, and the last ones the layer released.
//!
//! On 2026-12-15 the NVIDIA driver faulted inside `SetPipelineState`, on an
//! object of its own that had been destroyed, in a pipeline that was alive
//! and held. The crash report named neither that pipeline nor whether the
//! layer had released any, the two things that tell a mistake of ours (a
//! pipeline freed under a list) from one of the driver's. The second had to
//! be worked out from the log's counts and the process's memory dump; the
//! name stayed unknown.
//!
//! A thread notes a pipeline where it sets another than before
//! (`crate::draw::State::bind`): a few stores into a place only it writes,
//! next to a call of the driver's. No lock, no allocation, no formatting.
//! The report is written by an exception handler, so it takes no lock and
//! allocates nothing either, and reads what may be gone through the system.

use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, fence};

use windows::Win32::Graphics::Direct3D12::ID3D12PipelineState;
use windows::core::Interface;
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_PRIV_INSTRUCTION,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, ReadProcessMemory,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::pipeline::host::HostPipeline;

/// Threads with a place. A thread takes one at its first pipeline and keeps
/// it; one that finds none left sets its pipelines all the same and is only
/// counted.
const PLACES: usize = 64;
/// Pipelines kept of each thread: the last one it set and those before it,
/// of which the first is what the list still has set during the call.
const SETS: usize = 4;
/// Released pipelines kept.
const GONE: usize = 16;
/// How much of a pipeline's name is told. A stage takes some 24 bytes.
const NAME: usize = 96;
/// Reports written in one run. A fault makes one and mostly ends the run:
/// the logs of 48 runs held one fault between them.
const REPORTS: u32 = 4;

static TRAIL: Trail = Trail::new();

thread_local! {
    /// This thread's place ([`Trail::places`]).
    static PLACE: Cell<usize> = const { Cell::new(NONE_YET) };
}
/// [`PLACE`] before the thread's first pipeline.
const NONE_YET: usize = usize::MAX;

/// Runs `call`, which sets `p` on the host list numbered `list`. The
/// pipeline is noted before the call begins, and the thread as inside it
/// until it has returned: the driver has faulted in there.
#[inline]
pub(crate) fn setting(p: &HostPipeline, list: u64, call: impl FnOnce()) {
    let set = Set {
        pipeline: p.pso.as_raw() as usize,
        compute: p.compute,
        first: !p.bound.load(Relaxed),
        name: (p.name.as_ptr() as usize, p.name.len()),
        list,
        frame: crate::frame::current(),
        released: TRAIL.released.load(Relaxed),
    };
    let at = match PLACE.get() {
        NONE_YET => take_place(&p.pso),
        at => at,
    };
    TRAIL.around(at, &set, call);
}

/// A thread's first pipeline: its place, and with the first of them all the
/// handler that writes the report. Where references are counted is tried out
/// on it too, until that is known.
#[cold]
fn take_place(pso: &ID3D12PipelineState) -> usize {
    static HANDLER: std::sync::Once = std::sync::Once::new();
    HANDLER.call_once(|| {
        // Behind every handler there is: those that take a fault (the write
        // watch's, the copies') never let it come this far, and the crash
        // report's own lines (`larp_loader::crash`) stand first.
        // SAFETY: a handler that lives as long as the process.
        unsafe { AddVectoredExceptionHandler(0, Some(on_fault)) };
    });
    // (A thread that takes or gives back a reference of this pipeline at the
    // same moment spoils the try; the next thread makes another.)
    if TRAIL.counts.load(Relaxed) == 0
        && let Some(table) = counts_there(pso)
    {
        TRAIL.counts.store(table, Relaxed);
    }
    let at = TRAIL.take(crate::host::thread_id());
    PLACE.set(at);
    at
}

/// Noted here and not where the maker releases one (`crate::pipeline`'s
/// `make`, the only place that should): a host pipeline freed in any other
/// way is the mistake this is there to find.
impl Drop for HostPipeline {
    fn drop(&mut self) {
        let pipeline = self.pso.as_raw() as usize;
        TRAIL.release(pipeline, self.compute, &self.name, crate::host::thread_id(), crate::frame::current());
    }
}

/// A pipeline as a thread set it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Set {
    /// The host's pipeline state.
    pipeline: usize,
    compute: bool,
    /// No list had it before in this run (`HostPipeline::bound`).
    first: bool,
    /// Where the pipeline keeps its name, and how long it is.
    name: (usize, usize),
    /// The host list's number (`crate::host::HostList::id`).
    list: u64,
    frame: u64,
    /// Pipelines released before it was set.
    released: u64,
}

/// A [`Set`] other threads can read: its fields in order, the two answers
/// in the lowest bits of the name's length.
struct Kept([AtomicU64; 6]);

impl Kept {
    fn store(&self, set: &Set) {
        let words = [
            set.pipeline as u64,
            set.name.0 as u64,
            (set.name.1 as u64) << 2 | u64::from(set.first) << 1 | u64::from(set.compute),
            set.list,
            set.frame,
            set.released,
        ];
        for (to, word) in self.0.iter().zip(words) {
            to.store(word, Relaxed);
        }
    }

    fn load(&self) -> Set {
        let [pipeline, name, len, list, frame, released] = self.0.each_ref().map(|word| word.load(Relaxed));
        Set {
            pipeline: pipeline as usize,
            compute: len & 1 != 0,
            first: len & 2 != 0,
            name: (name as usize, (len >> 2) as usize),
            list,
            frame,
            released,
        }
    }
}

/// What one thread set, on cache lines only that thread writes.
#[repr(align(64))]
struct Place {
    /// The thread; 0 while nobody has the place.
    thread: AtomicU32,
    /// How many pipelines the thread has set, times two, with [`INSIDE`].
    state: AtomicU64,
    /// Set number `n`, from 1, is at `(n - 1) % SETS`.
    sets: [Kept; SETS],
}
/// In [`Place::state`]: the thread is inside the call that sets the last one.
const INSIDE: u64 = 1;

impl Place {
    const fn new() -> Place {
        Place {
            thread: AtomicU32::new(0),
            state: AtomicU64::new(0),
            sets: [const { Kept([const { AtomicU64::new(0) }; 6]) }; SETS],
        }
    }

    /// The last pipeline set and whether the thread is still inside the
    /// call, read while the thread goes on. None if it has set none, or went
    /// round to the same entry again at every try.
    fn last(&self) -> Option<(Set, bool)> {
        for _ in 0..8 {
            let state = self.state.load(Acquire);
            let count = state >> 1;
            let set = self.sets[count.checked_sub(1)? as usize % SETS].load();
            fence(Acquire);
            // The entry is written again once `count + SETS - 1` are set.
            if self.state.load(Relaxed) >> 1 < count + SETS as u64 - 1 {
                return Some((set, state & INSIDE != 0));
            }
        }
        None
    }
}

/// A released pipeline.
struct Gone {
    /// Which release it was, from 1; 0 before the first, [`WRITING`] while
    /// the rest is written.
    number: AtomicU64,
    pipeline: AtomicUsize,
    compute: AtomicBool,
    thread: AtomicU32,
    frame: AtomicU64,
    /// Copied, as the pipeline's own is freed with it; zeros behind it.
    name: [AtomicU8; NAME],
}
const WRITING: u64 = u64::MAX;

impl Gone {
    const fn new() -> Gone {
        Gone {
            number: AtomicU64::new(0),
            pipeline: AtomicUsize::new(0),
            compute: AtomicBool::new(false),
            thread: AtomicU32::new(0),
            frame: AtomicU64::new(0),
            name: [const { AtomicU8::new(0) }; NAME],
        }
    }
}

/// A [`Gone`] as read.
struct Freed {
    pipeline: usize,
    compute: bool,
    thread: u32,
    frame: u64,
    name: Name,
}

/// Whether a pipeline was released after a thread set it.
enum Since {
    No,
    Released(Freed),
    /// More were released since than are kept, and it is none of those kept.
    Unknown,
}

struct Trail {
    places: [Place; PLACES],
    /// Places asked for: more than [`PLACES`] once a thread found none left.
    asked: AtomicUsize,
    /// Host pipelines released.
    released: AtomicU64,
    /// The last of them: number `n` is at `(n - 1) % GONE`.
    gone: [Gone; GONE],
    /// What [`counts_there`] found; 0: nothing so far.
    counts: AtomicU64,
}

impl Trail {
    const fn new() -> Trail {
        Trail {
            places: [const { Place::new() }; PLACES],
            asked: AtomicUsize::new(0),
            released: AtomicU64::new(0),
            gone: [const { Gone::new() }; GONE],
            counts: AtomicU64::new(0),
        }
    }

    /// Gives `thread` a place, or an index past the last one.
    fn take(&self, thread: u32) -> usize {
        let at = self.asked.fetch_add(1, Relaxed);
        if let Some(place) = self.places.get(at) {
            place.thread.store(thread, Release);
        }
        at
    }

    /// Runs `call` with the place `at`, the calling thread's, saying that it
    /// sets `set`.
    #[inline]
    fn around(&self, at: usize, set: &Set, call: impl FnOnce()) {
        let Some(place) = self.places.get(at) else {
            return call();
        };
        let count = place.state.load(Relaxed) >> 1;
        // What is written below stays behind the state stored last time
        // (`Place::last`). On x86 neither this nor the stores cost more than
        // plain ones.
        fence(Release);
        place.sets[count as usize % SETS].store(set);
        let state = (count + 1) << 1;
        place.state.store(state | INSIDE, Release);
        call();
        place.state.store(state, Release);
    }

    /// Notes that a pipeline is released.
    fn release(&self, pipeline: usize, compute: bool, name: &str, thread: u32, frame: u64) {
        let number = self.released.fetch_add(1, Relaxed) + 1;
        let gone = &self.gone[(number - 1) as usize % GONE];
        // Another thread still writing there, a whole round behind: this one
        // is counted and not kept.
        let before = gone.number.load(Relaxed);
        if before == WRITING || gone.number.compare_exchange(before, WRITING, Acquire, Relaxed).is_err() {
            return;
        }
        fence(Release);
        gone.pipeline.store(pipeline, Relaxed);
        gone.compute.store(compute, Relaxed);
        gone.thread.store(thread, Relaxed);
        gone.frame.store(frame, Relaxed);
        for (i, to) in gone.name.iter().enumerate() {
            to.store(name.as_bytes().get(i).copied().unwrap_or(0), Relaxed);
        }
        gone.number.store(number, Release);
    }

    /// Release `number`, if it is still kept and whole.
    fn freed(&self, number: u64) -> Option<Freed> {
        let gone = &self.gone[number.checked_sub(1)? as usize % GONE];
        if gone.number.load(Acquire) != number {
            return None;
        }
        let name = gone.name.each_ref().map(|byte| byte.load(Relaxed));
        let freed = Freed {
            pipeline: gone.pipeline.load(Relaxed),
            compute: gone.compute.load(Relaxed),
            thread: gone.thread.load(Relaxed),
            frame: gone.frame.load(Relaxed),
            name: Name::of(name, name.iter().position(|&byte| byte == 0).unwrap_or(NAME)),
        };
        fence(Acquire);
        (gone.number.load(Relaxed) == number).then_some(freed)
    }

    /// The numbers of the releases kept, of the `released` there were.
    fn kept(released: u64) -> std::ops::RangeInclusive<u64> {
        released.saturating_sub(GONE as u64) + 1..=released
    }

    fn since(&self, set: &Set) -> Since {
        let kept = Trail::kept(self.released.load(Acquire));
        let first = set.released + 1;
        let mut whole = first >= *kept.start();
        for number in first.max(*kept.start())..=*kept.end() {
            match self.freed(number) {
                Some(freed) if freed.pipeline == set.pipeline => return Since::Released(freed),
                Some(_) => {}
                None => whole = false,
            }
        }
        if whole { Since::No } else { Since::Unknown }
    }

    /// The report for a fault on `thread` in frame `frame`, line by line.
    fn report(&self, thread: u32, frame: u64, out: &mut dyn FnMut(&[u8])) {
        let mut line = |text: std::fmt::Arguments<'_>| {
            let mut line = Line { text: [0; LINE], len: 0 };
            // (It never fails: what does not fit is left out.)
            let _ = line.write_fmt(text);
            out(line.ended());
        };
        line(format_args!("larp: pipelines at this exception, in frame {frame} (the other threads go on meanwhile):"));
        // The newest of its number: the system gives a thread's number out
        // again after its end.
        let own = self.places.iter().rposition(|place| place.thread.load(Acquire) == thread);
        let mut last = None;
        if let Some(place) = own.map(|at| &self.places[at]) {
            let state = place.state.load(Acquire);
            let count = state >> 1;
            for back in 0..count.min(SETS as u64) {
                let set = place.sets[(count - 1 - back) as usize % SETS].load();
                let what = match back {
                    0 if state & INSIDE != 0 => "is inside SetPipelineState with",
                    0 => "set last",
                    _ => "set before that",
                };
                last = last.or(Some(set.pipeline));
                let held = Held { counts: self.counts.load(Relaxed), pipeline: set.pipeline };
                line(format_args!("  this thread ({thread}) {what} {}, {held}", Told(self, &set)));
            }
        }
        if last.is_none() {
            line(format_args!("  this thread ({thread}) has no pipeline noted"));
        }
        for (at, place) in self.places.iter().enumerate() {
            let other = place.thread.load(Acquire);
            if other == 0 || Some(at) == own {
                continue;
            }
            match place.last() {
                Some((set, inside)) => line(format_args!(
                    "  thread {other} {} {}{}",
                    if inside { "is inside SetPipelineState with" } else { "set last" },
                    Told(self, &set),
                    if last == Some(set.pipeline) { " (the SAME pipeline as this thread)" } else { "" }
                )),
                None => line(format_args!("  thread {other} could not be read")),
            }
        }
        let asked = self.asked.load(Relaxed);
        if asked > PLACES {
            line(format_args!("  {} more threads set pipelines and are not kept", asked - PLACES));
        }
        let released = self.released.load(Acquire);
        line(format_args!("  host pipelines the layer released in this run: {released}"));
        for number in Trail::kept(released).rev() {
            match self.freed(number) {
                Some(freed) => line(format_args!(
                    "    no. {number}: {} {:#x} {}, frame {}, thread {}{}",
                    kind(freed.compute),
                    freed.pipeline,
                    freed.name,
                    freed.frame,
                    freed.thread,
                    if last == Some(freed.pipeline) { " (the address of the one this thread set last)" } else { "" }
                )),
                None => line(format_args!("    no. {number}: not kept")),
            }
        }
    }
}

fn kind(compute: bool) -> &'static str {
    if compute { "compute" } else { "graphics" }
}

/// A set pipeline, in words.
struct Told<'a>(&'a Trail, &'a Set);

impl std::fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Told(trail, set) = self;
        let since = trail.since(set);
        write!(f, "{} {:#x} ", kind(set.compute), set.pipeline)?;
        match &since {
            // Its own name is freed memory by now.
            Since::Released(freed) => write!(f, "{}", freed.name)?,
            _ => write!(f, "{}", Name::at(set.name))?,
        }
        let used = if set.first { "used for the first time" } else { "used before" };
        write!(f, ", list {}, frame {}, {used}, ", set.list, set.frame)?;
        match since {
            Since::No => f.write_str("not released since"),
            Since::Released(freed) => write!(f, "RELEASED since, in frame {} by thread {}", freed.frame, freed.thread),
            Since::Unknown => f.write_str("released since or not: unknown, more were than are kept"),
        }
    }
}

/// The object that counts a pipeline's references, as the package's
/// `D3D12Core.dll` (1.620.2) has it: its address stands 0x30 before the
/// pipeline, and its first two words are its table of functions and the
/// count, the references handed out in the upper half and Direct3D's own in
/// the lower. That is documented nowhere, and Windows' own version has it
/// elsewhere: [`counts_there`] finds out.
fn counter(pipeline: usize) -> Option<(u64, u64)> {
    let object = word(pipeline.wrapping_sub(0x30))? as usize;
    Some((word(object)?, word(object.wrapping_add(8))?))
}

/// Whether [`counter`] is right here, tried on a live pipeline: a reference
/// more has to show. Gives the table of functions these objects have, by
/// which one is told from memory that has been given back since.
fn counts_there(pso: &ID3D12PipelineState) -> Option<u64> {
    let (table, count) = counter(pso.as_raw() as usize)?;
    let more = pso.clone();
    let now = counter(pso.as_raw() as usize);
    drop(more);
    (now == Some((table, count.wrapping_add(1 << 32)))).then_some(table)
}

/// Whether a pipeline is still there and held. One that is not, though the
/// layer has not released it, lost a reference to somebody who had none.
struct Held {
    /// [`Trail::counts`].
    counts: u64,
    pipeline: usize,
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.counts == 0 {
            return f.write_str("its references unknown");
        }
        match counter(self.pipeline) {
            Some((table, count)) if table == self.counts => {
                write!(f, "references {} and Direct3D's own {}", count >> 32, count as u32)
            }
            _ => f.write_str("its object is GONE"),
        }
    }
}

/// The start of a pipeline's name, made safe to print.
struct Name {
    text: [u8; NAME],
    /// None: it could not be read.
    len: Option<usize>,
}

impl Name {
    fn of(mut text: [u8; NAME], len: usize) -> Name {
        for byte in &mut text {
            if !matches!(*byte, b' '..=b'~') {
                *byte = b'?';
            }
        }
        Name { text, len: Some(len.min(NAME)) }
    }

    /// The name of `len` bytes at an address.
    fn at((address, len): (usize, usize)) -> Name {
        let mut text = [0; NAME];
        let len = len.min(NAME);
        if peek(address, &mut text[..len]) { Name::of(text, len) } else { Name { text, len: None } }
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = self.len.and_then(|len| std::str::from_utf8(&self.text[..len]).ok());
        f.write_str(text.unwrap_or("(its name is not there)"))
    }
}

/// Copies the process's own memory from `address` on into `to`. The system
/// does it: where nothing is mapped it says so, and nothing faults.
fn peek(address: usize, to: &mut [u8]) -> bool {
    let mut read = 0;
    // SAFETY: writes no more than `to` holds; the address is the system's to
    // check.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address as *const _, to.as_mut_ptr().cast(), to.len(), &mut read)
    };
    ok != 0 && read == to.len()
}

/// The word at an address, if there is memory.
fn word(address: usize) -> Option<u64> {
    let mut bytes = [0; 8];
    peek(address, &mut bytes).then(|| u64::from_le_bytes(bytes))
}

/// A line of the report, made on the stack.
struct Line {
    text: [u8; LINE],
    len: usize,
}
const LINE: usize = 512;

impl Line {
    /// The line with its end.
    fn ended(&mut self) -> &[u8] {
        self.text[self.len] = b'\n';
        &self.text[..=self.len]
    }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        // One byte stays free for the line's end.
        let n = s.len().min(LINE - 1 - self.len);
        self.text[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Whether a fault of this code gets a report: those that end a run, as the
/// crash report's own list has them (`larp_loader::crash`), without the
/// title's assertions (breakpoints) and the one that leaves no stack to
/// write on.
fn reported(code: i32) -> bool {
    matches!(
        code,
        EXCEPTION_ACCESS_VIOLATION | EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION | EXCEPTION_INT_DIVIDE_BY_ZERO
    )
}

/// The handler: a fault none before it took.
unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
    static WRITTEN: AtomicU32 = AtomicU32::new(0);
    // SAFETY: the system passes the exception it dispatches.
    let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
    if record.is_some_and(|record| reported(record.ExceptionCode)) && WRITTEN.fetch_add(1, Relaxed) < REPORTS {
        TRAIL.report(crate::host::thread_id(), crate::frame::current(), &mut to_stderr);
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Writes a line to the standard error, where the crash report's other
/// lines go, without the lock Rust keeps on it: the thread may have faulted
/// holding it.
fn to_stderr(line: &[u8]) {
    use std::io::Write as _;
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
    let handle = std::io::stderr().as_raw_handle();
    if handle.is_null() {
        return;
    }
    // SAFETY: the process's standard error, open; never closed from here.
    let file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(handle) });
    let _ = (&*file).write_all(line);
}

#[cfg(test)]
mod tests;
