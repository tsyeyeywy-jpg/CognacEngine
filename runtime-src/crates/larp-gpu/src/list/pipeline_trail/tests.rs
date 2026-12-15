use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    ID3D12GraphicsCommandList, ID3D12GraphicsCommandList_Vtbl, ID3D12PipelineState, ID3D12RootSignature,
};
use windows::core::{GUID, HRESULT, Interface};

use super::{GONE, Held, HostPipeline, NAME, PLACES, SETS, Set, Since, TRAIL, Trail, counts_there, reported};
use crate::host::HostList;
use crate::host::pix_test_support::mock_host_list;

/// What a fault on `thread` would print.
fn said(trail: &Trail, thread: u32) -> String {
    let mut text = String::new();
    trail.report(thread, 9634, &mut |line| text.push_str(std::str::from_utf8(line).expect("plain text")));
    text
}

fn set(pipeline: usize, name: &'static str, released: u64) -> Set {
    let name = (name.as_ptr() as usize, name.len());
    Set { pipeline, compute: true, first: false, name, list: 7, frame: 9633, released }
}

#[test]
fn the_pipeline_being_set_is_named_while_the_call_runs() {
    let trail = Trail::new();
    assert!(said(&trail, 11).contains("  this thread (11) has no pipeline noted\n"));
    let at = trail.take(11);
    let mut inside = String::new();
    trail.around(at, &set(0x1000, "[compute 00aa]", 0), || inside = said(&trail, 11));
    let what = "compute 0x1000 [compute 00aa], list 7, frame 9633, used before, not released since, its references \
                unknown\n";
    assert!(inside.contains(&format!("  this thread (11) is inside SetPipelineState with {what}")), "{inside}");
    assert!(inside.starts_with("larp: pipelines at this exception, in frame 9634 "), "{inside}");
    assert!(inside.ends_with("  host pipelines the layer released in this run: 0\n"), "{inside}");
    // Behind the call a fault is no longer the driver's inside it.
    let after = said(&trail, 11);
    assert!(after.contains(&format!("  this thread (11) set last {what}")), "{after}");
    assert!(!after.contains("is inside"), "{after}");
}

#[test]
fn the_pipelines_set_before_follow_the_newest_first() {
    let trail = Trail::new();
    let at = trail.take(11);
    for i in 1..=SETS + 2 {
        trail.around(at, &set(i << 12, "[compute 00aa]", 0), || {});
    }
    let text = said(&trail, 11);
    let own: Vec<&str> = text.lines().filter(|line| line.contains("this thread (11)")).collect();
    assert_eq!(own.len(), SETS, "{text}");
    for (back, line) in own.iter().enumerate() {
        let what = if back == 0 { "set last" } else { "set before that" };
        assert!(line.contains(&format!("{what} compute {:#x} ", (SETS + 2 - back) << 12)), "{text}");
    }
}

#[test]
fn a_release_counts_only_after_the_pipeline_was_set() {
    let trail = Trail::new();
    let at = trail.take(11);
    // One at the same address went before: this pipeline is another.
    trail.release(0x1000, true, "[compute 00bb]", 21, 100);
    trail.around(at, &set(0x1000, "[compute 00aa]", 1), || {});
    trail.release(0x2000, true, "[compute 00cc]", 21, 200);
    let text = said(&trail, 11);
    assert!(text.contains("set last compute 0x1000 [compute 00aa], list 7, frame 9633, used before, not released since"), "{text}");
    assert!(
        text.ends_with(
            "  host pipelines the layer released in this run: 2\n    \
             no. 2: compute 0x2000 [compute 00cc], frame 200, thread 21\n    \
             no. 1: compute 0x1000 [compute 00bb], frame 100, thread 21 (the address of the one this thread set last)\n"
        ),
        "{text}"
    );
    // Now it goes itself, under the list: told, by the name copied then.
    trail.release(0x1000, true, "[compute 00dd]", 22, 9634);
    let text = said(&trail, 11);
    let gone = "set last compute 0x1000 [compute 00dd], list 7, frame 9633, used before, RELEASED since, in frame 9634 by \
                thread 22,";
    assert!(text.contains(gone), "{text}");
}

#[test]
fn a_release_no_longer_kept_leaves_the_answer_open() {
    let trail = Trail::new();
    let since = |released| trail.since(&set(0x1000, "[compute 00aa]", released));
    for i in 0..GONE {
        trail.release(0x10_0000 + i, false, "[vertex 1, pixel 2]", 21, i as u64);
    }
    // All that went since are kept, and it is none of them.
    assert!(matches!(since(0), Since::No));
    trail.release(0x20_0000, false, "[vertex 1, pixel 2]", 21, 99);
    assert!(matches!(since(0), Since::Unknown));
    assert!(matches!(since(1), Since::No));
    // One of those still kept answers, however many went before it.
    trail.release(0x1000, true, "[compute 00aa]", 21, 99);
    assert!(matches!(since(0), Since::Released(_)));
    // The report lists as many as are kept and counts them all.
    let text = said(&trail, 11);
    assert!(text.contains(&format!("released in this run: {}\n", GONE + 2)), "{text}");
    assert_eq!(text.lines().filter(|line| line.starts_with("    no. ")).count(), GONE, "{text}");
    assert!(!text.contains("    no. 2:") && text.contains("    no. 3: graphics 0x100002 "), "{text}");
}

/// The name is read from where the pipeline keeps it: gone, too long or
/// written over, it must neither fault again nor spoil the report.
#[test]
fn a_name_that_is_gone_is_said_to_be() {
    let trail = Trail::new();
    let at = trail.take(11);
    let mut lost = set(0x1000, "", 0);
    lost.name = (0x207, 26);
    trail.around(at, &lost, || {});
    assert!(said(&trail, 11).contains("set last compute 0x1000 (its name is not there), list 7,"));
    let long: &'static str = "x".repeat(NAME + 40).leak();
    trail.around(at, &set(0x2000, long, 0), || {});
    assert!(said(&trail, 11).contains(&format!("set last compute 0x2000 {}, list 7,", "x".repeat(NAME))));
    trail.around(at, &set(0x3000, "a\nb\u{e9}", 0), || {});
    assert!(said(&trail, 11).contains("set last compute 0x3000 a?b??, list 7,"));
}

#[test]
fn other_threads_show_what_they_set_and_whether_it_is_the_same() {
    let trail = Trail::new();
    let (own, other, third) = (trail.take(11), trail.take(12), trail.take(13));
    trail.around(own, &set(0x1000, "[compute 00aa]", 0), || {});
    trail.around(third, &set(0x2000, "[compute 00bb]", 0), || {});
    let mut text = String::new();
    trail.around(other, &set(0x1000, "[compute 00aa]", 0), || text = said(&trail, 11));
    let same = "  thread 12 is inside SetPipelineState with compute 0x1000 [compute 00aa], list 7, frame 9633, used before, \
                not released since (the SAME pipeline as this thread)\n";
    assert!(text.contains(same), "{text}");
    let another = "  thread 13 set last compute 0x2000 [compute 00bb], list 7, frame 9633, used before, not released since\n";
    assert!(text.contains(another), "{text}");
}

/// The system gives a thread's number out again once the thread has ended.
#[test]
fn a_thread_number_used_again_is_the_newer_thread() {
    let trail = Trail::new();
    let (old, new) = (trail.take(11), trail.take(11));
    trail.around(old, &set(0x1000, "[compute 00aa]", 0), || {});
    trail.around(new, &set(0x2000, "[compute 00bb]", 0), || {});
    assert!(said(&trail, 11).contains("  this thread (11) set last compute 0x2000 "));
}

#[test]
fn a_thread_without_a_place_sets_its_pipelines_all_the_same() {
    let trail = Trail::new();
    for thread in 1..=PLACES as u32 {
        trail.take(thread);
    }
    let at = trail.take(1000);
    let mut ran = 0;
    trail.around(at, &set(0x1000, "[compute 00aa]", 0), || ran += 1);
    assert_eq!(ran, 1);
    let text = said(&trail, 1000);
    assert!(text.contains("  this thread (1000) has no pipeline noted\n"), "{text}");
    assert!(text.contains("  1 more threads set pipelines and are not kept\n"), "{text}");
}

/// Stops the writing threads of a test however it ends: a failed assertion
/// would otherwise wait for them for good.
struct Stop<'a>(&'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// Reads `one` over and over until it has given an answer `enough` times,
/// for 20 seconds at most: how often it did. (The threads that write may
/// take a while to start on a busy machine.)
fn read_often(enough: u32, mut one: impl FnMut() -> bool) -> u32 {
    let (began, mut read) = (Instant::now(), 0);
    while read < enough && began.elapsed() < Duration::from_secs(20) {
        read += u32::from(one());
    }
    read
}

/// A report is read while the other threads set pipelines: each it tells of
/// is one a thread really set, not halves of two.
#[test]
fn a_set_read_from_another_thread_is_of_one_piece() {
    let numbered = |n: u64| {
        let all = n as usize;
        let (compute, first) = (n % 2 == 1, n % 3 == 1);
        Set { pipeline: all, compute, first, name: (all, all), list: n, frame: n, released: n }
    };
    let (trail, stop) = (Trail::new(), AtomicBool::new(false));
    let at = trail.take(11);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 0;
            while !stop.load(Relaxed) {
                n += 1;
                trail.around(at, &numbered(n), || {});
            }
        });
        let _stop = Stop(&stop);
        let read = read_often(200_000, || {
            let Some((set, _)) = trail.places[at].last() else { return false };
            assert_eq!(set, numbered(set.frame));
            true
        });
        assert!(read > 1_000, "read only {read} times");
    });
}

/// The same of the released ones, which any thread may write.
#[test]
fn a_release_is_read_whole_or_not_at_all() {
    let (trail, stop) = (Trail::new(), AtomicBool::new(false));
    std::thread::scope(|scope| {
        for thread in 1..=4_u32 {
            let (trail, stop) = (&trail, &stop);
            scope.spawn(move || {
                let mut n = 0;
                while !stop.load(Relaxed) {
                    n += 1;
                    trail.release(n, n % 2 == 1, &format!("{n}"), thread, n as u64);
                }
            });
        }
        let _stop = Stop(&stop);
        let mut turn = 0;
        let read = read_often(200_000, || {
            // The newest, the one before it and so on, as far as they are kept.
            turn = (turn + 1) % GONE as u64;
            let Some(freed) = trail.freed(trail.released.load(Relaxed).saturating_sub(turn)) else { return false };
            let n = freed.pipeline;
            assert_eq!(freed.name.to_string(), n.to_string());
            assert_eq!((freed.frame, freed.compute), (n as u64, n % 2 == 1));
            true
        });
        assert!(read > 1_000, "read only {read} times");
    });
}

#[test]
fn only_what_ends_a_run_is_reported() {
    for fatal in [0xC000_0005_u32, 0xC000_001D, 0xC000_0096, 0xC000_0094] {
        assert!(reported(fatal as i32), "{fatal:#x}");
    }
    // A C++ throw, a thread's name for a debugger, a breakpoint, a single
    // step, a guard page, a full stack.
    for other in [0xE06D_7363_u32, 0x406D_1388, 0x8000_0003, 0x8000_0004, 0x8000_0001, 0xC000_00FD] {
        assert!(!reported(other as i32), "{other:#x}");
    }
}

// A host list and pipeline without a device: `State::bind` calls nothing of
// the driver's but the three functions below for a pipeline with no stages.

const LIST_SLOTS: usize = size_of::<ID3D12GraphicsCommandList_Vtbl>() / size_of::<usize>();

struct Slots([*const (); LIST_SLOTS]);
// SAFETY: addresses of functions, never written.
unsafe impl Sync for Slots {}

static SLOTS: Slots = Slots({
    let mut slots = [unexpected as *const (); LIST_SLOTS];
    slots[0] = query as *const ();
    slots[1] = add_ref as *const ();
    slots[2] = release as *const ();
    slots[offset_of!(ID3D12GraphicsCommandList_Vtbl, SetPipelineState) / size_of::<usize>()] =
        set_pipeline_state as *const ();
    slots[offset_of!(ID3D12GraphicsCommandList_Vtbl, SetComputeRootSignature) / size_of::<usize>()] =
        set_compute_root_signature as *const ();
    slots
});

/// A list, pipeline state or root signature that counts its references where
/// the package's Direct3D does (`super::counter`). As a list it runs `on_set`
/// inside `SetPipelineState`.
#[repr(C)]
struct Fake {
    /// The object that counts: what stands for its table of functions, and
    /// the references, those handed out in the upper half.
    table: AtomicU64,
    count: AtomicU64,
    /// Where that one is, six words before the interface.
    counter: AtomicU64,
    between: [u64; 5],
    /// The interface: pointers to a fake lead here.
    slots: &'static [*const (); LIST_SLOTS],
    on_set: Box<dyn Fn(usize)>,
}
const INTERFACE: usize = offset_of!(Fake, slots);
const TABLE: u64 = 0x7ff9_0001_6078;
const ONE: u64 = 1 << 32;

impl Fake {
    /// The object, with the one reference the caller gets.
    fn new(on_set: impl Fn(usize) + 'static) -> *mut c_void {
        let made = Box::into_raw(Box::new(Fake {
            table: AtomicU64::new(TABLE),
            count: AtomicU64::new(ONE),
            counter: AtomicU64::new(0),
            between: [0; 5],
            slots: &SLOTS.0,
            on_set: Box::new(on_set),
        }));
        // SAFETY: made above.
        unsafe {
            (*made).counter.store(made as u64, Relaxed);
            made.byte_add(INTERFACE).cast()
        }
    }
}

/// # Safety
/// `this` is a live [`Fake`].
unsafe fn fake<'a>(this: *mut c_void) -> &'a Fake {
    // SAFETY: the caller's.
    unsafe { &*this.byte_sub(INTERFACE).cast::<Fake>() }
}

unsafe extern "system" fn query(this: *mut c_void, _iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: called on a live fake, with a place for the answer.
    unsafe {
        add_ref(this);
        *out = this;
    }
    HRESULT(0)
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: called on a live fake.
    (unsafe { fake(this) }.count.fetch_add(ONE, Relaxed) >> 32) as u32 + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: called on a live fake, which the last reference frees.
    unsafe {
        let left = (fake(this).count.fetch_sub(ONE, AcqRel) >> 32) as u32 - 1;
        if left == 0 {
            drop(Box::from_raw(this.byte_sub(INTERFACE).cast::<Fake>()));
        }
        left
    }
}

unsafe extern "system" fn set_pipeline_state(this: *mut c_void, pipeline: *mut c_void) {
    // SAFETY: called on a live fake.
    (unsafe { fake(this) }.on_set)(pipeline as usize);
}

unsafe extern "system" fn set_compute_root_signature(_this: *mut c_void, _root: *mut c_void) {}

unsafe extern "system" fn unexpected(_this: *mut c_void) {
    panic!("a call these fakes have no answer for");
}

/// A host list that runs `on_set` with the pipeline inside `SetPipelineState`.
fn list(on_set: impl Fn(usize) + 'static) -> HostList {
    let (mut list, _) = mock_host_list();
    // SAFETY: a fake with the table of the interface, and its one reference.
    list.list = unsafe { ID3D12GraphicsCommandList::from_raw(Fake::new(on_set)) };
    list
}

/// A compute pipeline with no stages, and its state's address.
fn pipeline(name: &str) -> (HostPipeline, usize) {
    let pso = Fake::new(|_| {});
    let made = HostPipeline {
        compute: true,
        mesh: false,
        // SAFETY: fakes, of which nothing but the references is used.
        pso: unsafe { ID3D12PipelineState::from_raw(pso) },
        // SAFETY: as above.
        root: unsafe { ID3D12RootSignature::from_raw(Fake::new(|_| {})) },
        stages: Vec::new(),
        slots: 0,
        inputs: Vec::new(),
        rects: false,
        name: name.to_owned(),
        state: String::new(),
        samples: 1,
        sample_mask: u32::MAX,
        quad_stage: false,
        card_name: OnceLock::new(),
        bound: AtomicBool::new(false),
    };
    (made, pso as usize)
}

/// The line of a report that says what the calling thread has to do with a
/// pipeline it set.
fn own_line(text: &str, pipeline: usize) -> Option<&str> {
    let this = format!("  this thread ({}) ", crate::host::thread_id());
    let set = format!(" compute {pipeline:#x} ");
    text.lines().find(|line| line.starts_with(&this) && line.contains(&set))
}

#[test]
fn bind_notes_the_pipeline_before_the_driver_gets_it() {
    let text = Arc::new(Mutex::new(Vec::new()));
    let list = list({
        let text = Arc::clone(&text);
        move |pipeline| text.lock().unwrap().push((pipeline, said(&TRAIL, crate::host::thread_id())))
    });
    let mut state = Box::<crate::draw::State>::default();
    let (first, first_at) = pipeline("[compute 00000000000000a1]");
    let (second, second_at) = pipeline("[compute 00000000000000b2]");
    // The first again at once: set already, so no call and nothing noted.
    for p in [&first, &first, &second, &first] {
        assert!(state.bind(&list, p, true));
    }
    let calls = std::mem::take(&mut *text.lock().unwrap());
    assert_eq!(calls.iter().map(|call| call.0).collect::<Vec<_>>(), [first_at, second_at, first_at]);
    // (The list takes a reference of its own behind the first call.)
    for ((at, text), (p, used, references)) in calls.iter().zip([
        (&first, "used for the first time", 1),
        (&second, "used for the first time", 1),
        (&first, "used before", 2),
    ]) {
        let line = own_line(text, *at).unwrap_or_else(|| panic!("not noted before the call:\n{text}"));
        assert!(line.contains(" is inside SetPipelineState with "), "{line}");
        assert!(line.contains(&format!("{}, list {}, frame ", p.name, list.id())), "{line}");
        let held = format!(", {used}, not released since, references {references} and Direct3D's own 0");
        assert!(line.ends_with(&held), "{line}");
    }
    // The one the list had until then follows.
    assert!(own_line(&calls[1].1, first_at).is_some_and(|line| line.contains(" set before that ")), "{}", calls[1].1);
    let after = said(&TRAIL, crate::host::thread_id());
    assert!(own_line(&after, first_at).is_some_and(|line| line.contains(" set last ")), "{after}");
}

/// Nothing says where Direct3D counts references, so they are told only where
/// a live pipeline has shown it, and of no memory that holds something else.
#[test]
fn references_are_told_only_where_they_are_known_to_be_counted() {
    let (made, at) = pipeline("[compute 00000000000000f6]");
    let held = |counts| Held { counts, pipeline: at }.to_string();
    assert_eq!(counts_there(&made.pso), Some(TABLE));
    assert_eq!(held(TABLE), "references 1 and Direct3D's own 0");
    let more = [made.pso.clone(), made.pso.clone()];
    assert_eq!(held(TABLE), "references 3 and Direct3D's own 0");
    drop(more);
    assert_eq!(held(0), "its references unknown");
    // Given back, its first words become the heap's: no count of references.
    // SAFETY: a live fake.
    let object = unsafe { fake(made.pso.as_raw()) };
    object.table.store(at as u64, Relaxed);
    assert_eq!(held(TABLE), "its object is GONE");
    object.table.store(TABLE, Relaxed);
    assert_eq!(Held { counts: TABLE, pipeline: 0x1000 }.to_string(), "its object is GONE");
    // Windows' own Direct3D: an object stands there too, and counts nothing.
    let other = [TABLE, 0];
    object.counter.store(other.as_ptr() as u64, Relaxed);
    assert_eq!(counts_there(&made.pso), None);
}

/// However a host pipeline goes, and not only where the maker releases one.
#[test]
fn a_freed_host_pipeline_is_noted() {
    let (made, at) = pipeline("[compute 00000000000000c3]");
    let before = TRAIL.released.load(Relaxed);
    let set = Set { pipeline: at, compute: true, released: before, ..Set::default() };
    assert!(!matches!(TRAIL.since(&set), Since::Released(_)));
    drop(Arc::new(OnceLock::from(Some(made))));
    let Since::Released(freed) = TRAIL.since(&set) else { panic!("the release went by unseen") };
    assert_eq!(freed.name.to_string(), "[compute 00000000000000c3]");
    assert_eq!((freed.compute, freed.thread), (true, crate::host::thread_id()));
}

/// The fault of 2026-12-15 over again, with a list that stands in for the
/// driver's: a read of address 0x207 inside `SetPipelineState`. In a process
/// of its own, as the fault ends it, and with the heap and the standard
/// error's lock in another thread's hands: the report needs neither.
#[test]
fn a_fault_inside_the_call_is_reported_with_the_pipeline() {
    const CHILD: &str = "COGNAC_PIPELINE_TRAIL_TEST_FAULTS";
    const NAME: &str = "[compute 00000000000000d4]";
    if std::env::var_os(CHILD).is_some() {
        fault(NAME);
    }
    let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "list::pipeline_trail::tests::a_fault_inside_the_call_is_reported_with_the_pipeline",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("the test binary started again");
    let text = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code();
    assert_ne!(code, Some(STUCK as i32), "the report waits for the heap or the standard error's lock:\n{text}");
    assert_eq!(code, Some(ENDED as i32), "{text}{}", String::from_utf8_lossy(&out.stdout));
    let own = text.lines().find(|line| line.contains(" is inside SetPipelineState with "));
    let own = own.unwrap_or_else(|| panic!("no report:\n{text}"));
    assert!(own.starts_with("  this thread (") && own.contains(NAME), "{text}");
    assert!(own.ends_with(", not released since, references 1 and Direct3D's own 0"), "{text}");
    assert!(text.contains("  host pipelines the layer released in this run: 0"), "{text}");
}

/// What the process that faults ends with: behind the report, or because
/// none came.
const ENDED: u32 = 77;
const STUCK: u32 = 78;

/// Ends the process at once, so that Windows has no crash to report.
fn end(code: u32) {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: ends this process.
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
}

/// Faults inside `SetPipelineState`. Never returns: a handler behind the one
/// under test ends the process.
fn fault(name: &str) -> ! {
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapLock};
    unsafe extern "system" fn after(_info: *mut EXCEPTION_POINTERS) -> i32 {
        end(ENDED);
        0
    }
    static FAULTS: AtomicBool = AtomicBool::new(false);
    static HELD: AtomicBool = AtomicBool::new(false);
    let list = list(|_| {
        if FAULTS.load(Acquire) {
            while !HELD.load(Acquire) {
                std::hint::spin_loop();
            }
            // SAFETY: none. Nothing is mapped there, which is the point.
            std::hint::black_box(unsafe { std::ptr::without_provenance::<u8>(0x207).read_volatile() });
        }
    });
    let mut state = Box::<crate::draw::State>::default();
    let (first, _) = pipeline("[compute 00000000000000e5]");
    let (second, _) = pipeline(name);
    // The first pipeline puts the handler under test in its place.
    assert!(state.bind(&list, &first, true));
    // SAFETY: a handler that lives as long as the process.
    unsafe { AddVectoredExceptionHandler(0, Some(after)) };
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        end(STUCK);
    });
    std::thread::spawn(|| {
        while !FAULTS.load(Acquire) {
            std::thread::yield_now();
        }
        let _stderr = std::io::stderr().lock();
        // SAFETY: the process's own heap, never given back: the process ends.
        unsafe { HeapLock(GetProcessHeap()) };
        HELD.store(true, Release);
        loop {
            std::thread::park();
        }
    });
    FAULTS.store(true, Release);
    state.bind(&list, &second, true);
    unreachable!("the read of 0x207 went through");
}
