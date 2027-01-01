//! Sharper textures (F10 Native). Adapted from Darner's engine/finer.rs at b71ed85 (GPL-3.0-or-later).
//!
//! Which levels of a texture the engine loads goes by how large the thing is in the picture *as it is drawn*. Under an upscaler that is smaller than
//! the screen, while the samplers read finer levels for it (the bias the upscaler sets, `mip_bias` in [`crate::render::mip_bias`]): those are not
//! there then. The engine has a scale for just that (`exp2(-bias)`, `scales[2]`), but every quality of its texture streaming turns it off, and it
//! takes 1 in its place ([`SCALE`]). That 1 becomes a number of ours: how much larger the screen is than what is drawn, at most one level's worth.
//!
//! A picture drawn as large as it is made (DLAA, 1600x900 1:1) had 1 there, so this did nothing: the levels came for 900 rows, though the console asks
//! for those of 2160, the window shows it on 1440, and the samplers were told to read a finer level (`mip_bias = -0.25`) that was never loaded. So the
//! window's size and what the player adds to the samplers count as well ([`more`]), as long as the card has room to spare ([`share`]): all of it, or half
//! a step. Where the picture is made larger than the player's size for the screen ([`crate::settings::is_for_screen`]) all that is finer goes by that:
//! he chose a size his card has room for.
//! `LARP_TEXTURE_FOR_SCREEN=0`: only the part that is drawn, as before 2.3.5.
//!
//! And from 28 m/s on (about 100 km/h) it holds back every texture that would get finer: things of less than 7 m stay at their coarsest, the rest
//! at the second or third count of levels. The comparison for that ([`SPEED`]) reads a number of ours, too: the engine's own, or one nobody reaches.
//! (What else goes by that speed, the order things are loaded in among it, reads the engine's as before.)
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

/// `vmovss xmm0, [1.0]` in what the engine does once a frame for its scales, the only place that takes this 1 for the textures.
const SCALE: usize = 0xB1_8F8C;
const CODE: [u8; 8] = [0xc5, 0xfa, 0x10, 0x05, 0x44, 0xdf, 0x4a, 0x05];
/// `vucomiss xmm0, [the speed]` in the function that holds back a texture which would get finer.
const SPEED: usize = 0x4FC_AB68;
const SPEED_CODE: [u8; 8] = [0xc5, 0xf8, 0x2e, 0x05, 0xc0, 0xcc, 0x90, 0x04];
/// The engine's own number for it, in metres a second, which it writes at its start.
const ITS_SPEED: usize = 0x98D_7830;
const _: () = assert!(SPEED + 8 + 0x490_ccc0 == ITS_SPEED);
const NOBODY_S: f32 = 1.0e9;
/// One level finer has twice the texels in each direction. (More would ask four times and more of the memory of cards that draw little for want of it.)
const MOST: f32 = 2.0;

static WANTED: AtomicBool = AtomicBool::new(false);
/// The number in the 1's place, the one in the speed's, and the engine's speed, as addresses (0: the code is another).
static OURS: AtomicUsize = AtomicUsize::new(0);
static FROM: AtomicUsize = AtomicUsize::new(0);
static ITS: AtomicUsize = AtomicUsize::new(0);

/// From the next frame on.
pub fn want(on: bool) {
    WANTED.store(on, Relaxed);
}

/// The number for so large a part of the screen's width that is drawn.
fn scale(part: Option<f32>) -> f32 {
    part.filter(|&p| p > 0.0).map_or(1.0, |p| (1.0 / p).clamp(1.0, MOST))
}

/// How much finer than for the picture as it is made: `shown`, how much larger the window shows it; `asked`, how many levels finer the player has the
/// samplers read.
fn more(shown: f32, asked: f32) -> f32 {
    let sound = |n: f32, least: f32, most: f32| if n.is_finite() { n.clamp(least, most) } else { least };
    sound(shown, 1.0, MOST) * sound(asked, 0.0, 1.0).exp2()
}

/// So many MiB of the card's memory have to be free for half of what is finer to be asked for, and for all of it.
const BEGINS: [u64; 2] = [1792, 2560];
/// With less than this it is given up again, half first. (Far below where it begins: what goes makes room, and would bring it back at once.)
const ENDS: [u64; 2] = [1024, 1280];

/// How many halves of what is finer the card has room for beyond what the picture needs by itself; `was`: so many a moment ago.
fn share(was: u32, memory: Option<[u64; 2]>) -> u32 {
    let Some([used, room]) = memory else { return 0 };
    let free = room.saturating_sub(used) >> 20;
    let stays = |n: u32| free >= if was >= n { ENDS } else { BEGINS }[n as usize - 1];
    match () {
        () if stays(2) => 2,
        () if stays(1) => 1,
        () => 0,
    }
}

/// The same for this frame; the card is asked every 32nd.
fn halves() -> u32 {
    static NOW: AtomicU32 = AtomicU32::new(0);
    static TURN: AtomicU32 = AtomicU32::new(0);
    if TURN.fetch_add(1, Relaxed) % 32 == 0 {
        NOW.store(share(NOW.load(Relaxed), crate::render::card_memory_used()), Relaxed);
    }
    NOW.load(Relaxed)
}

/// Between what it is without room and all of it, in even steps of levels. (Hundredths: a window's size is no round number.)
fn stepped(least: f32, all: f32, halves: u32) -> f32 {
    let all = all.clamp(least.clamp(1.0, MOST), MOST);
    (least * (all / least).powf(halves.min(2) as f32 / 2.0) * 100.0).round() / 100.0
}

fn for_screen() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::enabled("LARP_TEXTURE_FOR_SCREEN"))
}

/// Once a frame, on the thread that looks after the engine's settings.
pub(crate) fn frame() {
    let on = WANTED.load(Relaxed);
    let [ours, from, its] = [&OURS, &FROM, &ITS].map(|a| a.load(Acquire));
    if ours == 0 || from == 0 || its == 0 {
        return;
    }
    // SAFETY: two numbers of ours and one of the engine's, four bytes at an address of four's multiple each, there as long as the program is.
    let [ours, from, its] = [ours, from, its].map(|at| unsafe { &*(at as *const AtomicU32) });
    let part = on.then(crate::render::upscaler::streaming_part);
    let new = if on && for_screen() {
        let all = scale(part) * more(crate::render::upscaler::shown_larger(), crate::render::samplers::finer_by());
        let least = if crate::settings::is_for_screen() { 1.0 } else { scale(part) };
        stepped(least, all, halves())
    } else {
        scale(part)
    };
    let was = f32::from_bits(ours.swap(new.to_bits(), Relaxed));
    from.store(if on { NOBODY_S.to_bits() } else { its.load(Relaxed) }, Relaxed);
    static WAS: AtomicBool = AtomicBool::new(false);
    if WAS.swap(on, Relaxed) != on || was != new {
        tracing::info!(
            "the engine: textures are loaded for a picture {new:.2} times as wide as the one it draws, and {} at speed",
            if on { "not held back" } else { "held back" }
        );
    }
}

/// Has the instruction at `at`, eight bytes whose last four say where its number is, read one of ours instead, `first` until it is changed. Where
/// that is.
///
/// # Safety
/// `at` is in the program's code, and nothing of it runs yet.
unsafe fn read_ours(at: usize, code: &[u8; 8], first: f32) -> Result<usize, larp_loader::DetourError> {
    let number = larp_loader::near_data(at, 4)?;
    // SAFETY: four bytes of ours, which nobody else has yet.
    unsafe { (number as *mut f32).write(first) };
    let mut new = *code;
    new[4..].copy_from_slice(&(number.wrapping_sub(at + code.len()) as i32).to_le_bytes());
    // SAFETY: by contract; the bytes are compared, and the instruction reads four bytes as before, near enough for it.
    unsafe { larp_loader::patch(at, code, &new) }?;
    Ok(number)
}

/// Puts numbers of ours in the places of the 1 and of the speed.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // Check both instructions before changing either. The pair helper restores the original
    // scale instruction on a refused speed patch. Publish the addresses only after both writes.
    let mut numbers = [None; 2];
    // SAFETY: the verified image is idle. read_ours leaves each site untouched on error.
    unsafe {
        super::patch_pair::apply(base, "Sharper textures", [(SCALE, &CODE), (SPEED, &SPEED_CODE)], |i, at, _| {
            let (code, first) = [(&CODE, 1.0), (&SPEED_CODE, 28.0)][i];
            numbers[i] = Some(read_ours(at, code, first).map_err(|e| e.to_string())?);
            Ok(())
        })?;
    }
    if let [Some(ours), Some(from)] = numbers {
        ITS.store(base + ITS_SPEED, Release);
        FROM.store(from, Release);
        OURS.store(ours, Release);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_much_finer_as_the_screen_is_larger_and_never_more_than_a_level() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        near(scale(Some(2.0 / 3.0)), 1.5);
        near(scale(Some(0.5)), 2.0);
        near(scale(Some(1.0 / 3.0)), MOST);
        for part in [1.0, 1.5, 0.0, f32::NAN] {
            assert_eq!(scale(Some(part)), 1.0, "{part}");
        }
        assert_eq!(scale(None), 1.0);
    }

    #[test]
    fn the_window_and_the_samplers_ask_for_more() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} {b}");
        near(more(1.0, 0.0), 1.0);
        // 1600x900 on a screen of 2560x1440, and a quarter of a level finer.
        near(more(1.6, 0.25), 1.6 * 1.1892);
        near(more(0.8, -0.5), 1.0);
        near(more(9.0, 5.0), MOST * 2.0);
        near(more(f32::NAN, f32::INFINITY), 1.0);
    }

    #[test]
    fn finer_ones_come_only_with_room_to_spare_and_stay_while_there_is_some() {
        let free = |mib: u64| Some([(12 << 30) - (mib << 20), 12 << 30]);
        let from = |was: u32| [900, 1100, 1300, 1800, 2600].map(|mib| share(was, free(mib)));
        assert_eq!([from(0), from(1), from(2)], [[0, 0, 0, 1, 2], [0, 1, 1, 1, 2], [0, 1, 2, 2, 2]]);
        // Nobody says how much there is, or more is taken than there should be.
        assert_eq!([share(2, None), share(2, Some([5, 4]))], [0, 0]);
        // 1600x900 made 2560x1440 for the screen: nothing, half a step and all of it; and what an upscaler's mode has by itself is never taken away.
        assert_eq!([0, 1, 2, 9].map(|n| stepped(1.0, 1.6, n)), [1.0, 1.26, 1.6, 1.6]);
        assert_eq!([0, 1, 2].map(|n| stepped(1.5, 1.5 * 1.19, n)), [1.5, 1.64, 1.79]);
        assert_eq!([0, 2].map(|n| stepped(2.0, 3.0, n)), [2.0, 2.0]);
    }

    /// The two instructions as they are in the program, somewhere of our own.
    #[test]
    fn an_instruction_reads_our_number() {
        for code in [CODE, SPEED_CODE] {
            let place = Box::leak(Box::new([0u64; 1]));
            place[0] = u64::from_le_bytes(code);
            let at = place.as_ptr() as usize;
            // SAFETY: eight bytes nobody runs.
            let number = unsafe { read_ours(at, &code, 28.0) }.unwrap();
            // SAFETY: the same, and the number that was made for them.
            let (now, value) = unsafe { ((at as *const [u8; 8]).read_volatile(), (number as *const f32).read_volatile()) };
            assert_eq!(now[..4], code[..4], "the same instruction");
            let away = i32::from_le_bytes(now[4..].try_into().unwrap());
            assert_eq!((at + 8).wrapping_add_signed(away as isize), number);
            assert_eq!((value, number % 4), (28.0, 0));
            // SAFETY: the same.
            assert!(unsafe { read_ours(at, &code, 1.0) }.is_err(), "it is another instruction now");
        }
    }
}
