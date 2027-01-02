//! A trial by leaving work out (the step `without` of a scene, `docs/scenes/test-spot.txt`): what a frame and the bus are like when some of the engine's
//! programs do not run. The card does many things beside each other, so the time a pass is seen to take is not what the frame would win without it;
//! this says that. The picture is wrong meanwhile. Nothing of it costs anything unless a scene asked for it.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{PoisonError, RwLock};

/// What does not run.
#[derive(Debug, Default, PartialEq, Eq)]
struct What {
    /// Programs by the engine's numbers, of dispatches and of a draw's vertices or pixels.
    programs: Vec<u64>,
    /// Draws into so many pictures besides depth ("draws0": into depth alone).
    targets: Vec<usize>,
    /// All draws; all dispatches.
    all: [bool; 2],
    /// Draws into so many pictures besides depth fill one pixel: what is left of their time is that of their vertices.
    corners: Vec<usize>,
    /// Bytes the engine has copied.
    copies: bool,
    /// Ray structures are not brought up to date (new ones are still built: a list may name them).
    refits: bool,
    /// Ray Reconstruction is not told where the picture of now counts.
    mask: bool,
    /// What grows or shrinks is made no crisper than the rest.
    crisper: bool,
    /// Programs that read none of the tables' words are taken to read all they name again (`LARP_PC_TABLES_READ=0`).
    tables: bool,
    /// A list that meets a part of a frame's end waits for the whole of it again (`LARP_PC_OVERLAP_PARTS=0`).
    parts: bool,
    /// Nobody waits for the small picture of the frame before: who lights what rays hit gets the one before that (`LARP_PC_OVERLAP_QUIET=all`).
    quiet: bool,
    /// Pictures are shown when they are made (`LARP_PC_EVEN_SHOWS=0`).
    even: bool,
}

static ON: AtomicBool = AtomicBool::new(false);
static WHAT: RwLock<What> = RwLock::new(What { programs: Vec::new(), targets: Vec::new(), all: [false; 2], corners: Vec::new(), copies: false, refits: false, mask: false, crisper: false, tables: false, parts: false, quiet: false, even: false });

/// This only fills memory with noughts, lists the card counts up among it: without it they would grow for ever.
const CLEARS: u64 = 0x91b1_0a73_e48b_2192;

fn read(words: &[&str]) -> Result<What, String> {
    let mut what = What::default();
    for word in words {
        if let Some(n) = word.strip_prefix("draws").and_then(|n| n.parse().ok()) {
            what.targets.push(n);
        } else if *word == "draws" {
            what.all[0] = true;
        } else if *word == "dispatches" {
            what.all[1] = true;
        } else if *word == "copies" {
            what.copies = true;
        } else if let Some(n) = word.strip_prefix("corner").and_then(|n| n.parse().ok()) {
            what.corners.push(n);
        } else if *word == "refits" {
            what.refits = true;
        } else if *word == "mask" {
            what.mask = true;
        } else if *word == "crisper" {
            what.crisper = true;
        } else if *word == "tables" {
            what.tables = true;
        } else if *word == "parts" {
            what.parts = true;
        } else if *word == "quiet" {
            what.quiet = true;
        } else if *word == "even" {
            what.even = true;
        } else if let Some(hash) = (word.len() == 16).then(|| u64::from_str_radix(word, 16).ok()).flatten() {
            what.programs.push(hash);
        } else if *word != "nothing" {
            return Err(format!("`{word}` cannot be left out: a program's sixteen digits, draws, draws0 to draws8, corner0 to corner8, dispatches, copies, refits, mask, crisper, tables, parts, quiet, even or nothing"));
        }
    }
    Ok(what)
}

/// Whether the words can be understood.
pub(crate) fn understood(words: &[&str]) -> Result<(), String> {
    read(words).map(drop)
}

/// From now on these do not run, and what was left out before does again.
pub(crate) fn leave_out(words: &[&str]) {
    let Ok(what) = read(words) else { return };
    ON.store(what != What::default(), Relaxed);
    *WHAT.write().unwrap_or_else(PoisonError::into_inner) = what;
}

fn asks(of: impl FnOnce(&What) -> bool) -> bool {
    ON.load(Relaxed) && of(&WHAT.read().unwrap_or_else(PoisonError::into_inner))
}

/// A dispatch or a draw with these programs does not run.
pub(super) fn programs(hashes: [Option<u64>; 3]) -> bool {
    asks(|w| hashes.iter().flatten().any(|h| w.programs.contains(h)))
}

/// No dispatch runs, but for what only clears.
pub(super) fn dispatches(hashes: [Option<u64>; 3]) -> bool {
    asks(|w| w.all[1] && hashes[0] != Some(CLEARS))
}

/// The engine's copies of bytes are not made.
pub(super) fn copies() -> bool {
    asks(|w| w.copies)
}

/// A draw into so many pictures besides depth does not run.
pub(super) fn draws(targets: impl FnOnce() -> usize) -> bool {
    asks(|w| w.all[0] || !w.targets.is_empty() && w.targets.contains(&targets()))
}

/// A draw into so many pictures besides depth fills one pixel at most.
pub(super) fn corner(targets: impl FnOnce() -> usize) -> bool {
    asks(|w| !w.corners.is_empty() && w.corners.contains(&targets()))
}

/// Ray structures are not brought up to date.
pub(super) fn refits() -> bool {
    asks(|w| w.refits)
}

/// Ray Reconstruction is not told where the picture of now counts.
pub(super) fn mask() -> bool {
    asks(|w| w.mask)
}

/// What grows or shrinks from picture to picture is as crisp as the rest ([`super::sharpen`]).
pub(super) fn crisper() -> bool {
    asks(|w| w.crisper)
}

/// What a program reads of the tables' words is not looked at.
#[inline]
pub(super) fn tables() -> bool {
    asks(|w| w.tables)
}

/// Waits are for the whole end of a frame.
#[inline]
pub(super) fn parts() -> bool {
    asks(|w| w.parts)
}

/// Nobody waits for the small picture of the frame before.
#[inline]
pub(super) fn quiet() -> bool {
    asks(|w| w.quiet)
}

/// Pictures are shown when they are made.
pub(super) fn even() -> bool {
    asks(|w| w.even)
}

#[test]
fn what_is_left_out_is_read_word_by_word() {
    assert_eq!(read(&["nothing"]), Ok(What::default()));
    let what = read(&["91b10a73e48b2192", "draws0", "draws6", "refits"]).unwrap();
    assert_eq!(what, What { programs: vec![0x91b1_0a73_e48b_2192], targets: vec![0, 6], refits: true, ..What::default() });
    assert_eq!(read(&["draws", "dispatches", "corner6", "copies"]), Ok(What { all: [true; 2], corners: vec![6], copies: true, ..What::default() }));
    assert_eq!(read(&["tables", "parts", "quiet", "even"]), Ok(What { tables: true, parts: true, quiet: true, even: true, ..What::default() }));
    for wrong in ["91b10a73", "corner", "trees", "zzzzzzzzzzzzzzzz"] {
        assert!(understood(&[wrong]).is_err(), "{wrong}");
    }
}
