//! `LARP_PC_BUS_READS=1`: which programs read memory that lies beside the card, over the bus, and how much of it they are shown.
//!
//! The title's own memory is shown to the card in place where both use it ([`super::space::Space::show`]). That is meant for small things; what is
//! large there costs the card time that no pass of its owns up to. So each place such bytes are named to a list is counted here by program and by
//! block of the title's memory. A program need not read all it is shown: the figures are the most it can be. Nothing of it is done without the switch.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};

/// Bytes the card sees at its address `va`, which are the title's at `from`.
struct Block {
    va: u64,
    len: u64,
    from: u64,
}

#[derive(Default)]
struct Seen {
    named: u64,
    /// Those of whom nobody said how long they are.
    unsaid: u64,
    /// In this frame, so that what many draws are shown counts once.
    now: HashSet<(u64, u64)>,
    bytes: u64,
    most: u64,
    at: u64,
}

static BLOCKS: RwLock<Vec<Block>> = RwLock::new(Vec::new());
static SEEN: Mutex<Option<HashMap<(u64, bool), Seen>>> = Mutex::new(None);
static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ANY: AtomicBool = AtomicBool::new(false);

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_BUS_READS").is_ok_and(|v| super::rays::enabled(&v)))
}

/// The card sees memory beside it at `va` from now on.
pub(super) fn shows(va: u64, len: u64, from: u64) {
    if on() {
        BLOCKS.write().unwrap_or_else(PoisonError::into_inner).push(Block { va, len, from });
        ANY.store(true, Relaxed);
    }
}

/// A program (nought: a copy) is shown bytes at one of the card's addresses.
pub(super) fn named(program: u64, va: u64, len: u64, written: bool) {
    if !on() || !ANY.load(Relaxed) || va == 0 {
        return;
    }
    let from = BLOCKS.read().unwrap_or_else(PoisonError::into_inner).iter().find(|b| va.wrapping_sub(b.va) < b.len).map(|b| b.from + (va - b.va));
    let Some(from) = from else { return };
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let s = seen.get_or_insert_with(HashMap::new).entry((program, written)).or_default();
    s.named += 1;
    if len == super::overlap::UNSAID {
        s.unsaid += 1;
    } else if s.now.insert((from, len)) {
        s.bytes += len;
        if len > s.most {
            (s.most, s.at) = (len, from);
        }
    }
}

pub(super) fn frame() {
    if on() {
        FRAMES.fetch_add(1, Relaxed);
        if let Some(seen) = SEEN.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            seen.values_mut().for_each(|s| s.now.clear());
        }
    }
}

/// What was seen since the last line, by program, the largest first.
pub(super) fn line() -> Option<String> {
    if !on() {
        return None;
    }
    let frames = FRAMES.swap(0, Relaxed).max(1);
    let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner).take()?;
    let mut all: Vec<_> = seen.into_iter().collect();
    all.sort_unstable_by_key(|(_, s)| std::cmp::Reverse((s.bytes, s.named)));
    let whole: u64 = all.iter().map(|(_, s)| s.bytes).sum();
    let per = |n: u64| n as f64 / frames as f64;
    let mut text = format!("PC renderer: over the bus, a frame of {frames}: {:.0} KiB shown in {} programs;", per(whole) / 1024.0, all.len());
    for ((program, written), s) in all.iter().take(48) {
        use std::fmt::Write as _;
        let _ = write!(
            text,
            " {program:016x}{} {:.0} KiB {:.1} times ({:.1} unsaid, the largest {} at {:#x});",
            if *written { " writes" } else { "" },
            per(s.bytes) / 1024.0,
            per(s.named),
            per(s.unsaid),
            s.most,
            s.at
        );
    }
    Some(text)
}
