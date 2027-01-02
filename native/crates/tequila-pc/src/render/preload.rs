//! More pipelines than those of earlier runs, made while the game loads (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! [`super::ahead`] has what a run drew with and what is often drawn with: some 5,000 of the 114,000 forms that are kept on disk. Whoever drives
//! somewhere new wants others, and a street full of them stands still for each: 4 to 8 ms from disk, and 20 to 240 when Windows is busy with its file. So
//! the rest of what may stay is filled too, the likeliest first ([`likely`]), as long as nobody plays. Of what no list named, two long drives wanted 837
//! of 3,670 compute pipelines, about one in sixty of what draws with programs a list knows, and one in several hundred of the rest (the test
//! `what_a_fuller_start_would_have_had`).
//!
//! All of them cannot be there. On an RTX 4080 (driver 32.0.16.2114) the driver has 0.43 MB of ordinary memory for each that was drawn with (4,040: 1,728
//! MB), and 12,000, most of them only made, are 2,562 MB: 15 GB for all of them at the least, 48 at the most. [`Preload::asked`] says how many are. From
//! disk the 6,727 of those that no list names took 2.8 s on eight threads (the test `what_a_fuller_start_costs`).
//!
//! In play nothing of this goes on by itself: the driver makes pipelines slower the more threads ask it, and a draw may be one that asks.
use std::collections::HashSet;
use std::sync::{PoisonError, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::ahead::{Wanted, in_order, name_of};
use super::compiled::Name;
use super::desc::Pipeline;
use super::frames;
use super::pipelines::{KEPT, Short, Why, kept_with, memory_here};
use super::prepare::Headroom;
use super::programs::Programs;
use crate::panels::waiting::{self, Wish};

/// What a state is counted with, a little more than it takes.
const EACH: u64 = 512 << 10;
/// Ordinary memory the game takes after its start, which is not given away; and of what the page file backs, more.
const GAME: u64 = 14 << 30;
const GAME_COMMIT: u64 = 18 << 30;
/// With less than this left nothing more is made, whatever was counted at the start.
const LEAST: Headroom = Headroom { commit: 6 << 30, ram: 4 << 30 };
/// Free slots kept below `most` in `Auto` so active play does not trigger immediate eviction sweeps.
const ROOM: usize = 2048;
/// So many forms that fade come besides at the most ([`used_first`]). They take places of [`ROOM`], as they do when play asks for them.
const FADING: usize = ROOM / 4;
/// So many are in the queue at a time: what is asked for meanwhile does not stand behind thousands, and memory is looked at in between.
const BATCH: usize = 256;
/// With a number of the player's own, this goes on in play: one after the other, with a pause between them.
const PAUSE: Duration = Duration::from_millis(20);
const LOOK: Duration = Duration::from_millis(5);
const LOOK_IN_PLAY: Duration = Duration::from_millis(250);
/// How long nothing may get on while the start waits ([`Preload::wait`]).
const STANDS: Duration = Duration::from_secs(30);
/// Give a warm driver cache a short head start. Slow disks and recompiles still run in the background.
const WARM_BUDGET: Duration = Duration::from_secs(7);

/// So many states are made besides, each for its pair of programs ([`super::warm`]): some 0.1 MB for one nothing is drawn with. (Of the 55 pipelines a
/// draw stood still for in a long drive, 48 had their pair among the first 12,000 of these, 41 among 8,000.)
const PAIRS: usize = 10_000;
/// They are made beside the game, so this much stays free, and what the game has not taken yet: with a world around it, it has [`GROWN`].
const BESIDE: Headroom = Headroom { commit: 6 << 30, ram: 3 << 30 };
const GROWN: u64 = 10 << 30;
/// With less than this the states nobody ever drew with go again.
const SHORT: Headroom = Headroom { commit: 4 << 30, ram: 2 << 30 };

/// With less ordinary memory than this, or less than [`PAGED`] in the page file, it is not left to Windows what goes.
const HARDLY: u64 = 768 << 20;
const PAGED: u64 = 12 << 30;

/// Whether the PC is so short of memory that what was only made ahead goes, and how much of it.
pub(super) fn is_short() -> Short {
    let Some(free) = Headroom::now() else { return Short::No };
    let now = shortage(free);
    static SAID: AtomicU8 = AtomicU8::new(0);
    if SAID.swap(now as u8, Relaxed) != now as u8 {
        tracing::info!(ram_mib = free.ram >> 20, commit_mib = free.commit >> 20, "PC renderer: memory for pipelines made ahead: short of it: {now:?}");
    }
    now
}

fn shortage(free: Headroom) -> Short {
    match () {
        () if free.ram >= SHORT.ram && free.commit >= SHORT.commit => Short::No,
        () if free.ram >= HARDLY && free.commit >= PAGED => Short::Ram,
        () => Short::All,
    }
}

/// Whether there is memory for more states beside a game that has `own` by now.
fn has_room(free: Option<Headroom>, own: u64) -> bool {
    let coming = GROWN.saturating_sub(own);
    free.is_some_and(|free| free.ram >= BESIDE.ram + coming && free.commit >= BESIDE.commit + coming)
}

/// Still to be asked for, for the bar of the start.
static COMING: AtomicU64 = AtomicU64::new(0);
/// What was asked for by name, by the start and since. None: nobody wrote it down, for the start makes only what lists name.
static ASKED: RwLock<Option<HashSet<Name>>> = RwLock::new(None);

fn asked_for(some: &[Wanted]) {
    let names: Vec<Name> = some.iter().map(|(of, quad)| name_of(of, *quad)).collect();
    ASKED.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().extend(names);
}

/// Whether [`is_new`] has an answer: not while the start still has some to ask for.
pub(super) fn knows() -> bool {
    COMING.load(Relaxed) == 0 && ASKED.read().unwrap_or_else(PoisonError::into_inner).is_some()
}

/// Whether nobody has asked for a pipeline yet, neither the start nor play. It counts as asked for from here on.
pub(super) fn is_new(name: Name) -> bool {
    let known = ASKED.read().unwrap_or_else(PoisonError::into_inner).as_ref().is_none_or(|all| all.contains(&name));
    !known && ASKED.write().unwrap_or_else(PoisonError::into_inner).as_mut().is_some_and(|all| all.insert(name))
}

pub(super) fn paced() -> bool {
    super::dlss_inputs::says("LARP_PC_PRELOAD_PACE")
}

/// Only the startup producer may wait for space. Recorders also call prepare (for the quad mask).
/// The earlier-run and frequent lists arrive before fill and used to bypass its batch limit entirely.
pub(super) fn pace_startup(pending: impl Fn() -> u64) {
    if pending() < BATCH as u64 || std::thread::current().name() != Some("pc-ahead") {
        return;
    }
    while pending() > (BATCH / 2) as u64 {
        std::thread::sleep(LOOK);
    }
}

/// How many are not in the renderer's own queue yet, while nobody plays.
pub(super) fn coming() -> u64 {
    if frames::world_drawn() { 0 } else { COMING.load(Relaxed) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// As it was before: what lists name, and no more.
    Names,
    Auto,
    /// As many as there are, or so many, if there is memory for them.
    Most(usize),
}

impl How {
    /// `LARP_PC_STARTUP_PRELOAD`, `LARP_PC_PRELOAD_ALL` and `LARP_PC_PRELOAD_LIMIT`.
    fn of(startup: Option<&str>, all: Option<&str>, limit: Option<&str>) -> How {
        let is = |v: Option<&str>, names: &[&str]| v.is_some_and(|v| names.contains(&v.trim().to_ascii_lowercase().as_str()));
        if is(startup, &["0", "off", "false", "no"]) {
            return How::Names;
        }
        if is(all, &["1", "on", "true", "yes"]) {
            return How::Most(usize::MAX);
        }
        match limit.map(str::trim).and_then(|n| n.parse().ok()) {
            Some(n) => How::Most(n),
            None if is(limit, &["all"]) => How::Most(usize::MAX),
            None => How::Auto,
        }
    }

    /// How many states are to be there when the game begins, what lists name among them. `total`: the PC's memory; `free`: what is left before anything is
    /// made (none: Windows does not say); `most`: how many stay.
    fn limit(self, total: u64, free: Option<Headroom>, most: usize) -> usize {
        let room = free.map_or(0, |free| (free.ram.saturating_sub(GAME).min(free.commit.saturating_sub(GAME_COMMIT)) / EACH) as usize);
        match self {
            How::Names => 0,
            // (The smallest kind of PC stays as it is: its few places are for what it draws with.)
            How::Auto if kept_with(total) == KEPT => 0,
            How::Auto => room.min(most.saturating_sub(ROOM)),
            How::Most(n) => room.min(n),
        }
    }
}

/// What this start does.
#[derive(Clone, Copy, Debug)]
pub(super) struct Preload {
    how: How,
    /// So many states are there at the end, if there are so many; 0: none but those by name.
    limit: usize,
    /// Explicit waits cover the requested batch. Automatic waits only cover the known working set.
    wait: bool,
    warm: bool,
    /// So many are made for their programs, once nobody waits for the start.
    pairs: usize,
}

impl Preload {
    /// By the environment, and the memory there is now. `most`: how many states stay.
    pub(super) fn asked(most: usize, cached: bool) -> Preload {
        let of = |name| std::env::var(name).ok();
        let how = How::of(of("LARP_PC_STARTUP_PRELOAD").as_deref(), of("LARP_PC_PRELOAD_ALL").as_deref(), of("LARP_PC_PRELOAD_LIMIT").as_deref());
        let (total, free) = (memory_here(), Headroom::now());
        let explicit = of("LARP_PC_PRELOAD_WAIT").map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"));
        let pairs = Self::pairs_of(of("LARP_PC_WARM_PAIRS").as_deref(), how, kept_with(total) != KEPT, cached);
        let plan = Preload { pairs, ..Self::plan(how, how.limit(total, free, most), cached, explicit) };
        let Self { limit, wait, warm, .. } = plan;
        let gib = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        let [ram, commit] = free.map_or([0.0; 2], |f| [gib(f.ram), gib(f.commit)]);
        tracing::info!(?how, limit, wait, warm, pairs, paced = paced(), "PC renderer: pipelines made while the game loads: {ram:.1} of {:.1} GiB of memory are free, {commit:.1} with the page file", gib(total));
        plan
    }

    fn plan(how: How, limit: usize, cached: bool, explicit: Option<bool>) -> Preload {
        let warm = cached && how == How::Auto && explicit.is_none();
        let wait = how != How::Names && explicit.unwrap_or(warm);
        // The two named lists are queued separately. Do not pad them with
        // speculative states while a player is waiting for a warm start.
        Preload { how, limit: if warm { 0 } else { limit }, wait, warm, pairs: 0 }
    }

    /// `asked`: `LARP_PC_WARM_PAIRS`, a number (0: none). `roomy`: this kind of PC has memory for them. `cached`: all is on disk; else each would be a
    /// compile of a second or two.
    fn pairs_of(asked: Option<&str>, how: How, roomy: bool, cached: bool) -> usize {
        let of = asked.and_then(|n| n.trim().parse().ok()).unwrap_or(if roomy { PAIRS } else { 0 });
        if cached && how == How::Auto { of } else { 0 }
    }

    /// How many states have to be able to stay for it.
    pub(super) fn stays(&self, most: usize) -> usize {
        self.pairs + if matches!(self.how, How::Most(_)) { most.max(self.limit) } else { most }
    }

    /// How many may be made by name, where `most` stay but for the pairs: with those there is room for new ones beside.
    pub(super) fn names(&self, most: usize) -> usize {
        if self.pairs > 0 { most } else { self.stays(most) * 3 / 4 }
    }

    pub(super) fn pairs(&self) -> usize {
        self.pairs
    }

    /// Has these made, chosen for their programs, while the game loads and beside play: one after the other then, on one thread, so that a draw's own
    /// never stands behind them. As long as there is memory for them and for the game.
    pub(super) fn pair_up(&self, programs: &Programs, named: &[Wanted], wanted: Vec<Wanted>) {
        // SAFETY: this thread's own priority.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        let (began, all, mut low) = (Instant::now(), wanted.len(), false);
        let rewarm = super::dlss_inputs::says("LARP_PC_REWARM_NAMED");
        let mut named = named.iter();
        let mut pairs = wanted.iter();
        let came = feed(
            all,
            |some| {
                let retry = rewarm && named.len() != 0 && programs.pipelines.can_rewarm();
                for _ in some {
                    let ((of, quad), why) = choice(&mut named, &mut pairs, retry, |(p, q)| programs.pipelines.evicted_named(p, *q));
                    drop(programs.pipelines.prepare_for(of, *quad, why));
                }
            },
            || {
                let plays = frames::world_drawn() && !tequila_input::on_loading_screen() && !tequila_input::paused();
                let own = super::filling::Memory::now().map_or(0, |m| m.own);
                let short = !has_room(Headroom::now(), own);
                if short && !std::mem::replace(&mut low, true) {
                    tracing::info!("PC renderer: pipelines are made for their programs only as memory allows: the game has {} MiB by now", own >> 20);
                }
                next(plays, short, true, false, programs.waiting() as usize, paced())
            },
        );
        let retried = came - (all - pairs.len());
        tracing::info!(rewarm, retried, "PC renderer: {came} of {all} background pipeline slots used after {:.0} s", began.elapsed().as_secs_f64());
    }

    /// How many are still to be made when `there` are asked for.
    pub(super) fn room(&self, there: usize) -> usize {
        self.limit.saturating_sub(there)
    }

    /// Asks for `wanted`, a batch after the other, for as long as it takes. Nobody plays meanwhile, or it waits (unless the player gave a number).
    pub(super) fn fill(&self, programs: &Programs, wanted: Vec<Wanted>) {
        // SAFETY: this thread's own priority.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        let (began, all) = (Instant::now(), wanted.len());
        let pace = paced();
        COMING.store(all as u64, Relaxed);
        let (mut low, mut played) = (false, false);
        let came = feed(
            wanted.len(),
            |some| {
                wanted[some.clone()].iter().for_each(|(of, quad)| drop(programs.pipelines.prepare(of, *quad)));
                COMING.store((all - some.end) as u64, Relaxed);
            },
            || {
                let plays = frames::world_drawn() && (pace || !tequila_input::on_loading_screen()) && !tequila_input::paused();
                if plays && !std::mem::replace(&mut played, true) {
                    tracing::info!("PC renderer: somebody plays: slowing pipeline preload");
                }
                let short = !Headroom::now().is_some_and(|free| free.ram >= LEAST.ram && free.commit >= LEAST.commit);
                if short && !std::mem::replace(&mut low, true) {
                    tracing::info!("PC renderer: too little memory is left for more pipelines made ahead");
                }
                next(plays, short, matches!(self.how, How::Most(_)), self.wait, programs.waiting() as usize, pace)
            },
        );
        if fades() {
            asked_for(&wanted[..came]);
        }
        COMING.store(0, Relaxed);
        tracing::info!("PC renderer: {came} of {all} pipelines nothing was drawn with yet are made ahead, after {:.1} s", began.elapsed().as_secs_f64());
    }

    /// Before the game begins: returns when all is made, or the player does not want to wait, or nothing gets on. `over`: nothing more is asked for.
    pub(super) fn wait(&self, programs: &Programs, over: &AtomicBool) {
        if !self.wait {
            return;
        }
        let shown = waiting::again();
        let (began, mut last, mut moved) = (Instant::now(), 0, Instant::now());
        loop {
            let [made, _, waiting] = programs.pipelines_are();
            let left = waiting + COMING.load(Relaxed);
            if over.load(Relaxed) && waiting == 0 {
                break;
            }
            if self.warm && began.elapsed() >= WARM_BUDGET {
                tracing::info!(left, "PC renderer: finishing pipeline warm-up in the background");
                break;
            }
            if made != last {
                (last, moved) = (made, Instant::now());
            }
            if moved.elapsed() > STANDS {
                tracing::warn!("PC renderer: no pipeline was made for {} s: the game begins without the rest", STANDS.as_secs());
                break;
            }
            if shown {
                let rate = made as f64 / began.elapsed().as_secs_f64().max(0.001);
                waiting::at(made as f32 / (made + left).max(1) as f32, (made > 1000).then(|| Duration::from_secs_f64(left as f64 / rate.max(1.0))));
                match waiting::wish() {
                    Wish::Wait => {}
                    Wish::GoOn => break,
                    Wish::End => crate::system::gone(0),
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        waiting::begins();
        tracing::info!("PC renderer: the game waited {:.1} s for {} pipelines", began.elapsed().as_secs_f64(), programs.made());
    }
}

/// On low RAM, startup PSOs can disappear while pair warming is paused. choose() excluded
/// their pairs because they were ready then. When there is room again, give missing names
/// the first slots in the same budget. Walk the list at most once, in startup priority order.
fn choice<'a>(
    named: &mut std::slice::Iter<'a, Wanted>, pairs: &mut std::slice::Iter<'a, Wanted>, retry: bool, evicted: impl Fn(&Wanted) -> bool,
) -> (&'a Wanted, Why) {
    // Bound lookups per slot. A sparse miss must not walk the entire startup list
    // under thousands of consecutive acquisitions of the shared pipeline map.
    if retry && let Some(w) = named.by_ref().take(BATCH).find(|w| evicted(w)) {
        return (w, Why::Rewarmed);
    }
    (pairs.next().expect("one pair per background slot"), Why::Pair)
}

/// What comes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// So many more.
    Some(usize, Duration),
    /// It is looked at again after this time.
    Later(Duration),
    Never,
}

/// `short`: there is too little memory. `asked`: the player gave a number. `waits`: the start waits for it. `queued`: so many are not made yet.
fn next(plays: bool, short: bool, asked: bool, waits: bool, queued: usize, pace: bool) -> Next {
    // Recheck play and headroom between refills instead of blocking midway through a batch.
    let batch = if pace { BATCH / 2 } else { BATCH };
    match (short, plays) {
        // (Memory may be there again when the game has loaded; but nobody waits for that.)
        (true, _) if waits && !plays => Next::Never,
        (true, _) | (_, true) if short || !asked => Next::Later(LOOK_IN_PLAY),
        (_, true) if queued > 0 => Next::Later(PAUSE),
        (_, true) => Next::Some(1, PAUSE),
        _ if queued > batch => Next::Later(LOOK),
        _ => Next::Some(batch, Duration::ZERO),
    }
}

/// Asks for all of `n`, as `next` says. How many that were.
fn feed(n: usize, mut ask: impl FnMut(std::ops::Range<usize>), mut next: impl FnMut() -> Next) -> usize {
    let mut at = 0;
    while at < n {
        let pause = match next() {
            Next::Some(some, pause) => {
                let end = (at + some.max(1)).min(n);
                ask(at..end);
                at = end;
                pause
            }
            Next::Later(pause) => pause,
            Next::Never => break,
        };
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
    }
    at
}

/// The first `most` of `all` that are not among `named` (which were asked for), the likeliest first: compute pipelines, which the engine stands still
/// for one after the other; then what is made of programs something was drawn with, what has one of them, the forms of these with the quad mask, and the
/// rest. Before all of them, and besides, up to [`FADING`] of what play will ask for itself ([`used_first`]).
pub(super) fn likely(all: Vec<Pipeline>, named: Vec<Wanted>, most: usize) -> Vec<Wanted> {
    if fades() {
        asked_for(&named);
    }
    likely_by(all, named, most, used_first())
}

fn likely_by(all: Vec<Pipeline>, named: Vec<Wanted>, most: usize, used_first: bool) -> Vec<Wanted> {
    if most == 0 {
        return Vec::new();
    }
    let whole: HashSet<Name> = named.iter().filter(|(_, quad)| used_first && !quad).map(|(of, _)| name_of(of, false)).collect();
    let mut order = in_order(all, named);
    order.retain(|(kind, _)| *kind != 0);
    // (In the order of `named`: first those of what was drawn with last.)
    let of_named = |(kind, (of, _)): &mut (u8, Wanted)| used_first && *kind == 4 && whole.contains(&name_of(of, false));
    let mut first: Vec<Wanted> = order.extract_if(.., of_named).take(FADING.min(most)).map(|(_, of)| of).collect();
    order.sort_by_key(|(kind, (of, _))| match kind {
        _ if of.compute.is_some() => 0,
        4 => 3,
        3 => 4,
        kind => *kind,
    });
    order.truncate(most);
    first.extend(order.into_iter().map(|(_, of)| of));
    first
}

/// Whether play asks for the form that fades of all that is drawn whole ([`Programs`]): not on a PC of the smallest kind.
fn fades() -> bool {
    kept_with(memory_here()) != KEPT
}

/// Whether the start makes the forms that fade of what lists name, too. Play asks for them as soon as it draws the whole ones, and they are then made one
/// after the other behind the game, most in the first seconds of the world: what the start has of them does not go through Windows' file then.
/// `LARP_PC_PSO_USED_FIRST=0`: they are left to play, as before.
fn used_first() -> bool {
    super::dlss_inputs::says("LARP_PC_PSO_USED_FIRST") && fades()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn free(ram: u64, commit: u64) -> Option<Headroom> {
        Some(Headroom { ram: ram * GIB, commit: commit * GIB })
    }

    #[test]
    fn what_play_wants_goes_only_when_there_is_nowhere_left_to_put_it() {
        let of = |ram, commit| shortage(free(ram, commit).unwrap());
        assert_eq!([of(2, 90), of(8, 4)], [Short::No; 2]);
        // A PC with 32 GiB in a city: little of it is free, and the page file is as good as empty.
        assert_eq!([of(1, 90), of(1, 12)], [Short::Ram; 2]);
        assert_eq!([of(0, 90), of(1, 11), of(8, 3)], [Short::All; 3]);
    }

    #[test]
    fn automatic_wait_only_covers_a_known_warm_start() {
        let warm = Preload::plan(How::Auto, 6000, true, None);
        assert!(warm.warm && warm.wait);
        assert_eq!(warm.room(100), 0);
        let cold = Preload::plan(How::Auto, 6000, false, None);
        assert!(!cold.wait && !cold.warm);
        assert_eq!(cold.room(100), 5900);
        assert!(!Preload::plan(How::Auto, 6000, true, Some(false)).wait);
        assert!(!Preload::plan(How::Names, 0, true, Some(true)).wait);
        assert!(!Preload::plan(How::Most(0), 0, true, None).wait);
        let all = Preload::plan(How::Most(8000), 8000, true, Some(true));
        assert!(all.wait && !all.warm);
        assert_eq!(all.room(100), 7900);
    }

    #[test]
    fn the_environment_says_how_many() {
        assert_eq!(How::of(None, None, None), How::Auto);
        assert_eq!(How::of(Some("0"), Some("1"), Some("9000")), How::Names, "the way back counts before all else");
        assert_eq!(How::of(Some("1"), Some("1"), Some("9000")), How::Most(usize::MAX));
        assert_eq!([Some("9000"), Some(" all "), Some("auto"), Some("many")].map(|n| How::of(None, None, n)), [How::Most(9000), How::Most(usize::MAX), How::Auto, How::Auto]);
        assert_eq!(How::of(None, Some("0"), None), How::Auto);
    }

    #[test]
    fn there_is_always_memory_left_for_the_game() {
        // 16 GB: as before, and not even whoever asks for all of them runs out of it.
        assert_eq!(How::Auto.limit(16 * GIB, free(11, 20), 4096), 0);
        assert_eq!(How::Most(usize::MAX).limit(16 * GIB, free(11, 40), 4096), 0);
        // 32 GB with little free, with much, and without a page file.
        assert_eq!(How::Auto.limit(32 * GIB, free(15, 60), 8192), 2048);
        assert_eq!(How::Auto.limit(32 * GIB, free(24, 60), 8192), 8192 - ROOM);
        assert_eq!(How::Auto.limit(32 * GIB, free(24, 19), 8192), 2048);
        assert_eq!(How::Auto.limit(64 * GIB, free(44, 100), 16_384), 16_384 - ROOM);
        let all = How::Most(usize::MAX).limit(64 * GIB, free(44, 100), 16_384);
        assert_eq!(all, 30 * 2048);
        assert_eq!(How::Most(20_000).limit(64 * GIB, free(44, 100), 16_384), 20_000);
        assert_eq!([How::Names, How::Auto].map(|how| how.limit(64 * GIB, None, 16_384)), [0, 0]);
        // What was asked for stays; by itself nothing changes how many do.
        let of = |how, limit| Preload { how, limit, wait: false, warm: false, pairs: 0 };
        assert_eq!((of(How::Most(usize::MAX), all).stays(16_384), of(How::Auto, 8000).stays(16_384)), (all, 16_384));
        assert_eq!([of(How::Auto, 8000).room(5000), of(How::Auto, 4000).room(5000)], [3000, 0]);
    }

    #[test]
    fn only_the_startup_producer_waits_for_a_batch_to_drain() {
        use std::cell::Cell;
        let check = || {
            let left = Cell::new(BATCH);
            pace_startup(|| {
                let n = left.get();
                left.set(n.saturating_sub(BATCH / 4));
                n as u64
            });
            left.get()
        };
        assert_eq!(check(), BATCH * 3 / 4);
        assert_eq!(std::thread::Builder::new().name("pc-ahead".into()).spawn(check).unwrap().join().unwrap(), BATCH / 4);
    }

    #[test]
    fn pairs_come_beside_what_has_a_name_and_only_where_there_is_room() {
        let of = |asked, how, roomy, cached| Preload::pairs_of(asked, how, roomy, cached);
        assert_eq!([(true, true), (true, false), (false, true)].map(|(roomy, cached)| of(None, How::Auto, roomy, cached)), [PAIRS, 0, 0]);
        assert_eq!([Some("0"), Some(" 700 "), Some("some")].map(|n| of(n, How::Auto, true, true)), [0, 700, PAIRS]);
        assert_eq!([of(Some("9"), How::Names, true, true), of(None, How::Most(5), true, true), of(Some("9"), How::Auto, false, true)], [0, 0, 9]);
        let plan = Preload::plan(How::Auto, 6000, true, None);
        assert_eq!((plan.stays(8192), plan.names(8192)), (8192, 6144), "as before");
        let plan = Preload { pairs: 1000, ..plan };
        assert_eq!((plan.stays(8192), plan.names(8192)), (9192, 8192));
        // The game's own memory is counted before it has it, and not twice.
        let room = |ram, commit, own| has_room(free(ram, commit), own * GIB);
        assert_eq!([room(13, 60, 0), room(12, 60, 0), room(12, 60, 1), room(3, 60, 11), room(2, 60, 11), room(9, 5, 11)], [true, false, true, true, false, false]);
        assert!(!has_room(None, 11 * GIB));
    }

    #[test]
    fn nothing_goes_on_in_play_unless_somebody_wants_it() {
        for pace in [false, true] {
            assert_eq!(next(true, false, false, false, 0, pace), Next::Later(LOOK_IN_PLAY));
            assert_eq!([0, 3].map(|queued| next(true, false, true, false, queued, pace)), [Next::Some(1, PAUSE), Next::Later(PAUSE)]);
            let batch = if pace { BATCH / 2 } else { BATCH };
            let more = Next::Some(batch, Duration::ZERO);
            assert_eq!([0, batch, batch + 1].map(|queued| next(false, false, false, false, queued, pace)), [more, more, Next::Later(LOOK)]);
            // Too little memory: later, but nobody waits for it.
            for (plays, asked) in [(false, false), (false, true), (true, false), (true, true)] {
                assert_eq!(next(plays, true, asked, false, 0, pace), Next::Later(LOOK_IN_PLAY));
            }
            assert_eq!(next(false, true, true, true, 0, pace), Next::Never);
        }
    }

    #[test]
    fn each_is_asked_for_once_and_in_order() {
        let mut says = [Next::Some(4, Duration::ZERO), Next::Later(Duration::ZERO), Next::Some(1, Duration::ZERO)].into_iter().cycle();
        let mut asked = Vec::new();
        assert_eq!(feed(23, |some| asked.extend(some), || says.next().unwrap()), 23);
        assert_eq!(asked, (0..23).collect::<Vec<_>>());
        let mut says = [Next::Some(4, Duration::ZERO), Next::Never].into_iter();
        assert_eq!(feed(23, |_| {}, || says.next().unwrap()), 4);
        assert_eq!(feed(0, |_| panic!("nothing"), || panic!("nothing")), 0);
    }

    #[test]
    fn evicted_names_use_the_existing_pair_budget_only_after_memory_returns() {
        let named = [1, 2, 3, 4].map(|n| (Pipeline::compute(n, 0), false));
        let pairs = [5, 6, 7, 8].map(|n| (Pipeline::compute(n, 0), false));
        let run = |rewarm| {
            let (mut names, mut other) = (named.iter(), pairs.iter());
            let mut asked = Vec::new();
            let mut plans = [Next::Some(1, Duration::ZERO), Next::Later(Duration::ZERO), Next::Some(3, Duration::ZERO)].into_iter();
            feed(pairs.len(), |some| {
                // The first batch still has every named state. Two were evicted while paused.
                let retry = rewarm && some.start != 0;
                for _ in some {
                    let ((of, _), why) = choice(&mut names, &mut other, retry, |(p, _)| matches!(p.compute, Some(2 | 4)));
                    asked.push((of.compute.unwrap(), why));
                }
            }, || plans.next().unwrap());
            asked
        };
        assert_eq!(run(false), [5, 6, 7, 8].map(|n| (n, Why::Pair)));
        assert_eq!(run(true), [(5, Why::Pair), (2, Why::Rewarmed), (4, Why::Rewarmed), (6, Why::Pair)]);
    }

    #[test]
    fn compute_pipelines_come_first_then_what_is_near() {
        let draws = |vertex, pixel| Pipeline { vertex: Some(vertex), pixel: Some(pixel), compute: None, graphics: Some(super::super::created::plain()), ..Pipeline::compute(0, 0) };
        let all = vec![draws(8, 9), draws(1, 9), draws(1, 4), draws(3, 2), draws(1, 2), Pipeline::compute(7, 0), Pipeline::compute(6, 0)];
        let named = vec![(draws(1, 2), false), (draws(3, 4), false), (Pipeline::compute(6, 0), false)];
        let said = |most| likely(all.clone(), named.clone(), most).iter().map(|(p, _)| (p.compute.or(p.vertex).unwrap(), p.pixel.unwrap_or(0))).collect::<Vec<_>>();
        assert_eq!(said(9), [(7, 0), (1, 4), (3, 2), (1, 9), (8, 9)]);
        assert_eq!(said(2), [(7, 0), (1, 4)]);
        assert!(said(0).is_empty());
    }

    #[test]
    fn what_the_start_asked_for_is_not_new_and_nothing_is_twice() {
        // (The other tests write names down here as well: these are of programs of their own.)
        let of = |hash| (Pipeline::compute(hash, 0), false);
        let new = |hash| is_new(name_of(&of(hash).0, false));
        asked_for(&[of(0x7e57_0001), of(0x7e57_0002)]);
        assert!(knows());
        assert_eq!([0x7e57_0001, 0x7e57_0002, 0x7e57_0003, 0x7e57_0003].map(new), [false, false, true, false]);
        asked_for(&[of(0x7e57_0004)]);
        assert!(!new(0x7e57_0004) && !new(0x7e57_0003));
    }

    #[test]
    fn what_play_will_ask_for_comes_first_and_takes_no_place_of_others() {
        let draws = |vertex, pixel| Pipeline { vertex: Some(vertex), pixel: Some(pixel), compute: None, graphics: Some(super::super::created::plain()), ..Pipeline::compute(0, 0) };
        let all = vec![draws(8, 9), draws(1, 4), Pipeline::compute(7, 0)];
        // One faded, so all of its kind may. Of (3, 4) a list has the whole form alone; of (1, 2) nobody drew that.
        let named = vec![(draws(1, 2), true), (draws(3, 4), false), (Pipeline::compute(6, 0), false)];
        let said = |most, used| likely_by(all.clone(), named.clone(), most, used).iter().map(|(p, quad)| (p.compute.or(p.vertex).unwrap(), *quad)).collect::<Vec<_>>();
        let before = [(7, false), (1, false), (3, true), (1, true), (8, true), (8, false)];
        assert_eq!(said(9, false), before);
        assert_eq!(said(9, true), [(3, true), (7, false), (1, false), (1, true), (8, true), (8, false)]);
        for most in 1..3 {
            assert_eq!(said(most, false), before[..most]);
            assert_eq!(said(most, true), [&[(3, true)], &before[..most]].concat(), "nothing else goes for it");
        }
        assert!(said(0, true).is_empty());
        // Not without end, and what is too much stands where it stood.
        let named: Vec<Wanted> = std::iter::once((draws(1, 2), true)).chain((0..FADING as u64 + 5).map(|n| (draws(100 + n, 2), false))).collect();
        let said = likely_by(Vec::new(), named, 4 * FADING, true);
        assert_eq!(said.iter().map(|(p, quad)| (p.vertex.unwrap(), *quad)).collect::<Vec<_>>(), (0..FADING as u64 + 5).map(|n| (100 + n, true)).collect::<Vec<_>>());
        let few = likely_by(Vec::new(), (0..9).map(|n| (draws(n, 2), n == 8)).collect(), 3, true);
        assert_eq!(few.len(), 6, "no more besides than there is room for");
    }
}
