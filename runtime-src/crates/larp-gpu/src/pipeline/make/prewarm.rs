//! The prewarm in play (`pipeline_prewarm` in the settings: off by default,
//! else 512, 1024 or 2048): a live pipeline for each of the mesh shaders the
//! start left cold, made one at a time by a thread of its own while no title
//! thread waits for a pipeline.
//!
//! The first draw of a pipeline whose mesh shader no live pipeline carries
//! stands for the host driver's compile of it, from the pipeline's blob too
//! (`super::cold`): 58 waits of 104 to 2,095 ms in the logs, half of them over
//! 671 ms, and no long wait of any other kind. With a live pipeline of the same
//! mesh shader a first draw took 2 to 20 ms. One start left 13,245 pipelines in
//! that state, over 3,496 mesh shaders, and its workers had next to nothing to
//! do from the end of the menu's hold on.
//!
//! **Which.** For each such mesh shader the pipeline nearest, in the title's
//! creation order, to one drawn in an earlier run, and the shaders with the
//! nearest first ([`cold_shaders`]). Of 80 such first draws seen, 35 were
//! within 5 creations of a drawn pipeline (1,173 mesh shaders, 76 MB of blobs),
//! 50 within 10 (1,837 and 134 MB), 63 within 25 (2,537 and 207 MB).
//!
//! **When.** From the end of the menu's hold on ([`hold_ended`]). The thread
//! looks around before each pipeline ([`step`]): it rests while a title thread
//! waits for a pipeline or makes one, while the workers have any to make, and
//! while Windows commit headroom, free memory or the card's budget is short. It
//! ends at the number asked for, at [`BLOB_SHARE`] of blobs for each of that
//! number, and for the rest of the run at the first creation that fails (by a
//! panic too, said as a worker's is: [`super::panicked`]). A creation under way
//! goes on to its end: a driver call cannot be left.
//!
//! **How many.** The number of the settings, cut to what NVIDIA's shader heap
//! allows before it comes here (`larp_hle::settings`, `extra::ask_prewarm`): the
//! driver holds the code of every live pipeline in that heap, and a full one ends
//! in a lost device.
//!
//! **What stays as it was.** These pipelines are in no queue of the workers and
//! never counted as waited for ([`super::WAITING`], [`super::finished`]): the
//! progress bar, the title's watchdog and [`super::wait_until_all_made`] do not
//! see them. A draw that asks for the one being made finds it taken, as by a
//! worker, raises this thread and waits for the rest of a compile it would have
//! begun itself ([`super::wait_for`]); a draw that asks for any other makes it
//! as before. Off, there is no thread.
//!
//! **Where.** On an NVIDIA card under Windows ([`host_fits`]): the waits were
//! seen there, and the guard for a crash of AMD's compiler
//! ([`super::guard_start`]) covers the workers alone.
//!
//! **Plan.** Nothing of this has been seen in the game, and whether a creation
//! beside the game disturbs its threads inside the driver is not known. The
//! same drive with it off and at 1024 settles it: the waits' lines and the
//! frame times while it works, and how many of its pipelines were drawn
//! ([`tell`]). On by default then, or removed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::super::host::HostPipeline;
use super::super::{blobs, manifest, samplers};
use super::{Making, Pending, QUEUE, Queue, cold};

/// How many pipelines it may keep in the run ([`ask`]); 0: off, the default.
static MOST: AtomicU32 = AtomicU32::new(0);

/// What the blobs of the pipelines kept may come to, for each of the number
/// asked for. Those of the nearest mesh shaders were 65 to 82 KB on average, so
/// the number is what ends it; this is for a few blobs of many MB.
const BLOB_SHARE: u64 = 128 << 10;

/// The free physical memory it rests below. The commit guard counts what the
/// page file can take; what is kept here must not send the title's memory there.
const RAM_LEAST: u64 = 2 << 30;

/// How long it rests before it looks again. First draws of new materials come
/// together, so it does not go on right after a title thread's wait either.
const REST: Duration = Duration::from_millis(250);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the prewarm may have its thread, and whether it has.
struct Stand {
    /// The menu's hold is over ([`hold_ended`]).
    open: bool,
    /// The thread is there.
    runs: bool,
    /// A creation failed: no thread for the rest of the run.
    failed: bool,
}

static STAND: Mutex<Stand> = Mutex::new(Stand { open: false, runs: false, failed: false });

impl Stand {
    /// Whether the thread is to be started now that `most` is asked for; it is
    /// there then.
    fn begins(&mut self, most: u32) -> bool {
        let begins = most != 0 && self.open && !self.runs && !self.failed;
        self.runs |= begins;
        begins
    }

    /// Whether the thread, through with its work (`failed`: by a creation that
    /// failed) when `saw` was asked for, leaves now that `most` is. Both this and
    /// [`Stand::begins`] look at the number under the one lock: one set while the
    /// thread ends is seen by it here, or starts another.
    fn ends(&mut self, failed: bool, saw: u32, most: u32) -> bool {
        self.failed |= failed;
        self.runs = !self.failed && most != 0 && most != saw;
        !self.runs
    }
}

/// `pipeline_prewarm` of the settings: the prewarm keeps `most` pipelines at
/// most, none with 0. Set before the title runs, nothing begins until the hold
/// is over ([`hold_ended`]). Changed in the menu, the thread starts now or
/// leaves after the pipeline it is at; those kept stay for the run.
pub(super) fn ask(most: u32) {
    if MOST.swap(most, Ordering::Relaxed) == most {
        return;
    }
    tracing::info!(most, "pipelines (pipeline_prewarm): the most kept for mesh shaders the start left cold (0: off)");
    begin();
}

/// The menu's hold is over ([`super::progress`]): every queued pipeline is
/// made, and what the start left cold is known.
pub(super) fn hold_ended() {
    lock(&STAND).open = true;
    begin();
}

/// Whether the prewarm is for this host (module comment, "Where").
fn host_fits() -> bool {
    !crate::host::on_wine() && larp_shader::emit::host_nvidia()
}

/// Starts the thread if it is wanted and not there ([`Stand::begins`]).
fn begin() {
    if !lock(&STAND).begins(MOST.load(Ordering::Relaxed)) {
        return;
    }
    if !host_fits() {
        // Left as if the thread were there: said once, and never started.
        tracing::info!("pipelines (pipeline_prewarm): nothing is made, it is for NVIDIA cards under Windows only");
        return;
    }
    // One number for the run, whichever thread has it: waiters can raise only
    // the threads with the first ones ([`super::BOOSTABLE`]).
    static SLOT: OnceLock<usize> = OnceLock::new();
    let slot = *SLOT.get_or_init(|| super::NEXT_SLOT.fetch_add(1, Ordering::Relaxed));
    let mut builder = std::thread::Builder::new().name("larp-pipelines-prewarm".into());
    if let Some(stack) = super::worker_stack() {
        builder = builder.stack_size(stack);
    }
    if let Err(e) = builder.spawn(move || run(slot)) {
        lock(&STAND).runs = false;
        tracing::warn!(error = %e, "pipelines (pipeline_prewarm): no thread for it, nothing is made");
    }
}

/// The thread: makes one pipeline for each of the [`cold_shaders`], and looks
/// for more if another number was asked for as it ended ([`Stand::ends`]).
fn run(slot: usize) {
    super::register_worker(slot);
    let mut worker = Worker { slot, raised: None, spare: (Mutex::new(()), AtomicU8::new(super::BOOST_NONE)) };
    loop {
        // At normal priority: the table of all pipelines is locked meanwhile,
        // and each creation of the title's takes that lock.
        worker.priority(true);
        let shaders = cold_shaders(cold::mesh_pipelines(), cold::live);
        with(&SUM, |sum| (sum.state, sum.candidates) = (State::Works, shaders.len() as u64));
        tell(true);
        // One that panics is one that failed: it is given up already ([`Held`]).
        let worked = std::panic::AssertUnwindSafe(|| work(&shaders, &SUM, &mut worker));
        let (state, saw) = std::panic::catch_unwind(worked).unwrap_or((State::Failed, 0));
        with(&SUM, |sum| sum.state = state);
        tell(true);
        if lock(&STAND).ends(state == State::Failed, saw, MOST.load(Ordering::Relaxed)) {
            return;
        }
    }
}

/// A mesh shader no live pipeline carries.
struct Cold {
    /// Where the first of its pipelines stands ([`rank`]).
    first: (u32, u32),
    /// Every pipeline with it, those that may be made first, by [`rank`].
    carriers: Vec<Arc<Pending>>,
}

/// Nothing has made `p`, has it queued or asks for it. Holds only while the
/// queue's lock does ([`take`]).
fn free(p: &Pending) -> bool {
    p.made.get().is_none()
        && p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.queue_state.load(Ordering::Relaxed) == super::NOT_QUEUED
}

/// Whether `p`'s mesh shader is compiled with it or is about to be: it is
/// `live`, or something has it queued or asks for it. One the host refused
/// compiled nothing.
fn taken_up(p: &Pending, live: impl Fn(&Pending) -> bool) -> bool {
    live(p) || (p.made.get().is_none() && !free(p))
}

/// Where `p` stands among those that may be made: how many creations it is from
/// one drawn in an earlier run, then its place in the title's order
/// (`cold::place`). `None` for one that may not be: a quad mask variant, one the
/// list does not have, and one the start did not leave as its blob alone
/// ([`Pending::warmed`]), which is how those left out, skipped or on the list
/// of the compiler's crashes are told.
fn rank(p: &Pending) -> Option<(u32, u32)> {
    let [Some(place), Some(away)] = cold::place_of(p) else { return None };
    (p.base.is_none() && p.warmed.load(Ordering::Relaxed) && free(p)).then_some((away, place))
}

/// The mesh shaders of `meshes` (all pipelines with a mesh stage) that none of
/// them has compiled, or is about to ([`taken_up`]), and that have a pipeline to
/// be made ([`rank`]): nearest to a drawn one first.
fn cold_shaders(meshes: Vec<Arc<Pending>>, live: impl Fn(&Pending) -> bool) -> Vec<Cold> {
    /// After every rank there is.
    const NONE: (u32, u32) = (u32::MAX, u32::MAX);
    // Each ranked once, before anything is sorted: a draw can ask for one
    // meanwhile, and a sort whose keys change under it may panic.
    let mut by_shader: HashMap<usize, Vec<((u32, u32), Arc<Pending>)>> = HashMap::new();
    for p in meshes {
        if let Some(mesh) = cold::mesh_of(&p) {
            by_shader.entry(mesh).or_default().push((rank(&p).unwrap_or(NONE), p));
        }
    }
    let mut shaders: Vec<Cold> = by_shader
        .into_values()
        .filter(|carriers| !carriers.iter().any(|(_, p)| taken_up(p, &live)))
        .filter_map(|mut carriers| {
            carriers.sort_by_key(|&(rank, _)| rank);
            let first = carriers.first()?.0;
            let carriers = carriers.into_iter().map(|(_, p)| p).collect();
            (first != NONE).then_some(Cold { first, carriers })
        })
        .collect();
    shaders.sort_by_key(|shader| shader.first);
    shaders
}

/// What the thread sees before each pipeline ([`step`]).
#[derive(Clone, Copy, Debug)]
struct Look {
    /// How many it may keep ([`MOST`]).
    most: u32,
    /// A title thread waits for a pipeline or makes one.
    title: bool,
    /// Pipelines are queued for the workers or being made by them.
    queued: bool,
    /// The commit guard of the drawn pipelines is paused.
    commit_low: bool,
    /// The PC's free physical memory.
    ram_free: u64,
    /// What the card's use may grow by ([`card_room`]).
    card_room: u64,
}

/// What it does then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Make,
    Rest(State),
    End(State),
}

/// What it is at, for its line ([`tell`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Works,
    TitleWaits,
    WorkersMake,
    CommitLow,
    RamLow,
    CardFull,
    Off,
    NumberKept,
    BytesKept,
    NoneLeft,
    Failed,
}

impl State {
    fn text(self) -> &'static str {
        match self {
            State::Works => "works",
            State::TitleWaits => "rests: a title thread waits for a pipeline or makes one",
            State::WorkersMake => "rests: the workers have pipelines to make",
            State::CommitLow => "rests: the Windows commit headroom is low",
            State::RamLow => "rests: the PC has little memory free",
            State::CardFull => "rests: the card's use is at its target",
            State::Off => "ended: switched off",
            State::NumberKept => "ended: as many as asked for are kept",
            State::BytesKept => "ended: the blobs of those kept are at the bytes allowed",
            State::NoneLeft => "ended: no cold mesh shader is left that it could make a pipeline for",
            State::Failed => "ended for this run: a creation failed",
        }
    }

    fn ended(self) -> bool {
        matches!(self, State::Off | State::NumberKept | State::BytesKept | State::NoneLeft | State::Failed)
    }
}

/// What the thread does after `look`, with `kept` pipelines kept whose blobs
/// have `held` bytes, before one whose blob has `blob`.
fn step(look: &Look, kept: u64, held: u64, blob: u64) -> Step {
    let most = u64::from(look.most);
    if most == 0 {
        Step::End(State::Off)
    } else if kept >= most {
        Step::End(State::NumberKept)
    } else if held + blob > most * BLOB_SHARE {
        Step::End(State::BytesKept)
    } else if look.title {
        Step::Rest(State::TitleWaits)
    } else if look.queued {
        Step::Rest(State::WorkersMake)
    } else if look.commit_low {
        Step::Rest(State::CommitLow)
    } else if look.ram_free < RAM_LEAST {
        Step::Rest(State::RamLow)
    } else if blob > look.card_room {
        Step::Rest(State::CardFull)
    } else {
        Step::Make
    }
}

/// The run around the thread, as it sees it and acts on it ([`Worker`]); a test
/// has its own.
trait Around {
    fn look(&mut self) -> Look;
    /// Whether `p`'s host pipeline is made and kept.
    fn live(&self, p: &Pending) -> bool;
    /// The bytes of the blob `p` would be made from, if it is there.
    fn blob(&self, p: &Pending) -> Option<u64>;
    /// Makes `p` and keeps it.
    fn make(&mut self, p: &Arc<Pending>) -> Made;
    fn rest(&mut self);
}

/// What became of a pipeline ([`Around::make`]).
enum Made {
    /// Made and kept: how long it took, and the bytes of the translations read
    /// for it.
    Kept { took: Duration, translated: u64 },
    /// Something else had it by then.
    Taken,
    Failed,
}

/// Makes one pipeline for each of `shaders`, in order, until a look ends it or
/// none is left: how it ended, and the number asked for at its last look. `sum`
/// is kept up.
fn work(shaders: &[Cold], sum: &Mutex<Option<Sum>>, around: &mut impl Around) -> (State, u32) {
    'shaders: for shader in shaders {
        let mut chosen: Option<(&Arc<Pending>, u64)> = None;
        loop {
            // After each rest again: a draw may have had one made with it.
            if shader.carriers.iter().any(|p| taken_up(p, |p| around.live(p))) {
                with(sum, |s| s.passed += 1);
                continue 'shaders;
            }
            let choose = || {
                let mut ranked = shader.carriers.iter().filter(|p| rank(p).is_some());
                ranked.find_map(|p| Some((p, around.blob(p)?)))
            };
            let Some((p, blob)) = chosen.or_else(choose) else {
                with(sum, |s| s.without_blob += 1);
                continue 'shaders;
            };
            chosen = Some((p, blob));
            let look = around.look();
            let (kept, held) = with(sum, |s| (s.kept, s.bytes));
            match step(&look, kept, held, blob) {
                Step::End(state) => return (state, look.most),
                Step::Rest(state) => {
                    with(sum, |s| s.state = state);
                    around.rest();
                }
                Step::Make => {
                    with(sum, |s| s.state = State::Works);
                    match around.make(p) {
                        Made::Kept { took, translated } => with(sum, |s| {
                            let us = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
                            s.made += 1;
                            s.kept += 1;
                            s.bytes += blob;
                            s.translated += translated;
                            s.took_us += us;
                            s.longest_us = s.longest_us.max(us);
                            s.away = shader.first.0;
                        }),
                        Made::Taken => with(sum, |s| s.passed += 1),
                        Made::Failed => {
                            with(sum, |s| s.made += 1);
                            return (State::Failed, look.most);
                        }
                    }
                    continue 'shaders;
                }
            }
        }
    }
    (State::NoneLeft, around.look().most)
}

/// Takes `p` for the thread in `slot`, as [`Queue::pop`] gives a worker one,
/// unless something else has it or asks for it by now ([`free`]). From then on a
/// draw that asks for it waits for this thread ([`super::claim`]) and raises it,
/// and the workers pass over what shares its shaders, where they can
/// ([`Queue::pop_graphics`]).
fn take(queue: &mut Queue, p: &Pending, slot: usize) -> bool {
    if !free(p) {
        return false;
    }
    for key in p.stage_keys() {
        // As being compiled even if a pipeline with it was started before:
        // those of the start were passed over for their blobs, not made.
        queue.started.insert(key);
        queue.compiling.push((slot, key));
    }
    p.queue_state.store(super::MAKING, Ordering::Relaxed);
    p.maker.store(super::worker_id(slot), Ordering::Release);
    true
}

/// Says what the making of `p` ([`take`]n) came to. Made, it is kept. Not made,
/// it goes back to its first draw as if never taken, if nothing asked for it
/// meanwhile: that this thread's attempt failed (memory that ran out) is not the
/// answer for the run. A draw that did ask waits for an answer, and has this one,
/// as from a worker.
fn settle(p: &Pending, made: Option<HostPipeline>, took: Duration) {
    if made.is_some() {
        p.prewarmed_ms.store(u32::try_from(took.as_millis()).unwrap_or(u32::MAX).max(1), Ordering::Relaxed);
        super::KEPT_FOR_DRAWS.fetch_add(1, Ordering::Relaxed);
        let _ = p.made.set(made);
    } else if !p.release_if_unasked(false) {
        let _ = p.made.set(None);
    }
    {
        let (held, done) = &super::DONE;
        let _held = lock(held);
        done.notify_all();
    }
    #[cfg(feature = "diagnostics")]
    if p.made.get().is_some() {
        p.tell_dropped();
    }
}

/// A pipeline the thread has taken, given up however its making ends, by a panic
/// too: left as being made, it would hold the draw that asks for it for good.
struct Held<'a> {
    p: &'a Pending,
    slot: usize,
    made: Option<HostPipeline>,
    took: Duration,
    /// Dropped last, after what is told of it ([`settle`]), as a worker's.
    _making: Making<'a>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        settle(self.p, self.made.take(), self.took);
        MAKES.store(0, Ordering::Relaxed);
        lock(&QUEUE).done(self.slot);
    }
}

/// The thread's id in [`Pending::maker`] while it makes a pipeline, else 0.
static MAKES: AtomicU32 = AtomicU32::new(0);

/// The thread, and the run as it sees it.
///
/// It runs below normal, as the workers do, only while it is in the creation of
/// a pipeline, which is the driver's for nearly all of its time. The rest is at
/// normal priority, and short: those are our own locks, and a title thread that
/// comes to one of them while a thread below normal holds it, and gets no
/// processor, stands there with nothing to raise that thread.
struct Worker {
    slot: usize,
    /// Its priority as it knows it ([`super::set_own_priority`]).
    raised: Option<bool>,
    /// Its lock and mark if its slot has none a waiter could raise it by.
    spare: (Mutex<()>, AtomicU8),
}

impl Worker {
    /// Its lock and mark ([`super::PRIORITY_LOCKS`], [`super::BOOSTED`]).
    fn marks(&self) -> (&Mutex<()>, &AtomicU8) {
        match (super::PRIORITY_LOCKS.get(self.slot), super::BOOSTED.get(self.slot)) {
            (Some(lock), Some(mark)) => (lock, mark),
            _ => (&self.spare.0, &self.spare.1),
        }
    }

    /// Sets its priority, normal or below; left as it is while a waiter has it
    /// raised.
    fn priority(&mut self, normal: bool) {
        let (lock, mark) = self.marks();
        self.raised = super::set_own_priority(lock, mark, self.raised, normal, |normal| {
            super::set_own_thread_priority(normal);
        });
    }
}

impl Around for Worker {
    fn look(&mut self) -> Look {
        self.priority(true);
        Look {
            most: MOST.load(Ordering::Relaxed),
            title: super::IN_WAIT.load(Ordering::Relaxed) != 0 || super::HERE_NOW.load(Ordering::Relaxed) != 0,
            queued: super::WAITING.load(Ordering::Relaxed) != 0,
            // As the progress thread last read it, at most
            // [`super::COMMIT_SAMPLE_INTERVAL`] ago.
            commit_low: super::DRAWN_COMMIT_LOW.load(Ordering::Relaxed),
            ram_free: crate::host::physical_ram().map_or(u64::MAX, |(free, _)| free),
            card_room: card_room(),
        }
    }

    fn live(&self, p: &Pending) -> bool {
        cold::live(p)
    }

    fn blob(&self, p: &Pending) -> Option<u64> {
        blob_of(p)
    }

    fn make(&mut self, p: &Arc<Pending>) -> Made {
        if !take(&mut lock(&QUEUE), p, self.slot) {
            return Made::Taken;
        }
        let id = super::worker_id(self.slot);
        let _making = Making::new(&p.maker, id);
        let mut held = Held { p, slot: self.slot, made: None, took: Duration::ZERO, _making };
        MAKES.store(id, Ordering::Relaxed);
        super::forget_described();
        let began = Instant::now();
        let mut translated = 0;
        let made = unless_it_panics(p, || {
            translated = translate(p);
            self.priority(false);
            HostPipeline::new(&p.shaders, p.graphics.as_deref(), false)
        });
        self.priority(true);
        let took = began.elapsed();
        let done = if made.is_some() {
            manifest::note(&p.key, blobs::take_last_name(), samplers::take_run_own());
            Made::Kept { took, translated }
        } else {
            Made::Failed
        };
        (held.made, held.took) = (made, took);
        drop(held);
        // A waiter that raised it did so for this pipeline, given up by now.
        let (lock, mark) = self.marks();
        self.raised = super::after_made(lock, mark, self.raised);
        done
    }

    fn rest(&mut self) {
        std::thread::sleep(REST);
    }
}

/// What `make` makes of `p`. A panic in it is said with `p`'s shaders, and is a
/// creation that failed like another ([`Made::Failed`]).
fn unless_it_panics<T>(p: &Pending, make: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|panic| {
        super::panicked(p, &*panic);
        None
    })
}

/// What the card's use may grow by and stay at its target
/// (`crate::cardmem::Figures::target`); without figures, anything, as
/// `cardmem::may_grow` has it. By the figures a frame last asked for: the look
/// of `cardmem::figures` is taken under a lock the title's threads come to. (A
/// thread that has it just then leaves none to see here: one pipeline more.)
fn card_room() -> u64 {
    crate::cardmem::last_figures().map_or(u64::MAX, |f| f.target().saturating_sub(f.used))
}

/// The bytes of `p`'s blob, if the warm manifest names one that is there: made
/// from it, the pipeline is loaded and not compiled whole.
fn blob_of(p: &Pending) -> Option<u64> {
    let name = manifest::expected(&p.key)?;
    if !blobs::on_disk(&name) {
        return None;
    }
    // Its file is where `blobs::path_of` puts it. One without (made in this run
    // and still queued for the writer) is counted as its share.
    let file = blobs::entries_dir().map(|dir| dir.join(&name[..2]).join(&name[2..]));
    Some(file.and_then(|file| std::fs::metadata(file).ok()).map_or(BLOB_SHARE, |meta| meta.len()))
}

/// Reads the translations of `p`'s shaders this process does not have yet, and
/// the bytes of their code: they stay for the run. Before the creation asks for
/// them and at normal priority: a title thread that needs one of these shaders
/// for another pipeline waits for whoever began to read it, and raises no one.
fn translate(p: &Pending) -> u64 {
    let missing = p.shaders.iter().filter(|s| s.translated.get().is_none());
    missing.filter_map(|s| s.translated()).map(|t| t.host.dxil.len() as u64).sum()
}

/// What the prewarm is at as a title thread begins to wait for `p`, for the line
/// of that wait ([`super::wait_for`]).
pub(super) fn at_wait(p: &Pending) -> &'static str {
    at_it(MAKES.load(Ordering::Relaxed), p.maker.load(Ordering::Relaxed))
}

/// [`at_wait`], given what the thread `makes` a pipeline as ([`MAKES`]) and the
/// `maker` of the one waited for.
fn at_it(makes: u32, maker: u32) -> &'static str {
    match makes {
        0 => "makes none",
        id if id == maker => "makes this one",
        _ => "makes another",
    }
}

/// Pipelines of the prewarm a draw asked for once they were made, and what their
/// making had taken, in ms.
static DRAWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A draw asks for `p` for the first time ([`super::ready`]).
pub(super) fn note_asked(p: &Pending) {
    let ms = p.prewarmed_ms.load(Ordering::Relaxed);
    if ms != 0 {
        DRAWN[0].fetch_add(1, Ordering::Relaxed);
        DRAWN[1].fetch_add(u64::from(ms), Ordering::Relaxed);
    }
}

/// What the prewarm did in the run, for its line ([`tell`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    state: State,
    /// Mesh shaders to make a pipeline for, as last looked for
    /// ([`cold_shaders`]).
    candidates: u64,
    /// Creations begun, the pipelines kept of them, and these ones' blobs'
    /// bytes.
    made: u64,
    kept: u64,
    bytes: u64,
    /// Mesh shaders passed over: a draw had a pipeline made with it first, or
    /// none of its pipelines has a blob.
    passed: u64,
    without_blob: u64,
    /// The time of the creations, all and the longest, in µs.
    took_us: u64,
    longest_us: u64,
    /// The bytes of the translations read for them ([`translate`]).
    translated: u64,
    /// How far the last one made is from a drawn one ([`Pending::drawn_off`]).
    away: u32,
}

/// `None` until the thread first runs.
static SUM: Mutex<Option<Sum>> = Mutex::new(None);

fn with<R>(sum: &Mutex<Option<Sum>>, f: impl FnOnce(&mut Sum) -> R) -> R {
    f(lock(sum).get_or_insert_with(Sum::default))
}

/// What a line told: the sum, and [`DRAWN`].
type Told = (Sum, [u64; 2]);

/// Whether the line is said again at `at`: with news since the last one
/// (`said`), and a minute after it, or five once the thread has ended and only
/// the draws go on.
fn due(said: Option<(Instant, Told)>, news: Told, at: Instant) -> bool {
    let every = Duration::from_secs(if news.0.state.ended() { 300 } else { 60 });
    said.is_none_or(|(when, told)| told != news && at.saturating_duration_since(when) >= every)
}

/// Says what the prewarm did: by its thread as it begins and ends (`now`), and
/// in between and after by the progress thread ([`super::progress`]) when a line
/// is [`due`]. Nothing if it never ran.
pub(super) fn tell(now: bool) {
    static SAID: Mutex<Option<(Instant, Told)>> = Mutex::new(None);
    let Some(sum) = *lock(&SUM) else { return };
    let drawn = [0, 1].map(|i| DRAWN[i].load(Ordering::Relaxed));
    {
        let mut said = lock(&SAID);
        let at = Instant::now();
        if !now && !due(*said, (sum, drawn), at) {
            return;
        }
        *said = Some((at, (sum, drawn)));
    }
    let mb = |bytes: u64| bytes as f64 / 1e6;
    tracing::info!(
        state = sum.state.text(),
        most = MOST.load(Ordering::Relaxed),
        candidates = sum.candidates,
        made = sum.made,
        kept = sum.kept,
        blobs_mb = format_args!("{:.1}", mb(sum.bytes)),
        translations_mb = format_args!("{:.1}", mb(sum.translated)),
        drawn_distance = sum.away,
        passed_over = sum.passed,
        without_blob = sum.without_blob,
        making_s = format_args!("{:.1}", sum.took_us as f64 / 1e6),
        longest_ms = sum.longest_us / 1000,
        drawn_since = drawn[0],
        drawn_since_had_taken_ms = drawn[1],
        "pipelines (pipeline_prewarm): one live pipeline for each mesh shader the start left cold, made beside the \
         game; a draw that finds its own made does not stand for the driver's compile"
    );
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering::Relaxed;

    use super::super::super::Shader;
    use super::super::tests::{counted_right, shader};
    use super::super::{FINISHED, MAKING, NOT_QUEUED, QUEUED, REQUESTED, WAITING, claim};
    use super::*;

    const GIB: u64 = 1 << 30;

    /// A listed pipeline the start left as its blob alone, `away` creations from
    /// a drawn one, told by its pixel shader `name`.
    fn left(mesh: &Arc<Shader>, name: &str, place: u32, away: u32) -> Arc<Pending> {
        let p = Pending::new(vec![mesh.clone(), shader("pixel", name)], None);
        p.warmed.store(true, Relaxed);
        p.listed_at.store(place, Relaxed);
        p.drawn_off.store(away, Relaxed);
        Arc::new(p)
    }

    fn name(p: &Pending) -> String {
        p.shaders[1].hash.clone()
    }

    /// One left pipeline for each of `n` mesh shaders, each a creation further
    /// from a drawn one.
    fn row(n: u32) -> Vec<Cold> {
        cold_shaders(
            (0..n).map(|i| left(&shader("mesh", &format!("m{i}")), &format!("p{i}"), i, i + 1)).collect(),
            |_| false,
        )
    }

    /// With nothing against making one.
    const CLEAR: Look =
        Look { most: 1024, title: false, queued: false, commit_low: false, ram_free: 16 * GIB, card_room: 2 * GIB };

    /// A run without a host: what the thread sees is set, and what it makes is
    /// noted and then live.
    struct Fake {
        look: Look,
        /// For how many rests a title thread waits.
        waits: u32,
        rests: u32,
        blob: Option<u64>,
        fails: Option<&'static str>,
        live: Vec<Arc<Pending>>,
        /// What happens during each rest.
        meanwhile: Box<dyn Fn()>,
    }

    impl Fake {
        fn new(look: Look) -> Fake {
            let meanwhile = Box::new(|| ());
            Fake { look, waits: 0, rests: 0, blob: Some(80 << 10), fails: None, live: Vec::new(), meanwhile }
        }

        fn made(&self) -> Vec<String> {
            self.live.iter().map(|p| name(p)).collect()
        }
    }

    impl Around for Fake {
        fn look(&mut self) -> Look {
            Look { title: self.look.title || self.rests < self.waits, ..self.look }
        }
        fn live(&self, p: &Pending) -> bool {
            self.live.iter().any(|live| std::ptr::eq(&**live, p))
        }
        fn blob(&self, _: &Pending) -> Option<u64> {
            self.blob
        }
        fn make(&mut self, p: &Arc<Pending>) -> Made {
            assert_eq!(self.rests, self.waits, "made beside a title thread that waits");
            if self.fails.is_some_and(|fails| name(p) == fails) {
                return Made::Failed;
            }
            self.live.push(p.clone());
            Made::Kept { took: Duration::from_millis(300), translated: 1000 }
        }
        fn rest(&mut self) {
            self.rests += 1;
            (self.meanwhile)();
        }
    }

    fn sum(kept: &Mutex<Option<Sum>>) -> Sum {
        lock(kept).unwrap_or_default()
    }

    #[test]
    fn each_cold_mesh_shader_is_made_once_the_nearest_to_a_drawn_pipeline_first() {
        let m: Vec<Arc<Shader>> = (0..9).map(|i| shader("mesh", &format!("m{i}"))).collect();
        let live = left(&m[2], "live", 50, 1);
        let variant = Arc::new(Pending::quad_of(&left(&m[3], "base", 51, 1)));
        let asked = left(&m[4], "asked", 52, 1);
        asked.asked.store(7, Relaxed);
        let refused = left(&m[5], "refused", 53, 1);
        let _ = refused.made.set(None);
        let unlisted = left(&m[6], "unlisted", cold::UNKNOWN, cold::UNKNOWN);
        let undrawn = left(&m[7], "undrawn", 54, cold::UNKNOWN);
        // Skipped, left out or never queued: no blob of its own this run.
        let unwarmed = left(&m[8], "unwarmed", 55, 1);
        unwarmed.warmed.store(false, Relaxed);
        let all = vec![
            left(&m[0], "far", 10, 9),
            left(&m[0], "near", 12, 3),
            left(&m[1], "nearest", 40, 2),
            live.clone(),
            left(&m[2], "beside the live one", 49, 2),
            left(&m[3], "beside the live variant", 48, 2),
            variant.clone(),
            asked,
            left(&m[4], "beside the one asked for", 47, 1),
            refused,
            left(&m[5], "beside the refused one", 11, 3),
            unlisted,
            undrawn,
            unwarmed,
        ];
        let is_live = |p: &Pending| std::ptr::eq(p, &*live) || std::ptr::eq(p, &*variant);
        let shaders = cold_shaders(all, is_live);
        let first: Vec<String> = shaders.iter().map(|s| name(&s.carriers[0])).collect();
        assert_eq!(first, ["nearest", "beside the refused one", "near"]);
        assert_eq!(shaders[2].carriers.len(), 2, "the farther one is kept in mind, to see it made by a draw");

        let (kept, mut around) = (Mutex::new(None), Fake::new(CLEAR));
        assert_eq!(work(&shaders, &kept, &mut around), (State::NoneLeft, 1024));
        assert_eq!(around.made(), first);
        assert_eq!((sum(&kept).made, sum(&kept).kept, sum(&kept).away), (3, 3, 3));
        assert!(cold_shaders(Vec::new(), |_| false).is_empty());
    }

    #[test]
    fn it_ends_at_the_number_asked_for_at_the_bytes_and_when_switched_off() {
        let shaders = row(6);
        let (kept, mut around) = (Mutex::new(None), Fake::new(Look { most: 4, ..CLEAR }));
        assert_eq!(work(&shaders, &kept, &mut around), (State::NumberKept, 4));
        assert_eq!(around.made(), ["p0", "p1", "p2", "p3"]);
        assert_eq!(sum(&kept).bytes, 4 * (80 << 10));
        // Raised in the menu: on from there, and those kept count on.
        around.look.most = 5;
        assert_eq!(work(&shaders, &kept, &mut around), (State::NumberKept, 5));
        assert_eq!((sum(&kept).kept, sum(&kept).passed), (5, 4));
        // Lowered under what is kept, and switched off: nothing more.
        around.look.most = 2;
        assert_eq!(work(&shaders, &kept, &mut around), (State::NumberKept, 2));
        around.look.most = 0;
        assert_eq!(work(&shaders, &kept, &mut around), (State::Off, 0));
        assert_eq!(around.made().len(), 5);

        // Blobs of many MB: the bytes end it before the number does.
        let (kept, mut around) = (Mutex::new(None), Fake::new(Look { most: 4, ..CLEAR }));
        around.blob = Some(200 << 10);
        assert_eq!(work(&shaders, &kept, &mut around), (State::BytesKept, 4));
        assert_eq!(sum(&kept).kept, 2);
        assert!(sum(&kept).bytes <= 4 * BLOB_SHARE);
    }

    #[test]
    fn it_rests_while_a_title_thread_waits_and_goes_on_after() {
        let shaders = row(3);
        let (kept, mut around) = (Mutex::new(None), Fake::new(CLEAR));
        around.waits = 4;
        // `Fake::make` asserts that none is made before the wait is over.
        assert_eq!(work(&shaders, &kept, &mut around), (State::NoneLeft, 1024));
        assert_eq!((around.rests, around.made().len()), (4, 3));
    }

    #[test]
    fn it_makes_one_only_with_nothing_against_it() {
        let blob = 80 << 10;
        let with = |look: Look| step(&look, 0, 0, blob);
        assert_eq!(with(CLEAR), Step::Make);
        assert_eq!(with(Look { title: true, ..CLEAR }), Step::Rest(State::TitleWaits));
        assert_eq!(with(Look { queued: true, ..CLEAR }), Step::Rest(State::WorkersMake));
        assert_eq!(with(Look { commit_low: true, ..CLEAR }), Step::Rest(State::CommitLow));
        assert_eq!(with(Look { ram_free: RAM_LEAST - 1, ..CLEAR }), Step::Rest(State::RamLow));
        assert_eq!(with(Look { card_room: blob - 1, ..CLEAR }), Step::Rest(State::CardFull));
        assert_eq!(with(Look { card_room: blob, ..CLEAR }), Step::Make);
        // What ends it comes before what it would rest for.
        assert_eq!(with(Look { most: 0, title: true, ..CLEAR }), Step::End(State::Off));
        assert_eq!(step(&Look { queued: true, ..CLEAR }, 1024, 0, blob), Step::End(State::NumberKept));
    }

    #[test]
    fn a_mesh_shader_a_draw_had_compiled_meanwhile_is_passed_over() {
        let mesh = shader("mesh", "m");
        let [near, far] = [left(&mesh, "near", 0, 1), left(&mesh, "far", 1, 2)];
        let shaders = cold_shaders(vec![near, far.clone()], |_| false);
        assert_eq!(shaders.len(), 1);
        let (kept, mut around) = (Mutex::new(None), Fake::new(CLEAR));
        // It rests for the title; meanwhile a draw asks for another with it.
        around.waits = 1;
        around.meanwhile = Box::new(move || far.asked.store(9, Relaxed));
        assert_eq!(work(&shaders, &kept, &mut around), (State::NoneLeft, 1024));
        assert!(around.made().is_empty());
        assert_eq!((sum(&kept).passed, sum(&kept).made), (1, 0));
    }

    #[test]
    fn a_pipeline_without_a_blob_is_left_to_its_draw() {
        let (kept, mut around) = (Mutex::new(None), Fake::new(CLEAR));
        around.blob = None;
        assert_eq!(work(&row(3), &kept, &mut around), (State::NoneLeft, 1024));
        assert_eq!((sum(&kept).without_blob, sum(&kept).made), (3, 0));
    }

    #[test]
    fn the_first_creation_that_fails_ends_it_for_the_run() {
        let (kept, mut around) = (Mutex::new(None), Fake::new(CLEAR));
        around.fails = Some("p1");
        assert_eq!(work(&row(4), &kept, &mut around), (State::Failed, 1024));
        assert_eq!(around.made(), ["p0"]);
        assert_eq!((sum(&kept).made, sum(&kept).kept), (2, 1));
        let mut stand = Stand { open: true, runs: true, failed: false };
        assert!(stand.ends(true, 1024, 2048), "another number does not bring it back");
        assert!(!stand.begins(2048));
    }

    #[test]
    fn it_takes_only_one_nothing_has_or_asks_for_and_a_draw_then_waits_for_it() {
        let mesh = shader("mesh", "m");
        let mut queue = Queue::new();
        for state in [QUEUED, REQUESTED, MAKING] {
            let p = left(&mesh, "busy", 0, 1);
            p.queue_state.store(state, Relaxed);
            assert!(!take(&mut queue, &p, 40));
            assert_eq!((p.queue_state.load(Relaxed), p.maker.load(Relaxed)), (state, 0));
        }
        let asked = left(&mesh, "asked", 0, 1);
        asked.asked.store(3, Relaxed);
        assert!(!take(&mut queue, &asked, 40));
        let refused = left(&mesh, "refused", 0, 1);
        let _ = refused.made.set(None);
        assert!(!take(&mut queue, &refused, 40));

        counted_right(|| {
            let mut queue = Queue::new();
            let counted = [&WAITING, &FINISHED].map(|n| n.load(Relaxed));
            let p = left(&mesh, "free", 0, 1);
            assert!(take(&mut queue, &p, 40));
            assert_eq!(p.maker.load(Relaxed), super::super::worker_id(40));
            // A draw asks: the queue takes nothing up (a pipeline is waited for in
            // `WAITING` only if it does), and the draw cannot make it either.
            p.asked.store(5, Relaxed);
            assert_eq!(queue.push(&p, REQUESTED), None);
            assert!(!claim(&p));
            [&WAITING, &FINISHED].map(|n| n.load(Relaxed)) == counted
        });
        assert!(take(&mut queue, &left(&mesh, "free", 0, 1), 40));

        // A worker takes what shares no shader with it first, while it lasts.
        let (beside, other) = (left(&mesh, "beside", 1, 1), left(&shader("mesh", "n"), "other", 2, 1));
        let late = left(&mesh, "late", 3, 1);
        for p in [&beside, &other, &late] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(queue.pop(0).map(|p| name(&p)).as_deref(), Some("other"));
        queue.done(40);
        assert_eq!(queue.pop(0).map(|p| name(&p)).as_deref(), Some("beside"));
    }

    #[test]
    fn a_failure_is_no_answer_unless_a_draw_waits_for_one() {
        counted_right(a_failure_is_no_answer);
    }

    fn a_failure_is_no_answer() -> bool {
        let counted = [&WAITING, &FINISHED].map(|n| n.load(Relaxed));
        let mesh = shader("mesh", "m");
        let mut queue = Queue::new();
        let p = left(&mesh, "unasked", 0, 1);
        assert!(take(&mut queue, &p, 40));
        settle(&p, None, Duration::ZERO);
        // As before it was taken: its first draw queues it, claims it, makes it.
        assert!(p.made.get().is_none());
        assert_eq!(p.queue_state.load(Relaxed), NOT_QUEUED);
        assert!(free(&p) && rank(&p).is_some());
        assert_eq!(queue.push(&p, REQUESTED), Some(true));
        assert!(claim(&p));

        let p = left(&mesh, "asked", 0, 1);
        assert!(take(&mut queue, &p, 40));
        p.asked.store(11, Relaxed);
        settle(&p, None, Duration::ZERO);
        assert!(matches!(p.made.get(), Some(None)), "the draw waits for an answer");
        [&WAITING, &FINISHED].map(|n| n.load(Relaxed)) == counted
    }

    /// A panic inside the creation ends the thread; the draw that asks for the
    /// pipeline later must not wait for it.
    #[test]
    fn a_pipeline_is_given_up_when_its_making_panics() {
        let p = left(&shader("mesh", "m"), "p", 0, 1);
        assert!(take(&mut Queue::new(), &p, 40));
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _making = Making::new(&p.maker, super::super::worker_id(40));
            let _held = Held { p: &p, slot: 40, made: None, took: Duration::ZERO, _making };
            std::panic::resume_unwind(Box::new("in the creation"));
        }));
        assert!(ended.is_err());
        assert_eq!((p.queue_state.load(Relaxed), p.maker.load(Relaxed)), (NOT_QUEUED, 0));
        assert!(free(&p));
    }

    /// The panic is a creation that failed, said with the shaders by the thread
    /// that knows them; what it left on the thread is taken back.
    #[test]
    fn a_panic_in_a_creation_is_a_creation_that_failed() {
        std::thread::spawn(|| {
            let p = left(&shader("mesh", "m"), "p", 0, 1);
            assert_eq!(unless_it_panics(&p, || Some(7)), Some(7));
            assert_eq!(unless_it_panics(&p, || None::<u8>), None);
            let made: Option<u8> =
                unless_it_panics(&p, || blobs::unless_on_disk(true, || panic!("in the translator")).0);
            assert_eq!(made, None);
            assert!(!blobs::warming() && p.made.get().is_none(), "what becomes of it is `settle`'s");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn it_is_off_by_default_and_has_no_thread_before_the_hold_ends() {
        assert_eq!(MOST.load(Relaxed), 0);
        assert!(lock(&SUM).is_none(), "nothing to say");
        let mut stand = Stand { open: false, runs: false, failed: false };
        // The settings are read before the title runs.
        assert!(!stand.begins(0) && !stand.begins(1024));
        stand.open = true;
        assert!(!stand.begins(0), "off: the end of the hold starts nothing");
        assert!(stand.begins(1024));
        assert!(!stand.begins(2048), "one at a time");
    }

    #[test]
    fn a_number_set_while_the_thread_ends_is_not_lost() {
        let there = || Stand { open: true, runs: true, failed: false };
        // Switched off and on again between its last look and its end: it goes on.
        let mut stand = there();
        assert!(!stand.ends(false, 0, 1024));
        assert!(!stand.begins(1024), "and is the one thread");
        // Set after its end: another starts.
        let mut stand = there();
        assert!(stand.ends(false, 0, 0));
        assert!(stand.begins(1024));
        // The same number as it saw, or off: through.
        let mut stand = there();
        assert!(stand.ends(false, 512, 512));
        assert!(there().ends(false, 512, 0));
    }

    #[test]
    fn its_line_comes_with_news_and_not_more_than_once_a_minute() {
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        let told = (Sum { made: 1, ..Sum::default() }, [0, 0]);
        let more = (Sum { made: 2, ..Sum::default() }, [0, 0]);
        assert!(due(None, told, start));
        assert!(!due(Some((start, told)), told, after(3600)), "no news");
        assert!(!due(Some((start, told)), more, after(59)));
        assert!(due(Some((start, told)), more, after(60)));
        // Ended: only the draws go on, told every five minutes.
        let ended = Sum { state: State::NumberKept, ..told.0 };
        assert!(!due(Some((start, (ended, [0, 0]))), (ended, [3, 900]), after(299)));
        assert!(due(Some((start, (ended, [0, 0]))), (ended, [3, 900]), after(300)));
    }

    #[test]
    fn a_draw_that_finds_its_pipeline_made_is_counted_and_a_wait_says_who_had_it() {
        let before = [0, 1].map(|i| DRAWN[i].load(Relaxed));
        let p = left(&shader("mesh", "m"), "p", 0, 1);
        note_asked(&p);
        assert_eq!([0, 1].map(|i| DRAWN[i].load(Relaxed)), before, "not the prewarm's");
        p.prewarmed_ms.store(640, Relaxed);
        note_asked(&p);
        assert_eq!([0, 1].map(|i| DRAWN[i].load(Relaxed)), [before[0] + 1, before[1] + 640]);
        assert_eq!([at_it(0, 0), at_it(0, 3)], ["makes none"; 2]);
        assert_eq!([at_it(9, 9), at_it(9, 3), at_it(9, 0)], ["makes this one", "makes another", "makes another"]);
    }

    /// The thread's own way through a creation, as far as it goes without a
    /// host: one that is refused before a host is asked for.
    #[test]
    fn the_thread_itself_gives_up_a_pipeline_it_cannot_make() {
        let hull = shader("hull", "no stage the host has");
        assert!(hull.translated.set(None).is_ok());
        let p = Arc::new(Pending::new(vec![hull], None));
        let slot = super::super::BOOSTABLE - 1;
        let mut worker = Worker { slot, raised: None, spare: (Mutex::new(()), AtomicU8::new(0)) };
        assert!(matches!(worker.make(&p), Made::Failed));
        assert!(free(&p) && p.made.get().is_none(), "as before it was taken");
        assert_eq!((p.maker.load(Relaxed), p.prewarmed_ms.load(Relaxed)), (0, 0));
        assert!(lock(&QUEUE).compiling.iter().all(|&(by, _)| by != slot), "no worker passes over its shaders");
        assert_eq!(worker.raised, Some(true), "at normal priority again");
        // One a draw asks for is the draw's.
        p.asked.store(4, Relaxed);
        assert!(matches!(worker.make(&p), Made::Taken));
        // Without a warm manifest there is no blob to make one from.
        let kept = Mutex::new(None);
        assert_eq!(work(&row(2), &kept, &mut worker), (State::NoneLeft, 0));
        assert_eq!((sum(&kept).without_blob, sum(&kept).made), (2, 0));
    }
}
