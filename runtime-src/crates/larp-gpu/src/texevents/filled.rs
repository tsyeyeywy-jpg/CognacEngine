//! Placed textures whose memory was not all there when it was read.
//!
//! The levels of a placed texture lie smallest first in its memory, and the
//! title maps a streamed one's memory from its start on: a view can name
//! levels whose pages are not there yet. A page not there reads as zeros
//! ([`super::with_runs`]), so those levels went up black and stayed black
//! until the title's next event at the address, which need not come: a
//! ground that is right from afar and black close up.
//!
//! Here the views of such a texture start at the first level whose bytes
//! were all there at its last read ([`shown_from`], asked by
//! [`super::find`]), and its memory is looked at again every
//! [`LOOK_FRAMES`] frames: once one more level is there it is read again, as
//! after an event of the title's ([`look`]). A texture whose bytes were all
//! there, nearly every one, is shown as it was before this.
//!
//! The slots made before the first level changed are made again by the drain
//! that sends the read's copy ([`apply`]): to a coarser level at once; to a
//! finer one only when every submission sent before that copy has finished.
//! A list reads a slot when it runs, and one sent before the copy would read
//! the finer levels while they are still zeros: one black frame
//! ([`super::hold`] waits for the same).
//!
//! Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
//! crates/larp-gpu/src/texevents.rs (`LARP_FILLED_LEVELS`, its changelog
//! 0.3.1), ported there from DropItLikeItsHot (RicerBoy/DropItLikeItsHot)
//! and larpcity/larp #764. Other than there: the wait before a finer level,
//! the bytes read once more after the level is decided ([`super::read_late`]),
//! the looks made on the texture thread, and no switch.

use super::*;

/// A texture's first level with all its bytes there ([`Hosted`]'s `present`
/// and `there`): no read of it went into a copy yet.
pub(crate) const NEVER_READ: u32 = u32::MAX;
/// Its last read found not even the smallest level's bytes all there.
pub(crate) const NONE_THERE: u32 = u32::MAX - 1;

/// Frames between two looks at the memory of textures that lack levels.
const LOOK_FRAMES: u64 = 8;
/// Textures looked at in one, at most; the next look goes on behind them.
const LOOK_MOST: usize = 64;

/// The first title level the views of a texture start at whose levels are
/// those from `held` to below `end`: the first one whose bytes were there
/// (`present`) where that is a later one of them, else `held` (all there,
/// not read yet, or nothing there to show instead).
pub(super) fn shown_from(held: u32, present: u32, end: u32) -> u32 {
    if present > held && present < end { present } else { held }
}

/// Whether every byte of `shape`'s levels from `level` on is there now at
/// `address` (by 64 KiB block, `crate::texture::mapped_bytes`): the pieces
/// [`runs`] gives for `level`, the smaller levels first in each slice. A
/// volume has its levels all or not at all.
///
/// The last byte of a piece is asked for alone first: a level the title has
/// not mapped yet lacks its end, and each block not there costs a failed
/// kernel read. Not called with the registry's lock held ([`anothers`]).
fn all_there(address: u64, shape: &Shape, level: u32) -> bool {
    let mapped = |at: u64, len: u64| crate::texture::mapped_bytes((address + at) as *const u8, len as usize) >= len;
    let there = |pieces: &[(u64, u64)]| {
        pieces.iter().all(|&(at, len)| len == 0 || (mapped(at + len - 1, 1) && mapped(at, len)))
            && !with_registry(|r| anothers(r, address, pieces))
    };
    match runs(&shape.layout, level) {
        Some(pieces) => there(&pieces),
        None => level == shape.held && there(&shape.runs),
    }
}

/// Whether another texture of the registry starts in `pieces` of the memory
/// of the one at `address`: the title has that memory for it (one streamed
/// in part has another right behind the levels it has,
/// `larp_formats::texture::Layout::bytes_from`), and what its pages hold is
/// no level of this one.
fn anothers(r: &Registry, address: u64, pieces: &[(u64, u64)]) -> bool {
    pieces.iter().any(|&(at, len)| {
        let from = address + at;
        r.entries.range(from..from + len).any(|(&start, _)| start != address)
    })
}

/// The first title level of `shape` from which every level's bytes at
/// `address` are there now; [`NONE_THERE`]: not even the smallest level's.
pub(super) fn complete_from(address: u64, shape: &Shape) -> u32 {
    (shape.held..shape.layout.desc.mips.max(shape.held + 1))
        .find(|&level| all_there(address, shape, level))
        .unwrap_or(NONE_THERE)
}

/// The level to ask [`all_there`] for after a read that found every byte
/// from level `there` on: with it there, another read finds more. (The
/// bytes of a level and the smaller ones hold those of the next level and
/// its smaller ones, so no finer level can be whole before it.) `None`: all
/// its levels were there, or it was not read.
fn next_finer(shape: &Shape, there: u32) -> Option<u32> {
    let next = match there {
        NEVER_READ => return None,
        NONE_THERE => shape.layout.desc.mips.max(shape.held + 1) - 1,
        there => there.checked_sub(1)?,
    };
    let next = if runs(&shape.layout, next).is_some() { next } else { shape.held };
    (next >= shape.held && next < there).then_some(next)
}

/// A change of the first level a texture's views start at, for the slots
/// made before it.
struct Change {
    address: u64,
    hosted: Arc<Hosted>,
    /// [`Hosted`]'s `present` from then on.
    to: u32,
    /// To a finer level: the submission whose lists the copy with it goes
    /// ahead of (0: the drain that takes the copy has not sent it yet).
    /// `None`: to a coarser one.
    behind: Option<u64>,
}

impl Change {
    /// Whether the slots may show it, with submission `finished` the last
    /// that finished: every list that can read them then runs after the
    /// copy. (A coarser level can be read before its copy as well: the
    /// texture had it.)
    fn may(&self, finished: u64) -> bool {
        self.behind.is_none_or(|sent| sent != 0 && finished + 1 >= sent)
    }
}

/// The changes not shown yet, at most one a texture.
static CHANGES: Mutex<Vec<Change>> = Mutex::new(Vec::new());
/// How many [`CHANGES`] has: with none, a drain does not take its lock.
static CHANGING: AtomicU64 = AtomicU64::new(0);

/// The starts of the textures whose last read lacked levels ([`look`]).
/// Lock order: before the registry's.
static LACKING: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());
/// How many [`LACKING`] has: with none, a drain does not look.
static LACKS: AtomicU64 = AtomicU64::new(0);

/// Since the start: reads that lacked levels, slots made again for a change
/// of the first level, reads again for levels that came.
static SEEN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn changes() -> std::sync::MutexGuard<'static, Vec<Change>> {
    CHANGES.lock().unwrap_or_else(|e| e.into_inner())
}

fn lacking() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<u64>> {
    LACKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a copy changes ([`copied`]), noted in `changes`: the views of
/// `hosted` start at the first level there from this drain on if that is no
/// finer than the one they start at; else once the copy runs before every
/// list that can read them ([`apply`]).
fn note(changes: &mut Vec<Change>, address: u64, hosted: &Arc<Hosted>, shape: &Shape, there: u32) {
    let end = shape.base + shape.levels;
    let now = shown_from(shape.held, hosted.present.load(Relaxed), end);
    let to = shown_from(shape.held, there, end);
    let waiting = changes.iter().position(|c| Arc::ptr_eq(&c.hosted, hosted));
    if to < now {
        let change = Change { address, hosted: hosted.clone(), to: there, behind: Some(0) };
        match waiting {
            // (An earlier copy had these levels: what waits is that one.)
            Some(i) if changes[i].to == there && changes[i].behind.is_some() => {}
            Some(i) => changes[i] = change,
            None => changes.push(change),
        }
        return;
    }
    // This copy has the last word: a finer level an earlier one brought may
    // be zeros again.
    if let Some(i) = waiting {
        changes.swap_remove(i);
    }
    hosted.present.store(there, Relaxed);
    if to > now {
        changes.push(Change { address, hosted: hosted.clone(), to: there, behind: None });
    }
}

/// A drain sends the copy of a read of `hosted`'s levels at `address` that
/// found every byte from level `there` on. Called before the drain makes
/// the slots the events wrote, with no lock held.
pub(super) fn copied(address: u64, hosted: &Arc<Hosted>, shape: &Shape, there: u32) {
    hosted.there.store(there, Relaxed);
    let present = hosted.present.load(Relaxed);
    if there == shape.held && (present == there || present == NEVER_READ) && CHANGING.load(Relaxed) == 0 {
        // Nearly every copy.
        hosted.present.store(there, Relaxed);
        return;
    }
    {
        let mut changes = changes();
        note(&mut changes, address, hosted, shape, there);
        CHANGING.store(changes.len() as u64, Relaxed);
    }
    if there == shape.held {
        return;
    }
    {
        let mut lacking = lacking();
        lacking.insert(address);
        LACKS.store(lacking.len() as u64, Relaxed);
    }
    let reads = SEEN[0].fetch_add(1, Relaxed) + 1;
    if reads.is_power_of_two() {
        let d = &shape.layout.desc;
        tracing::info!(
            reads,
            slots_made_again = SEEN[1].load(Relaxed),
            read_again = SEEN[2].load(Relaxed),
            address = format_args!("{address:#x}"),
            first_level = shape.held,
            first_there = if there == NONE_THERE { "none".to_owned() } else { there.to_string() },
            texture = format_args!("{}x{}x{}, {} levels", d.width, d.height, d.depth, d.mips),
            "texture events: a texture's finer levels were not in memory at its read; its views start at the first \
             level that was, until the others come (said at powers of two)"
        );
    }
}

/// Makes the slots again whose texture's first level changed ([`note`]) and
/// may be shown ([`Change::may`]). Called in every submission's drain once
/// its copies are sent, with no lock held.
pub(super) fn apply() {
    if CHANGING.load(Relaxed) == 0 {
        return;
    }
    let finished = crate::host::finished();
    let ready: Vec<Change> = {
        let mut changes = changes();
        // (The slots of a texture that left show a released one, or are
        // another's to make.)
        changes.retain(|c| !c.hosted.left.load(Relaxed));
        for c in changes.iter_mut().filter(|c| c.behind == Some(0)) {
            c.behind = Some(c.hosted.refilled.load(Relaxed));
        }
        let ready = changes.extract_if(.., |c| c.may(finished)).collect();
        CHANGING.store(changes.len() as u64, Relaxed);
        ready
    };
    for c in ready {
        // Before the slots are looked for under the registry's lock, which
        // a making holds from its look at the level to its note of the slot
        // ([`hold`]): one that saw the level before is found here.
        c.hosted.present.store(c.to, Relaxed);
        told(c.address);
        let slots: Vec<u64> = with_registry(|r| {
            let shown = r.by_address.get(&c.address).into_iter().flatten();
            shown.filter(|(_, h)| Arc::ptr_eq(h, &c.hosted)).map(|(slot, _)| *slot).collect()
        });
        SEEN[1].fetch_add(slots.len() as u64, Relaxed);
        for slot in slots {
            crate::descriptor::remake(slot, crate::descriptor::host::By::Drain);
        }
    }
}

/// Whether a drain of `frame` asks for a [`look`]: every [`LOOK_FRAMES`]
/// frames while a texture lacks levels.
pub(super) fn look_due(frame: u64) -> bool {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if LACKS.load(Relaxed) == 0 {
        return false;
    }
    let next = NEXT.load(Relaxed);
    frame >= next && NEXT.compare_exchange(next, frame + LOOK_FRAMES, Relaxed, Relaxed).is_ok()
}

/// Looks at the memory of textures whose last read lacked levels, at most
/// [`LOOK_MOST`] of them, and has those read again of which one more level
/// is there. On the texture thread ([`super::send_task`]).
pub(super) fn look() {
    static FROM: AtomicU64 = AtomicU64::new(0);
    let _zone = larp_tracy::zone!("texture events: a look for levels that were not there");
    let from = FROM.load(Relaxed);
    let batch: Vec<u64> = {
        let lacking = lacking();
        lacking.range(from..).chain(lacking.range(..from)).copied().take(LOOK_MOST).collect()
    };
    FROM.store(batch.last().map_or(0, |a| a + 1), Relaxed);
    let mut over = Vec::new();
    for address in batch {
        let entry = with_registry(|r| r.entries.get(&address).map(|e| (e.hosted.clone(), e.shape.clone())));
        let Some((hosted, shape)) = entry else {
            over.push(address);
            continue;
        };
        let there = hosted.there.load(Relaxed);
        if there == shape.held {
            over.push(address);
        } else if hosted.queued.load(Relaxed) == 0 {
            let whole = next_finer(&shape, there).filter(|&level| {
                all_there(address, &shape, level) && !crate::pager::landing(address as usize, shape.len as usize)
            });
            if twice(&hosted.whole, whole) {
                read_again(address, hosted, shape);
            }
        }
    }
    if over.is_empty() {
        return;
    }
    let mut lacking = lacking();
    for address in over {
        // (Asked again under the lock a read that lacks levels is noted
        // under: it may have come since.)
        let still = with_registry(|r| r.entries.get(&address).is_some_and(|e| e.hosted.there.load(Relaxed) != e.shape.held));
        if !still {
            lacking.remove(&address);
        }
    }
    LACKS.store(lacking.len() as u64, Relaxed);
}

/// Whether a look that found the level `whole` is the second in a row that
/// did (`last`: what the look before found). The title maps a level's pages
/// first and fills them then: read between the two, the level would show what
/// its pages held before.
fn twice(last: &std::sync::atomic::AtomicU32, whole: Option<u32>) -> bool {
    let now = whole.unwrap_or(NEVER_READ);
    if last.swap(now, Relaxed) != now || now == NEVER_READ {
        return false;
    }
    last.store(NEVER_READ, Relaxed);
    true
}

/// Queues another read of the levels at `address`, as an event of the same
/// view does ([`placed`]), if its entry still shows `hosted`.
fn read_again(address: u64, hosted: Arc<Hosted>, shape: Arc<Shape>) {
    // Under the registry's lock: the queue's order is the registry's, and a
    // release of the memory comes before this or finds the upload.
    with_registry(|r| {
        if !r.entries.get(&address).is_some_and(|e| Arc::ptr_eq(&e.hosted, &hosted)) {
            return;
        }
        SEEN[2].fetch_add(1, Relaxed);
        hosted.queued.fetch_add(1, Relaxed);
        let late = Late::new(hosted, shape, address);
        with_queue(|q| q.uploads.push(Pending { late: late.clone(), frame: crate::frame::current() }));
        send_late(&late);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The description of a 2D texture as the title places them (64 KiB
    /// blocks, standard order): RGBA8, `side` texels a side, every level.
    fn key(side: u32, slices: u32) -> [u32; 14] {
        [3, 0, 0, 0, side, 0, side, (side.ilog2() + 1) << 16 | slices, 28, 1, 0, 0x109, 0, 0]
    }

    /// A shader view (description words) of the levels `first` and `count`
    /// on of the 2D texture at `address`.
    fn view_words(address: u64, first: u32, count: u32) -> [u32; 16] {
        let mut words = [0; 16];
        (words[0], words[1], words[2]) = (28, 4, 0x1688);
        (words[4], words[5]) = (first, count);
        (words[10], words[11]) = (address as u32, (address >> 32) as u32);
        words
    }

    /// A texture of the registry that no host was asked for.
    fn described(shape: &Shape) -> Arc<Hosted> {
        Arc::new(Hosted {
            desc: Default::default(),
            title: shape.desc,
            made: OnceLock::new(),
            kind: NEW,
            ready: AtomicBool::new(false),
            sent: AtomicU64::new(0),
            queued: Default::default(),
            left: AtomicBool::new(false),
            lacking: AtomicBool::new(false),
            entries: Default::default(),
            rest: SHADER_READ,
            refilled: AtomicU64::new(0),
            there: std::sync::atomic::AtomicU32::new(NEVER_READ),
            present: std::sync::atomic::AtomicU32::new(NEVER_READ),
            whole: std::sync::atomic::AtomicU32::new(NEVER_READ),
        })
    }

    /// The registry's entry of a texture of `key` that shows every level.
    fn entry(key: [u32; 14], shape: Arc<Shape>, hosted: Arc<Hosted>) -> Entry {
        Entry {
            key,
            first: 0,
            serial: 1,
            kind: NEW,
            shape,
            hosted,
            hash: None,
            frame: 0,
            #[cfg(feature = "diagnostics")]
            chain: Default::default(),
        }
    }

    /// Memory of which the first bytes are there, as the title's of a
    /// streamed texture.
    struct Memory(*mut u8);

    impl Memory {
        fn reserve(size: usize) -> Memory {
            use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
            // SAFETY: a plain reservation.
            let at = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_READWRITE) };
            assert!(!at.is_null());
            Memory(at.cast())
        }

        /// The bytes `[from, to)` come, each `value`.
        fn come(&self, from: u64, to: u64, value: u8) {
            use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
            if from == to {
                return;
            }
            // SAFETY: inside the reservation; committed before it is written.
            unsafe {
                let at = self.0.add(from as usize);
                assert!(!VirtualAlloc(at.cast(), (to - from) as usize, MEM_COMMIT, PAGE_READWRITE).is_null());
                std::ptr::write_bytes(at, value, (to - from) as usize);
            }
        }

        fn address(&self) -> u64 {
            self.0 as u64
        }
    }

    impl Drop for Memory {
        fn drop(&mut self) {
            use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
            // SAFETY: the reservation, whole.
            unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn views_start_at_the_first_level_with_bytes() {
        // All there, or not read yet: the levels the texture holds.
        assert_eq!(shown_from(0, 0, 12), 0);
        assert_eq!(shown_from(2, NEVER_READ, 12), 2);
        // Not even the smallest level: as before (nothing coarser to show).
        assert_eq!(shown_from(2, NONE_THERE, 12), 2);
        // Finer levels not there: from the first one that is.
        assert_eq!(shown_from(0, 3, 12), 3);
        assert_eq!(shown_from(2, 11, 12), 11);
        // Past the texture's levels: as before.
        assert_eq!(shown_from(2, 12, 12), 2);
    }

    #[test]
    fn a_view_shows_the_levels_that_were_there_and_is_unchanged_when_all_were() {
        let address = 0x1_2340_0000u64;
        let key = key(1024, 1);
        let shape = Arc::new(make_shape(&key, 0, false).unwrap());
        assert_eq!((shape.base, shape.held, shape.levels), (0, 0, 11));
        let hosted = described(&shape);
        let mut registry = Registry::default();
        registry.entries.insert(address, entry(key, shape, hosted.clone()));
        // The host view's first level, count and least level of detail.
        let shown = |present: u32, first: u32, count: u32| {
            hosted.present.store(present, Relaxed);
            let mut words = view_words(address, first, count);
            words[7] = 1.5f32.to_bits();
            let (texture, words) = find(&registry, &View::Placed(false, key, words)).texture.unwrap();
            assert!(Arc::ptr_eq(&texture, &hosted));
            (words[4], words[5], f32::from_bits(words[7]))
        };
        // Not read yet, every level there, none there: the title's view.
        for present in [NEVER_READ, 0, NONE_THERE] {
            assert_eq!(shown(present, 0, 11), (0, 11, 1.5));
            assert_eq!(shown(present, 0, u32::MAX), (0, u32::MAX, 1.5));
            assert_eq!(shown(present, 4, 3), (4, 3, 1.5));
        }
        // From level 3 on: the levels of the view among them.
        assert_eq!(shown(3, 0, 11), (3, 8, 1.5));
        assert_eq!(shown(3, 0, u32::MAX), (3, u32::MAX, 1.5));
        assert_eq!(shown(3, 2, 4), (3, 3, 1.5));
        // A view with none of them shows the first that was there.
        assert_eq!(shown(3, 0, 2), (3, 1, 1.5));
        // One that names none of those missing stays as it is.
        assert_eq!(shown(3, 4, 3), (4, 3, 1.5));
        // A view with no levels (multisampled) stays as it is.
        hosted.present.store(3, Relaxed);
        let mut words = view_words(address, 0, 0);
        words[1] = 6;
        let found = find(&registry, &View::Placed(false, key, words)).texture.unwrap().1;
        assert_eq!(found[..], words[..10]);
    }

    #[test]
    fn the_first_whole_level_follows_from_the_pages_there() {
        let shape = make_shape(&key(1024, 1), 0, false).unwrap();
        let (layout, mips) = (&shape.layout, shape.layout.desc.mips);
        let memory = Memory::reserve(layout.size as usize);
        // What the layout says of a texture whose first `there` bytes are
        // there: the first level that ends within them.
        let expected = |there: u64| (0..mips).find(|&level| layout.bytes_from(level) <= there).unwrap_or(NONE_THERE);
        let block = 64 << 10;
        let mut seen = std::collections::BTreeSet::new();
        let mut there = 0;
        loop {
            let from = complete_from(memory.address(), &shape);
            assert_eq!(from, expected(there), "{there:#x} bytes there");
            seen.insert(from);
            // The level a look asks for is there exactly when a read would
            // find more than the last one did.
            if let Some(next) = next_finer(&shape, from) {
                assert!(!all_there(memory.address(), &shape, next));
            } else {
                assert_eq!(from, 0);
            }
            if there >= layout.size {
                break;
            }
            memory.come(there, (there + block).min(layout.size), 7);
            if let Some(next) = next_finer(&shape, from) {
                assert_eq!(all_there(memory.address(), &shape, next), expected(there + block) < from);
            }
            there += block;
        }
        // None, the tail's first level, then every finer one.
        assert_eq!(seen, [0, 1, 2, 3, 4, NONE_THERE].into());
    }

    #[test]
    fn every_slice_of_an_array_has_to_have_a_level() {
        let shape = make_shape(&key(512, 2), 0, false).unwrap();
        let layout = &shape.layout;
        let memory = Memory::reserve(layout.size as usize);
        // The bytes of one slice that hold its levels from `level` on.
        let of_slice = |level| runs(layout, level).unwrap()[0].1;
        memory.come(0, layout.slice_size, 7);
        assert_eq!(complete_from(memory.address(), &shape), NONE_THERE);
        memory.come(layout.slice_size, layout.slice_size + of_slice(2), 7);
        assert_eq!(complete_from(memory.address(), &shape), 2);
        assert_eq!(next_finer(&shape, 2), Some(1));
        assert!(!all_there(memory.address(), &shape, 1));
        memory.come(layout.slice_size + of_slice(2), layout.size, 7);
        assert_eq!(complete_from(memory.address(), &shape), 0);
    }

    #[test]
    fn memory_of_another_texture_is_no_level_of_this_one() {
        let of = |side, slices| {
            let key = key(side, slices);
            let shape = Arc::new(make_shape(&key, 0, false).unwrap());
            entry(key, shape.clone(), described(&shape))
        };
        let (address, one, array) = (0x1_0000_0000u64, of(1024, 1), of(512, 2));
        let small = one.shape.layout.bytes_from(2);
        let pieces = |e: &Entry, level| runs(&e.shape.layout, level).unwrap();
        let (one_all, one_1, one_2) = (pieces(&one, 0), pieces(&one, 1), pieces(&one, 2));
        let mut r = Registry::default();
        r.entries.insert(address, one);
        // Itself, and one that starts where its memory ends.
        r.entries.insert(address + one_all[0].1, of(64, 1));
        assert!(!anothers(&r, address, &one_all));
        // One right behind the levels from 2 on.
        r.entries.insert(address + small, of(64, 1));
        assert!(!anothers(&r, address, &one_2));
        assert!(anothers(&r, address, &one_1) && anothers(&r, address, &one_all));
        // An array: between the first slice's smaller levels and the second.
        let slice = array.shape.layout.slice_size;
        let (array_1, array_2) = (pieces(&array, 1), pieces(&array, 2));
        let mut r = Registry::default();
        r.entries.insert(address, array);
        r.entries.insert(address + array_2[0].1, of(64, 1));
        assert!(array_2[0].1 < slice && !anothers(&r, address, &array_2));
        assert!(anothers(&r, address, &array_1));
    }

    #[test]
    fn a_look_asks_for_the_next_level_only() {
        let shape = make_shape(&key(1024, 1), 0, false).unwrap();
        assert_eq!(next_finer(&shape, NEVER_READ), None);
        assert_eq!(next_finer(&shape, NONE_THERE), Some(10));
        assert_eq!(next_finer(&shape, 5), Some(4));
        assert_eq!(next_finer(&shape, 1), Some(0));
        assert_eq!(next_finer(&shape, 0), None);
        // A texture that holds the levels from 2 on.
        let held = make_shape(&key(1024, 1), 2, false).unwrap();
        assert_eq!(held.held, 2);
        assert_eq!((next_finer(&held, 3), next_finer(&held, 2)), (Some(2), None));
    }

    #[test]
    fn a_level_is_read_once_two_looks_in_a_row_find_it_whole() {
        let last = std::sync::atomic::AtomicU32::new(NEVER_READ);
        assert!(!twice(&last, None) && !twice(&last, None));
        assert!(!twice(&last, Some(2)));
        assert!(twice(&last, Some(2)));
        // Asked anew after it.
        assert!(!twice(&last, Some(2)));
        // Its bytes under way, or its pages gone, between two looks; another level.
        assert!(!twice(&last, None));
        assert!(!twice(&last, Some(2)));
        assert!(!twice(&last, Some(1)));
        assert!(twice(&last, Some(1)));
        // Nothing reads in a test: no read is under way.
        assert!(!crate::pager::landing(0x1000, 0x1000));
    }

    #[test]
    fn a_volume_is_there_as_a_whole_or_not_at_all() {
        // 64 KiB blocks of 32x32x16 (thick), and linear.
        for layout in [0x109, 1] {
            let shape = make_shape(&[4, 0, 0, 0, 64, 0, 64, 7 << 16 | 64, 28, 1, 0, layout, 0, 0], 0, false).unwrap();
            let memory = Memory::reserve(shape.layout.size as usize);
            let asked = next_finer(&shape, NONE_THERE).unwrap();
            let last = (shape.layout.size - 1) & !0xFFFF;
            memory.come(0, last, 7);
            assert_eq!(complete_from(memory.address(), &shape), NONE_THERE);
            assert!(!all_there(memory.address(), &shape, asked));
            memory.come(last, shape.layout.size, 7);
            assert!(all_there(memory.address(), &shape, asked));
            assert_eq!(complete_from(memory.address(), &shape), 0);
            assert_eq!(next_finer(&shape, 0), None);
        }
    }

    /// What [`note`] leaves: the level the views start from, and the change
    /// that waits (its level, and whether it waits for lists).
    fn noted(changes: &mut Vec<Change>, hosted: &Arc<Hosted>, shape: &Shape, there: u32) -> (u32, Option<(u32, bool)>) {
        note(changes, 0x1000, hosted, shape, there);
        assert!(changes.len() <= 1);
        (hosted.present.load(Relaxed), changes.first().map(|c| (c.to, c.behind.is_some())))
    }

    #[test]
    fn a_coarser_level_shows_at_once_and_a_finer_one_waits_for_its_copy() {
        let shape = make_shape(&key(1024, 1), 0, false).unwrap();
        let hosted = described(&shape);
        let mut changes = Vec::new();
        // All there at the first read and at the next: nothing to make again.
        assert_eq!(noted(&mut changes, &hosted, &shape, 0), (0, None));
        assert_eq!(noted(&mut changes, &hosted, &shape, 0), (0, None));
        // Levels gone: at once. The same again: nothing more, and what was
        // noted is what the drain just before made.
        assert_eq!(noted(&mut changes, &hosted, &shape, 3), (3, Some((3, false))));
        assert_eq!(noted(&mut changes, &hosted, &shape, 3), (3, None));
        // One more is there: the views stay until the copy may be read.
        assert_eq!(noted(&mut changes, &hosted, &shape, 2), (3, Some((2, true))));
        // The same found by a later read: the first copy's wait goes on.
        changes[0].behind = Some(7);
        assert_eq!(noted(&mut changes, &hosted, &shape, 2), (3, Some((2, true))));
        assert_eq!(changes[0].behind, Some(7));
        // All there: that copy is waited for.
        assert_eq!(noted(&mut changes, &hosted, &shape, 0), (3, Some((0, true))));
        assert_eq!(changes[0].behind, Some(0));
        // Gone again before it showed: the finer level is not shown.
        assert_eq!(noted(&mut changes, &hosted, &shape, 3), (3, None));
        assert_eq!(noted(&mut changes, &hosted, &shape, 5), (5, Some((5, false))));
    }

    #[test]
    fn a_first_read_that_lacks_levels_shows_those_there_at_once() {
        let shape = make_shape(&key(1024, 1), 0, false).unwrap();
        let mut changes = Vec::new();
        assert_eq!(noted(&mut changes, &described(&shape), &shape, 4), (4, Some((4, false))));
        changes.clear();
        // Nothing there: the title's view stays, and what comes shows at once.
        let hosted = described(&shape);
        assert_eq!(noted(&mut changes, &hosted, &shape, NONE_THERE), (NONE_THERE, None));
        assert_eq!(noted(&mut changes, &hosted, &shape, 4), (4, Some((4, false))));
    }

    #[test]
    fn a_finer_level_waits_for_every_submission_before_its_copy() {
        let shape = make_shape(&key(64, 1), 0, false).unwrap();
        let change = |behind| Change { address: 0, hosted: described(&shape), to: 0, behind };
        // Not sent yet; sent ahead of submission 9 while 7 is the last that
        // finished (8 may read the slot before the copy); then 8 finished.
        assert!(!change(Some(0)).may(100));
        assert!(!change(Some(9)).may(7));
        assert!(change(Some(9)).may(8));
        assert!(change(None).may(0));
    }

    /// The title's own calls from a view written over memory half there to
    /// the last level's arrival, on a title heap with its host heap, with
    /// whole submissions (of no lists) between them. One drain is made here
    /// by hand, as if a submission before it were still running.
    #[test]
    #[ignore = "requires a D3D12 device; run alone (the registry is the process's)"]
    fn a_slot_goes_from_the_levels_there_to_all_of_them() {
        let host = crate::host::host().expect("a D3D12 device");
        let key = key(1024, 1);
        let shape = make_shape(&key, 0, false).unwrap();
        let memory = Memory::reserve(shape.layout.size as usize);
        let address = memory.address();
        memory.come(0, shape.layout.bytes_from(2), 0x55);
        let words = view_words(address, 0, u32::MAX);
        let view = View::Placed(false, key, words);
        // A shader-visible view heap of 64 (the plain description; no
        // placement behind it).
        let mut heap: crate::object::This = std::ptr::null_mut();
        let desc = [0u32, 64, 1, 0, 0, 0, 0, 0];
        let made = crate::descriptor::create_heap(
            std::ptr::null_mut(),
            desc.as_ptr().cast(),
            &crate::resource::PAGEABLE_IIDS[0],
            &mut heap,
        );
        assert_eq!(made, 0);
        let heap = crate::descriptor::heap(heap);
        heap.host().expect("its host heap");
        let slot = heap.handle(3).unwrap();
        let shown = || lookup(&view).map(|(_, words)| words[4]).unwrap();

        crate::descriptor::create_placed_srv(std::ptr::null_mut(), &key, &words, slot);
        host.execute(&[]);
        let hosted = lookup(&view).unwrap().0;
        assert_eq!((shown(), hosted.there.load(Relaxed)), (2, 2));
        assert_eq!(slots_showing_batch(&[address]), [slot]);
        assert!(lacking().contains(&address));

        // Nothing more there: a look reads nothing again.
        look();
        assert_eq!(hosted.queued.load(Relaxed), 0);
        // Half of the next level: the same.
        let behind = shape.layout.bytes_from(2);
        memory.come(behind, behind + (64 << 10), 0x55);
        look();
        assert_eq!(hosted.queued.load(Relaxed), 0);
        // Its pages all there, with another texture the title placed in
        // them: the same, until that one's memory is released.
        memory.come(behind + (64 << 10), shape.layout.bytes_from(1), 0x55);
        let (small, other) = (super::tests::key(64, 1), view_words(address + behind, 0, u32::MAX));
        crate::descriptor::create_placed_srv(std::ptr::null_mut(), &small, &other, heap.handle(4).unwrap());
        host.execute(&[]);
        look();
        assert_eq!((hosted.queued.load(Relaxed), shown()), (0, 2));
        released((address + behind) as usize, 64 << 10);

        // Its own: read again at the second look that finds it so, and shown
        // once every submission sent before the copy has finished.
        look();
        assert_eq!(hosted.queued.load(Relaxed), 0);
        look();
        assert_eq!(hosted.queued.load(Relaxed), 1);
        let next = crate::host::finished() + 1;
        for upload in take().unwrap().uploads {
            upload.hosted.set_sent(next + 1);
        }
        assert!(due().is_empty());
        assert_eq!((shown(), hosted.there.load(Relaxed)), (2, 1));
        let before = SEEN[1].load(Relaxed);
        // (The submission before it has finished.)
        host.execute(&[]);
        assert_eq!(crate::host::finished(), next);
        assert!(due().is_empty());
        assert_eq!((shown(), SEEN[1].load(Relaxed) - before), (1, 1));
        assert!(changes().is_empty());

        // All of it: shown at once where nothing runs before the copy, and
        // the texture is looked at no more.
        memory.come(shape.layout.bytes_from(1), shape.layout.size, 0x55);
        look();
        look();
        host.execute(&[]);
        assert_eq!((shown(), hosted.there.load(Relaxed)), (0, 0));
        look();
        assert!(!lacking().contains(&address));
        assert_eq!(hosted.queued.load(Relaxed), 0);
        assert_eq!(slots_showing_batch(&[address]), [slot]);

        // Its memory goes while levels are missing: nothing is left behind.
        released(address as usize, shape.layout.size as usize);
        assert!(lookup(&view).is_err());
    }
}
