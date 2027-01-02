//! Programs of the next frame that mostly have nothing to do ("The end of a frame beside the next one" in `docs/PC_RENDER.md`).
//!
//! The program that lights what reflected rays hit looks into the picture of the frame before, a small one of a quarter of the size each way. The end of
//! that frame writes it, behind Ray Reconstruction. So the next frame, two thirds through, waited for all of Ray Reconstruction there: 5 to 7 ms in
//! which the graphics queue did nothing, in practically every frame. But the card itself counts the groups of that program, tile by tile, and where
//! no ray needs it there are none: then it reads nothing, and what its view shows makes no difference.
//!
//! How many groups there were is copied beside the dispatch and comes back some frames later. Once there were none for [`CALM`] frames in a row the
//! program is given a copy of the picture the end is about to replace ([`super::overlap`], a late twin), and nobody waits. With the first group that
//! comes back it is as before. (The two or three frames until that is known find the picture of one frame earlier, in tiles that had none so far.)
//!
//! `LARP_PC_OVERLAP_QUIET=0`: the next frame waits as before 2.4.2; `all`: never, whether or not the program has work (to measure with).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;

use super::sheet;

/// It lights what reflected rays hit.
const LIGHTS_HITS: u64 = 0x130d_3d04_172e_5456;
/// So many frames in a row without work.
const CALM: u32 = 45;
/// Three numbers, and a place for each list that is on its way.
const EACH: usize = 16;
const PLACES: usize = 32;

#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    Never,
    Calm,
    Always,
}

impl How {
    fn of(said: Option<&str>) -> How {
        match said.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("0" | "off" | "false" | "no") => How::Never,
            Some("all") => How::Always,
            _ => How::Calm,
        }
    }
}

fn how() -> How {
    static HOW: OnceLock<How> = OnceLock::new();
    *HOW.get_or_init(|| How::of(std::env::var("LARP_PC_OVERLAP_QUIET").ok().as_deref()))
}

/// Whether it is one of these programs, whose picture of the frame before may be a copy while it has no work.
#[inline]
pub(super) fn watches(program: u64) -> bool {
    program == LIGHTS_HITS && how() != How::Never
}

/// How many frames in a row had no work for it, by what came back so far.
#[derive(Default)]
struct Calm {
    empty: AtomicU32,
    frames: AtomicU64,
    with_work: AtomicU64,
}

impl Calm {
    fn heard(&self, groups: [u32; 3]) {
        self.frames.fetch_add(1, Relaxed);
        if groups.contains(&0) {
            _ = self.empty.fetch_update(Relaxed, Relaxed, |n| Some(n.saturating_add(1)));
        } else {
            self.with_work.fetch_add(1, Relaxed);
            self.empty.store(0, Relaxed);
        }
    }

    fn is(&self) -> bool {
        self.empty.load(Relaxed) >= CALM
    }
}

static LAST: Calm = Calm { empty: AtomicU32::new(0), frames: AtomicU64::new(0), with_work: AtomicU64::new(0) };

/// Whether the program may have a copy of one frame before in the place of what the end of the last frame writes now.
pub(super) fn may_be_late(program: u64) -> bool {
    !watches(program) || how() == How::Always || LAST.is() || super::without::quiet()
}

/// What the lists on their way bring back.
struct Places {
    buffer: Option<ID3D12Resource>,
    seen: usize,
    /// By place, the list that has it; 0: nobody. (One more than its number.)
    lists: Mutex<[usize; PLACES]>,
    going: AtomicUsize,
}

impl Places {
    fn new(device: &ID3D12Device) -> Result<Places, String> {
        let buffer = sheet::buffer(device, (EACH * PLACES) as u64, D3D12_HEAP_TYPE_READBACK)?;
        let mut seen = std::ptr::null_mut();
        // SAFETY: a buffer of ours in memory the processor reads; it stays mapped as long as it lives.
        unsafe { buffer.Map(0, None, Some(&mut seen)) }.map_err(crate::d3d::err("numbers of groups, for the processor"))?;
        Ok(Places { buffer: Some(buffer), seen: seen as usize, lists: Mutex::default(), going: AtomicUsize::new(0) })
    }

    fn lists(&self) -> MutexGuard<'_, [usize; PLACES]> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, list: usize) -> Option<usize> {
        let mut lists = self.lists();
        // (Twice in a list: the first one counts.)
        if lists.contains(&(list + 1)) {
            return None;
        }
        let at = lists.iter().position(|&l| l == 0)?;
        lists[at] = list + 1;
        self.going.fetch_add(1, Release);
        Some(at)
    }

    /// The list is over: what it brought, if it ran.
    fn gives(&self, list: usize, ran: bool) -> Option<[u32; 3]> {
        if self.going.load(Acquire) == 0 {
            return None;
        }
        let mut lists = self.lists();
        let at = lists.iter().position(|&l| l == list + 1)?;
        // SAFETY: three numbers within the buffer, which the card is through with.
        let groups = ran.then(|| unsafe { ((self.seen + at * EACH) as *const [u32; 3]).read_volatile() });
        lists[at] = 0;
        self.going.fetch_sub(1, Release);
        groups
    }
}

static ALL: OnceLock<Option<Places>> = OnceLock::new();

/// Where list number `list` copies the three numbers of groups to, if there is room.
pub(super) fn place(device: &ID3D12Device, list: usize) -> Option<(&'static ID3D12Resource, u64)> {
    let all = ALL.get_or_init(|| Places::new(device).inspect_err(|why| tracing::warn!(why, "PC renderer: nobody knows which programs have work")).ok());
    let all = all.as_ref()?;
    let at = all.take(list)?;
    Some((all.buffer.as_ref()?, (at * EACH) as u64))
}

/// A list of ours is over: the card is through with it, or it never `ran`.
#[inline]
pub(super) fn over(list: usize, ran: bool) {
    if let Some(groups) = ALL.get().and_then(Option::as_ref).and_then(|all| all.gives(list, ran)) {
        LAST.heard(groups);
    }
}

/// For the log.
pub(super) fn line() -> String {
    let n = |v: &AtomicU64| v.load(Relaxed);
    if n(&LAST.frames) == 0 {
        return String::new();
    }
    format!("; the program that lights what rays hit had work in {} of {} frames and {}", n(&LAST.with_work), n(&LAST.frames), if LAST.is() { "reads a copy now" } else { "is waited for now" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_quiet_after_many_frames_without_work_and_not_after_one_with_it() {
        let calm = Calm::default();
        assert!(!calm.is(), "nobody knows yet");
        (0..CALM - 1).for_each(|_| calm.heard([0, 1, 1]));
        assert!(!calm.is());
        calm.heard([0, 1, 1]);
        assert!(calm.is());
        calm.heard([0, 0, 0]);
        assert!(calm.is());
        calm.heard([1, 1, 1]);
        assert!(!calm.is(), "with the first group it waits again");
        (0..CALM).for_each(|_| calm.heard([7, 0, 1]));
        assert!(calm.is());
        assert_eq!((calm.frames.load(Relaxed), calm.with_work.load(Relaxed)), (u64::from(2 * CALM) + 2, 1));
    }

    #[test]
    fn numbers_come_back_with_their_own_list_and_only_if_it_ran() {
        let mut memory = vec![0u32; EACH * PLACES / 4];
        let all = Places { buffer: None, seen: memory.as_mut_ptr() as usize, lists: Mutex::default(), going: AtomicUsize::new(0) };
        assert_eq!(all.gives(0, true), None);
        let places = [0, 7, 9].map(|list| all.take(list).unwrap());
        assert_eq!(all.take(7), None, "it has one");
        for (n, at) in places.into_iter().enumerate() {
            // SAFETY: within the memory above.
            unsafe { ((all.seen + at * EACH) as *mut [u32; 3]).write_volatile([n as u32 + 1, 1, 1]) };
        }
        assert_eq!([all.gives(7, true), all.gives(8, true), all.gives(9, false), all.gives(0, true)], [Some([2, 1, 1]), None, None, Some([1, 1, 1])]);
        assert_eq!((all.going.load(Relaxed), all.gives(7, true)), (0, None));
        // More lists than places: they bring nothing, and nothing goes wrong.
        assert_eq!((0..PLACES + 3).filter(|&list| all.take(list).is_some()).count(), PLACES);
    }

    #[test]
    fn the_switch_is_read() {
        assert_eq!([None, Some("1"), Some(""), Some(" all "), Some("0"), Some("OFF")].map(How::of), [How::Calm, How::Calm, How::Calm, How::Always, How::Never, How::Never]);
        assert!(!watches(1) && may_be_late(1), "others are not concerned");
    }
}
