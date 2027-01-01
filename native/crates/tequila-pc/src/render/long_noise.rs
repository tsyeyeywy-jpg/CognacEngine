// SPDX-License-Identifier: GPL-3.0-or-later
// From LarpSandwich Native 0.2.0 by MochaMishu (hustler-pc/src/render/long_noise.rs, GPL-3.0-or-later). Brought to SHI8 on 2026-12-28.
//! The number the engine's noise goes by runs on to 64 pictures.
//!
//! Whatever the engine thins out by dots goes by one noise, worked out in every program (4,700 in the pack) from the pixel and a number of the picture: leaves' edges, the fade
//! between two models, strands of hair, which side of a rock's texture, which part of a lamp a shadow is asked for. The programs take the number up to 64 (`& 63`), some up
//! to 16 or 32; but the engine counts to eight and begins again, for its own smoothing over time looks at eight places in a pixel. That smoothing does not run here. DLSS has
//! 32 places, four times eight: so in each place it always meets the same dots, and they stay in the picture. Worked out for an even surface and a picture that stands
//! still, what is left of the dots after 64 pictures is 0.07 with eight numbers and 0.02 with 64 (`they_leave_fewer_dots`).
//!
//! And without DLSS, where the engine's own smoothing does run, 64 are right as well: its eight places meet the same eight dots just so. Reckoned for a smoothing that takes a tenth of each new
//! picture, drawn at two thirds: a picture is uneven by 0.06 and not by 0.14, and changes from one to the next by as little (`the_engines_own_smoothing_leaves_fewer_dots_too`).
//!
//! Here the number goes on: its lowest three bits stay the engine's, for some programs do every second pixel in turn, or every fourth, and others of the engine's
//! numbers say the same place. It stands in the 2,048 bytes of the frame's numbers, and is changed where the engine has written those and hands them over
//! ([`super::buffers::Buffers::unlocked`]): nothing for the card to do. The block is known by its words, which say the number in three ways; one that says
//! something else is left alone. `SHI8_LONG_NOISE=0`: eight, as the engine has it; and see [`wanted`].
//!
//! Without Ray Reconstruction the engine's own filters for rays, shadows and light, which are all programs that compute, are to go on with eight. What
//! is thinned out by dots is drawn, though, and only DLSS smooths that. So a second block with another number lies beside the engine's, and is what
//! programs that draw are given in its place ([`for_drawing`]). Its number does not count through to 64: that takes the dots away but has the edges
//! shiver, as an eye sees some four pictures at once. Reckoned with the engine's noise for a seam thinned out by 0.35 and 0.6 (what stays of the dots,
//! and how an average of four pictures shivers): eight numbers in DLSS's eight places 0.091 and 0.010, 64 in 17 places 0.021 and 0.037; the four
//! rounds of [`ROUNDS`] in 16 places 0.030 and 0.021, the best of all orders of up to four rounds. `LARP_NOISE_DRAWN=0`: they are given the engine's.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::views::Mapped;

/// Bytes of the frame's numbers, and where the five words are.
pub(super) const BLOCK: u64 = 0x800;
pub(super) const AT: usize = 0x5f0;
pub(super) type Words = [u32; 5];

/// The engine's count, and ours.
const SHORT: u32 = 8;
const LONG: u32 = 64;

/// Which eights of the 64 the programs that draw go through without Ray Reconstruction, and in which order.
const ROUNDS: [u32; 4] = [0, 3, 4, 7];

/// The number, if the words behind it are it once more: as a place among 4x2 (its bits by turns), and among 3x3.
fn number([n, x, y, third, row]: Words) -> Option<u32> {
    (n < SHORT && x == (n & 1 | n >> 1 & 2) && y == (n >> 1 & 1) && third == n % 3 && row == n / 3).then_some(n)
}

#[derive(Default)]
struct Count {
    /// The blocks that are known (the engine has two and takes them by turns). Nought says nothing, for any block of noughts reads so.
    known: Vec<usize>,
    last: u32,
    rounds: u32,
    said: bool,
}

impl Count {
    /// What is to stand there instead, if all are to have 64.
    fn next(&mut self, object: usize, words: Words) -> Option<u32> {
        let n = number(words)?;
        if !self.known.contains(&object) {
            if n == 0 || self.known.len() >= 8 {
                return None;
            }
            self.known.push(object);
        }
        // (The same number again is the same picture.)
        if n < self.last {
            self.rounds = (self.rounds + 1) % (LONG / SHORT);
        }
        self.last = n;
        Some(n + SHORT * self.rounds)
    }
}

static COUNT: Mutex<Count> = Mutex::new(Count { known: Vec::new(), last: 0, rounds: 0, said: false });

/// SHI8: only while Ray Reconstruction makes the picture. The engine's own filters for rays, shadows and light go on otherwise, each made for eight
/// numbers that come again, and with Super Resolution alone the owner of an 8 GB card found the picture worse than in 1.4.
/// `SHI8_LONG_NOISE=1`: always.
fn wanted() -> bool {
    static SAID: OnceLock<Option<bool>> = OnceLock::new();
    chosen(*SAID.get_or_init(|| said(std::env::var("SHI8_LONG_NOISE").ok().as_deref())), super::rr::on)
}

fn said(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" => Some(false),
        "1" | "on" | "true" => Some(true),
        _ => None,
    }
}

fn chosen(said: Option<bool>, by_model: impl FnOnce() -> bool) -> bool {
    said.unwrap_or_else(by_model)
}

/// The numbers for the block itself, if it is to have another, and for the one beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Numbers {
    pub(super) all: Option<u32>,
    pub(super) drawn: u32,
}

fn numbers(n: u32, all: bool) -> Numbers {
    let (low, round) = (n % SHORT, n / SHORT);
    if all { Numbers { all: Some(n), drawn: n } } else { Numbers { all: None, drawn: low + SHORT * ROUNDS[round as usize % ROUNDS.len()] } }
}

/// The engine has written `object`, a block of [`BLOCK`] bytes, whose words these are: the numbers that go there, if it is the frame's.
pub(super) fn instead(object: usize, words: Words) -> Option<Numbers> {
    let rays = wanted();
    let all = rays && !only_drawn();
    if !all && !for_drawn() {
        return None;
    }
    let mut count = COUNT.lock().unwrap_or_else(PoisonError::into_inner);
    let n = count.next(object, words)?;
    if all && n >= SHORT && !std::mem::replace(&mut count.said, true) {
        tracing::info!("PC renderer: the engine's noise counts {LONG} pictures, not {SHORT}");
    }
    // (With Ray Reconstruction there are 32 places: 32 numbers would come round together with them.)
    Some(if rays && !all { Numbers { all: None, drawn: n } } else { numbers(n, all) })
}

/// `LARP_RR_NOISE=drawn`: with Ray Reconstruction too only programs that draw get the long noise, and what looks into the light the engine's own.
fn only_drawn() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_RR_NOISE").is_ok_and(|v| v.trim() == "drawn"))
}

/// `LARP_NOISE_DRAWN=0`: programs that draw are given the engine's own block.
fn for_drawn() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let not = std::env::var("LARP_NOISE_DRAWN").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
        !not && said(std::env::var("SHI8_LONG_NOISE").ok().as_deref()) != Some(false)
    })
}

/// So many blocks of the engine's have one beside them. (It has two. Each place on the card counts by itself: a block is written anew only when the
/// card is through with the frame that read it, and so is the one beside it.)
const BESIDE: usize = 8;

/// Where the engine's blocks are on the card, in the order of ours (0: none, or that one is not to be used).
static PLACES: [AtomicU64; BESIDE] = [const { AtomicU64::new(0) }; BESIDE];
static COUNTED: AtomicU32 = AtomicU32::new(0);
/// Our blocks, one behind the other.
static OURS: OnceLock<Option<Mapped>> = OnceLock::new();

fn ours() -> Option<&'static Mapped> {
    let made = || {
        let card = super::card::get()?;
        Mapped::new(&card.device, BLOCK * BESIDE as u64)
            .inspect_err(|why| tracing::warn!("PC renderer: no room for a second block of the frame's numbers: {why}"))
            .ok()
    };
    OURS.get_or_init(made).as_ref()
}

/// The block at `va` on the card was written, all of it, and these are its bytes: the one beside it gets them too, with the number for what is drawn.
///
/// # Safety
/// [`BLOCK`] bytes at `from` can be read.
pub(super) unsafe fn written(va: u64, from: usize, number: u32) {
    // (A root view of constants begins on a multiple of 256 bytes; of one that does not a copy is bound, whose place says nothing.)
    if va == 0 || va % 256 != 0 {
        return;
    }
    let known = PLACES.iter().position(|p| p.load(Relaxed) == va);
    let which = known.unwrap_or_else(|| COUNTED.fetch_add(1, Relaxed) as usize);
    if which >= BESIDE {
        // More of them than there is room for: none is to be left with what an older frame wrote.
        COUNTED.store(BESIDE as u32, Relaxed);
        return;
    }
    let Some(ours) = ours() else { return };
    let mut all = [0u32; BLOCK as usize / 4];
    // SAFETY: the caller's; the mapping has room for each of ours, and no frame the card still works on reads this one (see [`BESIDE`]).
    unsafe {
        std::ptr::copy_nonoverlapping(from as *const u8, all.as_mut_ptr().cast(), BLOCK as usize);
        all[AT / 4] = number;
        std::ptr::copy_nonoverlapping(all.as_ptr().cast::<u8>(), (ours.cpu + which * BLOCK as usize) as *mut u8, BLOCK as usize);
    }
    PLACES[which].store(va, Release);
}

/// The block at `va` was written in part, or with something else: until it is the frame's again nobody is given the one beside it.
pub(super) fn in_part(va: u64) {
    if va != 0 && let Some(p) = PLACES.iter().find(|p| p.load(Relaxed) == va) {
        p.store(0, Release);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!("PC renderer: the frame's numbers were written in part; what is drawn gets the engine's own block then");
        }
    }
}

/// What a program that draws is given in place of constants at `va`.
#[inline]
pub(super) fn for_drawing(va: u64) -> u64 {
    if va == 0 || COUNTED.load(Relaxed) == 0 {
        return va;
    }
    let Some(which) = PLACES.iter().position(|p| p.load(Acquire) == va) else { return va };
    if !super::sides::before("noise") && for_drawn() && let Some(Some(ours)) = OURS.get() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.load(Relaxed) && !SAID.swap(true, Relaxed) {
            tracing::info!("PC renderer: what is drawn has a noise of its own, {} numbers long; what is computed keeps the engine's", SHORT as usize * ROUNDS.len());
        }
        return ours.va + which as u64 * BLOCK;
    }
    va
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: u32) -> Words {
        [n, n & 1 | n >> 1 & 2, n >> 1 & 1, n % 3, n / 3]
    }

    #[test]
    fn what_is_drawn_goes_through_four_rounds_and_keeps_the_lowest_bits() {
        let all: Vec<u32> = (0..64).map(|n| numbers(n, false).drawn).collect();
        assert!((0..64).all(|n| all[n as usize] % 8 == n % 8 && all[n as usize] < LONG && numbers(n, false).all.is_none()));
        assert_eq!(all[..32], all[32..]);
        assert_eq!(all.iter().step_by(8).copied().collect::<Vec<_>>(), [0, 24, 32, 56, 0, 24, 32, 56]);
        assert_eq!(numbers(41, true), Numbers { all: Some(41), drawn: 41 });
    }

    /// The five words as five frames had them.
    #[test]
    fn the_engines_words_say_one_number() {
        for (seen, n) in [([5, 3, 0, 2, 1], 5), ([2, 0, 1, 2, 0], 2), ([4, 2, 0, 1, 1], 4), ([7, 3, 1, 1, 2], 7), ([0; 5], 0)] {
            assert_eq!((number(seen), words(n)), (Some(n), seen));
        }
        assert!([[8, 2, 0, 2, 2], [5, 3, 0, 2, 2], [0x3f80_0000, 0, 0, 0, 0], [1, 0, 0, 0, 0]].into_iter().all(|w| number(w).is_none()));
    }

    #[test]
    fn it_goes_by_the_model_unless_somebody_says_otherwise() {
        assert_eq!([None, Some("x"), Some(" Off "), Some("1")].map(said), [None, None, Some(false), Some(true)]);
        assert!(chosen(None, || true) && !chosen(None, || false) && !chosen(Some(false), || true) && chosen(Some(true), || false));
    }

    #[test]
    fn it_goes_on_to_64_and_keeps_the_lowest_bits() {
        let mut c = Count::default();
        // Noughts are nobody's until the block has said more; what is no such block stays out.
        assert_eq!((c.next(1, words(0)), c.next(1, [9; 5])), (None, None));
        let said: Vec<u32> = (1..200u32).filter_map(|i| c.next(1 + (i & 1) as usize, words(i % 8))).collect();
        let from = said.iter().position(|&n| n == 0).unwrap();
        assert!(said[from..].iter().enumerate().all(|(i, &n)| n == i as u32 % LONG), "{said:?}");
        // The same picture's block, written again.
        let (n, now) = (c.last, c.rounds);
        assert_eq!((c.next(1, words(n)), c.rounds), (Some(n + 8 * now), now));
    }

    /// A place in a drawn pixel, from its middle.
    fn halton(mut i: u32, base: u32) -> f64 {
        let (mut part, mut sum) = (1.0f64, 0.0);
        while i > 0 {
            part /= f64::from(base);
            sum += part * f64::from(i % base);
            i /= base;
        }
        sum - 0.5
    }

    /// The engine's noise in a drawn pixel.
    fn noise(x: f64, y: f64, n: u32) -> f64 {
        let n = 5.588238 * f64::from((n + 9) & 63);
        (52.98292 * (0.06711056 * (x + 0.5 + n) + 0.00583715 * (y + 0.5 + n)).fract()).fract()
    }

    /// How far numbers are from their mean.
    fn spread(all: &[f64]) -> f64 {
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        (all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / all.len() as f64).sqrt()
    }

    /// An even surface thinned out by the engine's noise, drawn two thirds as large as it is shown, in the 32 places of DLSS: how uneven what stands after 64 pictures is.
    #[test]
    fn they_leave_fewer_dots() {
        let uneven = |count: u32, covered: f64| {
            let shown: Vec<f64> = (0..24 * 24)
                .map(|i| {
                    let at = [f64::from(8 + i % 24) + 0.5, f64::from(8 + i / 24) + 0.5];
                    let (mut sum, mut all) = (0.0, 0.0);
                    for frame in 0..64 {
                        let place = [halton(frame % 32 + 1, 2), halton(frame % 32 + 1, 3)];
                        for d in 0..9 {
                            let p = [0, 1].map(|k| (at[k] / 1.5).floor() + f64::from([d % 3, d / 3][k]) - 1.0);
                            let far: f64 = [0, 1].map(|k| ((p[k] + 0.5 + place[k]) * 1.5 - at[k]).powi(2)).iter().sum();
                            let weight = (-far / (2.0 * 0.47 * 0.47)).exp();
                            sum += weight * f64::from(u8::from(noise(p[0], p[1], frame % count) <= covered));
                            all += weight;
                        }
                    }
                    sum / all
                })
                .collect();
            spread(&shown)
        };
        for covered in [0.15, 0.3, 0.5, 0.7] {
            let (short, long) = (uneven(SHORT, covered), uneven(LONG, covered));
            println!("{covered}: {short:.3} with eight, {long:.3} with 64");
            assert!(long < 0.6 * short, "{covered}: {short} {long}");
        }
    }

    /// The same without DLSS: the engine's own smoothing has eight places, and mixes a part of each new picture into what stands, the more the nearer a drawn pixel is. How uneven a picture is, and how
    /// much it changes from one to the next. (That part is not known; a twentieth to a fifth is usual.)
    #[test]
    fn the_engines_own_smoothing_leaves_fewer_dots_too() {
        let of = |count: u32, covered: f64, part: f64, scale: f64| {
            const WIDE: usize = 24;
            let (mut stands, mut uneven, mut steps) = (vec![covered; WIDE * WIDE], 0.0, 0.0);
            for frame in 0..192u32 {
                let place = [halton(frame % 8 + 1, 2), halton(frame % 8 + 1, 3)];
                let mut step = 0.0;
                for (i, stands) in stands.iter_mut().enumerate() {
                    let at = [(8 + i % WIDE) as f64 + 0.5, (8 + i / WIDE) as f64 + 0.5];
                    let (mut sum, mut all, mut nearest) = (0.0, 0.0, 0.0f64);
                    for d in 0..9 {
                        let p = [0, 1].map(|k| (at[k] / scale).floor() + f64::from([d % 3, d / 3][k]) - 1.0);
                        let far: f64 = [0, 1].map(|k| ((p[k] + 0.5 + place[k]) * scale - at[k]).powi(2)).iter().sum();
                        let weight = (-far / (2.0 * 0.47 * 0.47)).exp();
                        sum += weight * f64::from(u8::from(noise(p[0], p[1], frame % count) <= covered));
                        (all, nearest) = (all + weight, nearest.max(weight));
                    }
                    let change = (sum / all - *stands) * part * if scale > 1.0 { nearest } else { 1.0 };
                    *stands += change;
                    step += change.abs();
                }
                // (By then nothing is left of what it began with.)
                if frame >= 128 {
                    uneven += spread(&stands) / 64.0;
                    steps += step / (64 * WIDE * WIDE) as f64;
                }
            }
            (uneven, steps)
        };
        for (scale, part) in [(1.5, 0.05), (1.5, 0.1), (1.5, 0.2), (1.0, 0.05), (1.0, 0.1), (1.0, 0.2)] {
            for covered in [0.3, 0.6] {
                let (short, long) = (of(SHORT, covered, part, scale), of(LONG, covered, part, scale));
                println!("1 / {scale} drawn, {part} of each, {covered}: uneven {:.3} with eight, {:.3} with 64; from picture to picture {:.4} and {:.4}", short.0, long.0, short.1, long.1);
                assert!(long.0 < 0.95 * short.0 && long.1 < 1.15 * short.1, "{scale} {part} {covered}: {short:?} {long:?}");
            }
        }
    }
}
