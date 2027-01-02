//! The end of a frame beside the beginning of the next (`docs/PC_RENDER.md`, "The end of a frame beside the next one").
//!
//! Ray Reconstruction takes a fifth of a frame and only computes, on units that drawing the next frame's surfaces leaves mostly idle. The engine's queue
//! would wait for it: what comes behind it needs its picture. So it runs on a queue for dispatches, and what the engine records behind it up to the
//! present runs on the window's queue, while the engine's queue goes on with the next frame.
//!
//! **Nothing may tell the difference.** The engine reckons with one queue that does one thing after the other. So each list says what it read and wrote
//! ([`Touch`]), and the first of the next frame that would write what the end reads, or read or write what it writes, waits for the end
//! ([`super::submit`]). A list that does not say it waits as well. (All that a program can read is known: it finds its views in the tables it is given
//! and nowhere else. The pack takes no program that reads the title's memory by address.)
//!
//! **Twins.** The next frame begins with the depth, which the end of this one reads: with that alone it would wait at once. What stood in the way is
//! remembered (the texture, and the program at the end that reads it), and from then on such a texture is copied just before the end begins, and that
//! program reads the copy. Of a texture with a single number, the exposure, it is the other way round: the end writes it, and the next frame's early
//! programs read the copy, the exposure of one frame before. (The eye takes some hundred frames to get used to other light.) Whether the copy is what
//! the program is to read is known when its list goes to the card. If not, the view is written anew then and shows the texture itself. One program of
//! the next frame reads a copy of a whole picture, but only while it has no work at all ([`super::quiet`]).

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, TryLockError, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::fast::{Map, Sum};
use super::submit::TwinLists;
use super::textures::{Tex, Textures, as_desc};
use crate::d3d::err;

/// Of numbers of our own and addresses, as [`Map`].
type Set<K> = HashSet<K, BuildHasherDefault<Sum>>;

/// So much memory of the card for copies, and so many.
const ROOM: u64 = 128 << 20;
const MANY: usize = 16;
/// From so many bytes on a view shows a whole heap of the engine's: what a program writes there has a place of its own, apart from the constants of the
/// frame before.
const WIDE: u64 = 16 << 20;
/// An address alone does not say how much a program reads there.
pub(super) const UNSAID: u64 = 1 << 16;

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn asked() -> &'static str {
    static ASKED: OnceLock<String> = OnceLock::new();
    ASKED.get_or_init(|| std::env::var("LARP_PC_RENDER_OVERLAP").unwrap_or_default().trim().to_ascii_lowercase())
}

/// What [`notes`] has for a file, which wants to know the textures too.
static TO_BE_NAMED: Mutex<Option<(u64, String)>> = Mutex::new(None);

#[cold]
fn names(textures: &Textures) {
    use std::fmt::Write;
    let Some((ends, mut text)) = held(&TO_BE_NAMED).take() else { return };
    let mut ids: Vec<u32> = text.lines().filter_map(|l| l.split_once(" T ")?.1.split(' ').next()?.parse().ok()).collect();
    ids.sort_unstable();
    ids.dedup();
    for tex in ids.iter().filter_map(|&id| textures.numbered(id)) {
        let _ = writeln!(text, "T {} {}x{} {:?}", tex.id, tex.title.width, tex.title.height, tex.title);
    }
    let _ = std::fs::write(std::path::Path::new(asked()).join(format!("overlap-{ends}.txt")), text);
}

/// `LARP_PC_RENDER_OVERLAP=<folder>`: every 900th end of a frame, with the beginning of the next, is written to a file there: all that each list said it
/// touches. `E` or `H`, the list, `R` or `W`, and a texture or the first byte, how many and the program.
pub(super) fn notes(ends: u64, nth: u64, end: bool, touch: Option<&Touch>) {
    use std::fmt::Write;
    static TEXT: Mutex<String> = Mutex::new(String::new());
    if !asked().contains([':', '/', '\\']) {
        return;
    }
    let mut text = held(&TEXT);
    match ends % 900 {
        899 => {
            let side = if end { 'E' } else { 'H' };
            let Some(t) = touch else {
                let _ = writeln!(text, "{side} {nth} unsaid");
                return;
            };
            if t.ours || t.looks_up {
                let _ = writeln!(text, "{side} {nth} ours {} looks up {}", t.ours, t.looks_up);
            }
            t.reads.iter().for_each(|(t, by)| _ = writeln!(text, "{side} {nth} R T {t} {by:x?}"));
            t.writes.iter().for_each(|t| _ = writeln!(text, "{side} {nth} W T {t}"));
            t.bytes_read.iter().for_each(|[a, b, by]| _ = writeln!(text, "{side} {nth} R B {a:x} {:x} {by:016x}", b - a));
            t.bytes_written.iter().for_each(|[a, b, by]| _ = writeln!(text, "{side} {nth} W B {a:x} {:x} {by:016x}", b - a));
        }
        0 if !text.is_empty() => {
            *held(&TO_BE_NAMED) = Some((ends, std::mem::take(&mut *text)));
        }
        _ => {}
    }
}

/// `LARP_PC_RENDER_OVERLAP=0`: the engine's queue does it all.
pub(super) fn allowed() -> bool {
    !matches!(asked(), "0" | "off" | "false" | "no")
}

/// `LARP_PC_RENDER_OVERLAP=says`: the log has all that stands between the end of a frame and the next, not only what came first.
pub(super) fn says() -> bool {
    asked().starts_with("says") || asked().contains([':', '/', '\\'])
}

/// Whether the player's settings are such that it is worth it: Ray Reconstruction or plain DLSS, and beside the next frame no more than pictures DLSS
/// generates and neural rendering. (Both are made on a queue of their own, behind the end.)
pub(super) fn wanted() -> bool {
    (rays() || plain()) && !super::sides::before("overlap")
}

/// With Ray Reconstruction. That fills the card's units for computing for so long that the title's own work on its compute queues is not to be there as
/// well ([`would_be`]).
pub(super) fn rays() -> bool {
    super::rr::on() && configured()
}

/// With DLSS alone. It takes 1 to 3 ms, and what comes behind it (light that spreads, the colours, the interface, the window's own size) about as long
/// again: all of that only stood in the engine's queue, while the next frame's surfaces were ready to be drawn. It leaves room beside it, so the title
/// keeps its compute queues. `LARP_PC_RENDER_OVERLAP_PLAIN=0`: the engine's queue does it, as before 2.3.5; `alone`: the title gives its queues up.
///
/// Neural rendering goes behind the end the same way as with Ray Reconstruction ([`has_room_for_neural`]). Until 2.4.2 the end went back into the
/// engine's queue as soon as it was asked for without rays: the 1.3 to 1.7 ms of it stood in front of the next frame again, besides the model.
pub(super) fn plain() -> bool {
    !super::rr::on()
        && allowed()
        && with_plain() != Plain::Not
        && super::generate::asked().0 == 0
        && has_room_for_neural()
        && super::dlss::there()
        && super::upscaler::is_to_be_dlss()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Plain {
    Not,
    Beside,
    Alone,
}

impl Plain {
    fn of(value: Option<&str>) -> Plain {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("0" | "off" | "false" | "no") => Plain::Not,
            Some("alone") => Plain::Alone,
            _ => Plain::Beside,
        }
    }
}

fn with_plain() -> Plain {
    static ON: OnceLock<Plain> = OnceLock::new();
    *ON.get_or_init(|| Plain::of(std::env::var("LARP_PC_RENDER_OVERLAP_PLAIN").ok().as_deref()))
}

/// The settings alone. The screen needs this to choose its queue, so it must not depend on that queue already being ready.
fn configured() -> bool {
    let (each, who) = super::generate::asked();
    let generates = each == 0 || who == super::generate::Generator::Dlss && with_generated() && super::screen::makes_beside();
    allowed() && super::rr::asked() && !super::rr::out_of_reach() && generates && has_room_for_neural()
}

/// Nobody asked for neural rendering, or it has a queue of its own behind the end, which the window then waits for: the engine's goes on.
fn has_room_for_neural() -> bool {
    !super::neural::asked() || with_neural() && super::screen::makes_beside()
}

/// Should the title give up its compute queue? Recording threads are fixed before NGX even probes the driver.
/// Keep the five-thread option open until a DLSS context and a compatible window actually exist. A Streamline
/// window belongs to the engine queue, so it cannot pass the recorder's checks (`ready` and `watches`).
pub(super) fn would_be() -> bool {
    static POLICY: OnceLock<bool> = OnceLock::new();
    if !*POLICY.get_or_init(|| is_on("LARP_PC_ASYNC_POLICY", true)) {
        return configured();
    }
    (rays() || with_plain() == Plain::Alone) && ready() && super::dlss::has_dlss() && watches()
}

/// The same by the settings alone, as it was asked before there was a policy.
pub(super) fn takes_the_queues() -> bool {
    rays() && !super::sides::before("overlap")
}

fn is_on(name: &str, by_itself: bool) -> bool {
    std::env::var(name).ok().map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()).map_or(by_itself, |v| !matches!(v.as_str(), "0" | "off" | "false" | "no"))
}

/// What a list is at is noted once in it, as far as [`Seen`] remembers, and not again for each draw that goes round the same few buffers. The tests
/// and waits are the same: they ask whether something is among what was noted, never how often. `LARP_PC_OVERLAP_ONCE=0`: as before 2.4.2. (Where
/// the log is to name every program that is at something, each is noted.)
#[inline]
pub(super) fn once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_OVERLAP_ONCE", true) && !says())
}

/// Keep all dependency tests and queue waits. Avoid locking for lists that cannot run ahead, republishing unchanged copies, making copies
/// while recorders wait to look one up, and new memory for what each frame's end says.
fn optimize() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_OVERLAP_OPT", true))
}

/// A list that only meets textures of the end waits for the last of the end's batches that was at them, not for the whole of it: the next frame looks
/// into one small picture that is made right behind Ray Reconstruction, and waited for the rest of the picture and what lies over it as well, up to
/// 2.7 ms. `LARP_PC_OVERLAP_PARTS=0`: as before.
pub(super) fn parts() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_OVERLAP_PARTS", true)) && !super::without::parts()
}

/// A list that only copies one texture into another may run in front of the end as well, and programs at the end get copies of what such a list reads.
/// (The engine keeps the depth for the next frame there. With that nobody at the end got a copy of it, and the next frame, which begins with the
/// depth, waited for all of Ray Reconstruction each time.) `LARP_PC_OVERLAP_COPIES=0`: as before.
pub(super) fn copies_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_OVERLAP_COPIES", true))
}

/// `LARP_PC_RENDER_OVERLAP_GENERATED=0`: not with generated pictures.
fn with_generated() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_RENDER_OVERLAP_GENERATED", true))
}

/// `LARP_PC_RENDER_OVERLAP_NEURAL=0`: not with neural rendering.
fn with_neural() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LARP_PC_RENDER_OVERLAP_NEURAL", true))
}

/// Lists are to say what they touch. (Where the window's buffers are Streamline's, which belong to the engine's queue, nothing runs beside it.)
#[inline]
pub(super) fn watches() -> bool {
    wanted() && !super::streamline::has_window() && !super::listing::on()
}

/// A program is to read a copy that cannot be shown the way the texture is.
#[cold]
pub(super) fn cannot_show(texture: u32, program: u64, words: &str) {
    static SAID: Mutex<Option<HashSet<(u32, u64)>>> = Mutex::new(None);
    let mut said = held(&SAID);
    let said = said.get_or_insert_default();
    if said.len() < 64 && said.insert((texture, program)) {
        tracing::info!("PC renderer: texture {texture} has a copy that {program:016x} cannot be shown: {words}");
    }
}

/// `LARP_PC_RENDER_RUNS_ON=0`: the engine's thread that begins a frame waits for the end of the one before the last too.
pub(super) fn runs_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_RENDER_RUNS_ON").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no")))
}

/// The last frame's end ran beside this one: programs may read copies.
static LIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn live() -> bool {
    LIVE.load(Relaxed)
}

pub(super) fn lives(on: bool) {
    LIVE.store(on, Relaxed);
}

/// The window's buffers belong to the queue the end runs on: else there is no end beside the next frame.
static READY: AtomicBool = AtomicBool::new(false);

pub(super) fn ready() -> bool {
    READY.load(Relaxed)
}

pub(super) fn is_ready(on: bool) {
    READY.store(on, Relaxed);
}

/// The queue the end runs on, which is the window's.
static QUEUE: Mutex<Option<(usize, ID3D12CommandQueue, TwinLists)>> = Mutex::new(None);

pub(super) fn has_queue(device: &ID3D12Device, queue: &ID3D12CommandQueue, lists: TwinLists) {
    // (The queue that was there may go with this, but not under the lock.)
    let before = held(&QUEUE).replace((device.as_raw() as usize, queue.clone(), lists));
    drop(before);
}

pub(super) fn queue(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    held(&QUEUE).as_ref().filter(|q| allowed() && q.0 == device.as_raw() as usize).map(|q| q.1.clone())
}

// ---------------------------------------------------------------------------
// What a list touches
// ---------------------------------------------------------------------------

/// Ray Reconstruction, among the programs that read textures.
pub(super) const RAYS: u64 = 1;

/// What reads a texture.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum By {
    /// A program, by a view it is given: that can show a copy.
    View(u64),
    /// A program that is given the view's number in a table: the number can be a copy's.
    Word(u64),
    /// A program that is given the number of a view that shows the texture another way.
    Half(u64),
    /// Draws are tested against it.
    Test,
    /// It is copied, or shown.
    Copy,
    /// Work of our own.
    Ours,
}

/// A view of a copy that a program was given in place of the texture.
pub(super) struct Instead {
    pub(super) tex: Arc<Tex>,
    pub(super) twin: Arc<Twin>,
    pub(super) program: u64,
    /// Where the view is, and how it shows the texture.
    pub(super) at: D3D12_CPU_DESCRIPTOR_HANDLE,
    pub(super) words: [u32; 10],
}

// SAFETY: a place in a heap of ours, and a texture.
unsafe impl Send for Instead {}

impl Instead {
    /// The view shows the texture itself after all. (Lists read it when they run: tables of ours may change until then.)
    fn shows_itself(&self, device: &ID3D12Device) {
        let desc = as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&self.words);
        // SAFETY: a view of a live texture in our own heap, in a place no list that was sent reads.
        unsafe { device.CreateShaderResourceView(&self.tex.resource, Some(&desc), self.at) };
    }
}

/// Bytes on the card, from and to, and the program that is at them.
pub(super) type Bytes = [u64; 3];

/// The bytes and textures a list was last seen to read, each in a place that its address or number gives: a place holds the latest one alone. A draw
/// has its indices, several streams and a table or two, and the next one the same: compared with the last note only, all of them were new each time.
#[derive(Default)]
pub(super) struct Seen {
    bytes: [Bytes; 32],
    textures: [Option<(u32, By)>; 16],
}

impl Seen {
    /// Whether these were noted before; they are from now on.
    #[inline]
    fn has_bytes(&mut self, bytes: Bytes) -> bool {
        // (Most buffers begin on 16 bytes or more, and several of them in one granule.)
        let at = (bytes[0] >> 4 ^ bytes[0] >> 11 ^ bytes[0] >> 18 ^ bytes[2]) as usize % self.bytes.len();
        std::mem::replace(&mut self.bytes[at], bytes) == bytes
    }

    #[inline]
    fn has_texture(&mut self, texture: u32, by: By) -> bool {
        // (Two programs that take turns with one texture have a place each.)
        let program = match by {
            By::View(p) | By::Word(p) | By::Half(p) => p,
            By::Test | By::Copy | By::Ours => 0,
        };
        let at = (u64::from(texture) ^ program ^ program >> 7) as usize % self.textures.len();
        self.textures[at].replace((texture, by)) == Some((texture, by))
    }
}

/// What a list reads and writes, as far as another queue has to know. (Not the constants: each frame has its own. Nor textures of the files.)
#[derive(Default)]
pub(crate) struct Touch {
    /// Textures by their numbers.
    pub(super) reads: Vec<(u32, By)>,
    pub(super) writes: Vec<u32>,
    /// So many of those are copied into, and nothing else.
    pub(super) copied_to: usize,
    pub(super) bytes_read: Vec<Bytes>,
    pub(super) bytes_written: Vec<Bytes>,
    /// Who is at it (0: nobody's program).
    pub(super) program: u64,
    pub(super) instead: Vec<Instead>,
    /// Work of our own is in it, whose textures nobody tells of.
    pub(super) ours: bool,
    /// A program looks views up by numbers of its own.
    pub(super) looks_up: bool,
    /// Tables whose views are noted, each for the programs that asked.
    pub(super) stamps: Set<(u64, usize)>,
    /// The copies made just before it, if it is the one the end begins with.
    pub(super) copied: Vec<Arc<Twin>>,
    /// It writes the light's measure ([`Light`]).
    pub(super) later: Option<Later>,
    /// A program was at some bytes; and the card writes what its clock says or what was asked of it: the place in the frame counts.
    pub(super) programs: bool,
    pub(super) asks: bool,
    /// It wrote data of the frame's own ([`FRAMES`]), or copied from there.
    pub(super) wrote_own: bool,
    pub(super) copied_own: bool,
    /// It is at the engine's frame heaps, which have fewer turns than there are frames on their way ([`End::is_apart`]).
    pub(super) heaps: bool,
    pub(super) heaps_by: (u64, u64, u64),
    pub(super) seen: Seen,
}

/// Where the engine's block for its frames' data lies on the card, and how long it is. What a frame has there is its own: the engine gives a place to
/// another frame when the card is through with the first.
/// (In front, up to the third of these, are its pages. Up to the fourth come frame heaps with one or two turns.)
static FRAMES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Optional second contiguous GPU VA span when the arena crosses a `STEP` window boundary: `[va, len]`.
static FRAMES_SECOND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static THREE_TURNS: AtomicBool = AtomicBool::new(false);

/// The frame heaps the processor reads too have three turns each ([`super::engine::three_turns`]). It is said before the block is there.
pub(super) fn has_three_turns() {
    THREE_TURNS.store(true, Relaxed);
}

/// `pages`: the bytes of its pages. `read`: how much lies before the heaps the processor reads too.
pub(super) fn frames_data(va: u64, len: u64, pages: u64, read: u64) {
    frames_data_span(va, len, 0, 0, pages, read);
}

/// Records the frame-data arena across one or two contiguous GPU VA spans (when it crosses a 2 GiB window boundary).
pub(super) fn frames_data_span(va: u64, first_len: u64, second_va: u64, second_len: u64, pages: u64, read: u64) {
    let total = first_len + second_len;
    let few = if THREE_TURNS.load(Relaxed) { read } else { total };
    for (one, now) in FRAMES.iter().zip([va, first_len, pages, few]) {
        one.store(now, Relaxed);
    }
    FRAMES_SECOND[0].store(second_va, Relaxed);
    FRAMES_SECOND[1].store(second_len, Relaxed);
}

/// Offset into the frame-data arena if `va` lies in either recorded GPU VA span.
fn frame_place(va: u64) -> Option<u64> {
    let first_len = FRAMES[1].load(Relaxed);
    let first = va.wrapping_sub(FRAMES[0].load(Relaxed));
    if first < first_len {
        return Some(first);
    }
    let second_len = FRAMES_SECOND[1].load(Relaxed);
    if second_len != 0 {
        let second = va.wrapping_sub(FRAMES_SECOND[0].load(Relaxed));
        if second < second_len {
            return Some(first_len + second);
        }
    }
    None
}

impl Touch {
    pub(super) fn bytes(&mut self, va: u64, len: u64, written: bool) {
        super::bus::named(self.program, va, len, written);
        let place = frame_place(va);
        let own = place.is_some();
        if let Some(place) = place
            && (FRAMES[2].load(Relaxed)..FRAMES[3].load(Relaxed)).contains(&place)
        {
            self.heaps = true;
            self.heaps_by = (self.program, place, len);
        }
        self.programs |= self.program != 0;
        self.wrote_own |= own && written;
        self.copied_own |= own && !written && self.program == 0;
        if va != 0 && len != 0 && !own {
            if !written && once() && self.seen.has_bytes([va, va + len, self.program]) {
                return;
            }
            let all = if written { &mut self.bytes_written } else { &mut self.bytes_read };
            // (Draws in a row use the same ones.)
            if all.last() != Some(&[va, va + len, self.program]) {
                all.push([va, va + len, self.program]);
            }
        }
    }

    /// No program and no work of our own was in it so far.
    fn is_plain(&self) -> bool {
        let copied = if copies_ahead() { self.copied_to } else { 0 };
        !self.programs && !self.ours && !self.looks_up && self.writes.len() == copied && self.instead.is_empty() && self.later.is_none() && self.reads.iter().all(|r| r.1 == By::Copy)
    }

    /// Only a rejection is final here. A candidate still needs the locked end's texture, byte and frame-heap checks. Diagnostics also
    /// want to see rejected lists, so leave them on the full path.
    pub(super) fn may_go_ahead(&self) -> bool {
        !optimize() || self.is_plain() || says()
    }

    /// There are only copies in it, or only the card's clock (`asks`) and the like: the other of the two is to go into another list, for one that does
    /// nothing but copy may run in front of the end of a frame ([`End::leaves_alone`]).
    pub(super) fn is_all(&self, asks: bool) -> bool {
        self.is_plain() && if asks { self.asks } else { !self.asks && !(self.reads.is_empty() && self.bytes_read.is_empty()) }
    }

    /// A texture is copied into.
    pub(super) fn copies_into(&mut self, texture: u32) {
        self.writes.push(texture);
        self.copied_to += 1;
    }

    pub(super) fn reads(&mut self, texture: u32, by: By) {
        if once() && self.seen.has_texture(texture, by) {
            return;
        }
        if !self.reads.ends_with(&[(texture, by)]) {
            self.reads.push((texture, by));
        }
    }
}

/// Why a list has to wait for the end.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Why {
    /// It did not say what it touches, or the end did not.
    Unsaid,
    /// Something of our own.
    Ours,
    /// It writes a texture that is read at the end.
    Writes { texture: u32, by: By },
    /// It reads a texture the end writes.
    Reads { texture: u32, by: By },
    /// Both write the texture.
    Both { texture: u32 },
    /// Bytes at this address, so many: `last` is at them in the end, and `program` in the list at so many.
    Bytes { at: u64, len: u64, last: u64, program: u64, of: u64 },
    /// Structures for rays.
    Structures,
}

/// What the end of a frame touches, for those who come behind it.
#[derive(Default)]
pub(super) struct End {
    reads: Map<u32, Vec<By>>,
    writes: Set<u32>,
    /// By texture, the signals of the end's queue behind the last list that was at it and behind the last that wrote it.
    behind: Map<u32, [u64; 2]>,
    bytes_read: Vec<Bytes>,
    bytes_written: Vec<Bytes>,
    /// Where the bytes of both, and those written, lie: by far most of what a list is at lies elsewhere, and is known to in no time.
    at_all: Spans,
    at_written: Spans,
    unsaid: bool,
    pub(super) traces: bool,
    /// It wrote data of the frame's own.
    wrote_own: bool,
    /// Something in it is at the engine's frame heaps, or hands the processor an answer.
    heaps: bool,
    hands_over: bool,
    /// Keep the allocation's identity until begin(), even if the compute
    /// fence has already landed and a new copy replaces the old one.
    copied: Map<usize, Weak<Twin>>,
    /// What was written since it was over.
    since: Set<u32>,
    /// What lists wrote that went in front of it: the copies made just before are older than that.
    before: Set<u32>,
    /// Memory of the ends before, for `reads` and for what is told of the next one ([`Self::tells`]).
    spare: Vec<Vec<By>>,
    told: Vec<u32>,
}

/// Which side of the present a list is on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Side {
    /// It is of the end.
    End,
    /// It comes after an end that ran beside.
    After,
    /// Neither: nothing runs beside anything, or it is on another queue.
    Neither,
}

fn meet(a: Bytes, b: Bytes) -> bool {
    a[0] < b[1] && b[0] < a[1]
}

/// Stretches of the card's memory, from and to, in their order and apart from each other.
#[derive(Default)]
struct Spans(Vec<[u64; 2]>);

impl Spans {
    fn add(&mut self, [from, to, _]: Bytes) {
        // (Those that it meets or touches become one with it.)
        let first = self.0.partition_point(|s| s[1] < from);
        let behind = first + self.0[first..].partition_point(|s| s[0] <= to);
        let one = self.0[first..behind].iter().fold([from, to], |one, s| [one[0].min(s[0]), one[1].max(s[1])]);
        self.0.splice(first..behind, [one]);
    }

    fn meet(&self, [from, to, _]: Bytes) -> bool {
        self.0.get(self.0.partition_point(|s| s[1] <= from)).is_some_and(|s| s[0] < to)
    }
}

impl End {
    pub(super) fn begin(&mut self) {
        if optimize() {
            self.spare.extend(self.reads.drain().map(|(_, mut by)| {
                by.clear();
                by
            }));
        } else {
            self.reads.clear();
        }
        self.writes.clear();
        self.behind.clear();
        self.bytes_read.clear();
        self.bytes_written.clear();
        self.at_all.0.clear();
        self.at_written.0.clear();
        self.copied.clear();
        self.since.clear();
        self.before.clear();
        (self.unsaid, self.traces, self.wrote_own, self.heaps, self.hands_over) = (false, false, false, false, false);
    }

    pub(super) fn copied(&mut self, twins: &[Arc<Twin>]) {
        self.copied.extend(twins.iter().map(|t| (Arc::as_ptr(t) as usize, Arc::downgrade(t))));
    }

    /// Restore stale views and return all their owners to the submitting pair.
    /// D3D12 does not keep either resource alive for a recorded descriptor.
    pub(super) fn sorts_out(&self, device: &ID3D12Device, touch: &mut Touch, side: Side) -> (u64, Vec<Instead>) {
        let mut anew = 0;
        let views = std::mem::take(&mut touch.instead);
        for i in &views {
            let id = i.tex.id;
            let of_now = self.copied.contains_key(&(Arc::as_ptr(&i.twin) as usize))
                && !touch.writes.contains(&id)
                && match side {
                    Side::End => !i.twin.late && !self.writes.contains(&id) && !self.before.contains(&id),
                    Side::After => i.twin.late && !self.since.contains(&id) && super::quiet::may_be_late(i.program),
                    Side::Neither => false,
                };
            if !of_now {
                i.shows_itself(device);
                touch.reads(id, By::View(i.program));
                anew += 1;
            }
        }
        (anew, views)
    }

    /// The list goes in front of the end.
    pub(super) fn went_ahead(&mut self, touch: Option<&Touch>) {
        self.before.extend(touch.iter().flat_map(|t| &t.writes));
    }

    /// A list behind the end wrote these.
    pub(super) fn wrote_since(&mut self, touch: Option<&Touch>) {
        self.since.extend(touch.iter().flat_map(|t| &t.writes));
    }

    /// The list is of the end, and `signal` is the next of its queue behind it.
    pub(super) fn add(&mut self, touch: Option<&Touch>, signal: u64) {
        let Some(t) = touch.filter(|t| !t.looks_up) else {
            self.unsaid = true;
            return;
        };
        if parts() {
            for (texture, _) in &t.reads {
                self.behind.entry(*texture).or_default()[0] = signal;
            }
            for texture in &t.writes {
                self.behind.insert(*texture, [signal; 2]);
            }
        }
        // (Work of our own at the end is on textures that nobody else has, or that the present tells of.)
        for &(texture, by) in &t.reads {
            let of = self.reads.entry(texture).or_insert_with(|| self.spare.pop().unwrap_or_default());
            if !of.contains(&by) {
                of.push(by);
            }
        }
        self.wrote_own |= t.wrote_own;
        self.heaps |= t.heaps;
        self.hands_over |= t.asks || t.bytes_written.iter().any(|b| b[2] == 0);
        if says() && (t.heaps || t.asks || t.bytes_written.iter().any(|b| b[2] == 0)) {
            static SAID: AtomicU64 = AtomicU64::new(0);
            let n = SAID.fetch_add(1, Relaxed);
            if n < 60 || n % 1000 < 8 {
                let written: Vec<_> = t.bytes_written.iter().filter(|b| b[2] == 0).map(|b| format!("{:x}+{:x}", b[0], b[1] - b[0])).collect();
                tracing::info!("PC renderer: at the end of a frame: the next but one waits for a list: heaps {:x?}, the clock {}, written {written:?}", t.heaps_by, t.asks);
            }
        }
        self.writes.extend(&t.writes);
        self.bytes_read.extend(&t.bytes_read);
        self.bytes_written.extend(&t.bytes_written);
        t.bytes_read.iter().chain(&t.bytes_written).for_each(|b| self.at_all.add(*b));
        t.bytes_written.iter().for_each(|b| self.at_written.add(*b));
    }

    /// The list only copies, and the end was at nothing it is at so far: it can go in front of the end.
    pub(super) fn leaves_alone(&self, touch: &Touch) -> bool {
        self.keeps_behind(touch).is_none()
    }

    /// Why that list has to stay behind the end.
    fn keeps_behind(&self, touch: &Touch) -> Option<&'static str> {
        let apart = |t: &u32| !self.writes.contains(t) && !self.reads.contains_key(t);
        // (A clock that is read behind the end stands for the whole frame, one in front of it for as much: the next one begins there.)
        let copies = !(touch.reads.is_empty() && touch.bytes_read.is_empty());
        let whys = [
            (!touch.is_plain(), "it does not only copy"),
            (touch.asks && copies, "the card's clock is in it"),
            (!touch.asks && !copies, "it does not say what it is for"),
            (self.wrote_own && touch.copied_own, "it copies the frame's own data"),
            (!touch.reads.iter().all(|r| apart(&r.0)), "the end was at a texture it copies"),
        ];
        let why = whys.iter().find(|w| w.0).map(|w| w.1).or_else(|| (!self.meets(Some(touch)).is_empty()).then_some("the end was at bytes of it"));
        if why.is_some() && says() && touch.bytes_read.iter().any(|b| b[2] == 0) {
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Relaxed) < 60 {
                tracing::info!("PC renderer: at the end of a frame: copies of {:x?} and {:x?} to {:x?} stay behind it: {why:?}", touch.reads, touch.bytes_read, touch.bytes_written);
            }
        }
        why
    }

    /// The frame's end is over: what it was at is known to those who record the next ([`at_an_end`]).
    pub(super) fn tells(&mut self) {
        let mut now = std::mem::take(&mut self.told);
        self.is_at(&mut now);
        // (Who records waits for no more than this. The one before it is the memory for the next.)
        std::mem::swap(&mut *AT_AN_END.write().unwrap_or_else(|e| e.into_inner()), &mut now);
        if optimize() {
            self.told = now;
        }
    }

    /// Textures it writes, and those it does more with than copy them, in their order.
    fn is_at(&self, all: &mut Vec<u32>) {
        all.clear();
        all.extend(self.reads.iter().filter(|(_, by)| by.iter().any(|by| *by != By::Copy)).map(|(t, _)| *t));
        all.extend(&self.writes);
        all.sort_unstable();
        all.dedup();
    }

    /// What all of these are over with, if that is known: the signal of the end's queue behind the last list they are about. `None`: the whole end.
    pub(super) fn until(&self, whys: &[Why]) -> Option<u64> {
        let behind = |texture: u32, of: usize| self.behind.get(&texture).map(|b| b[of]).filter(|n| *n != 0);
        whys.iter().try_fold(0, |last, why| {
            let of = match *why {
                Why::Reads { texture, .. } => behind(texture, 1),
                Why::Writes { texture, .. } | Why::Both { texture } => behind(texture, 0),
                _ => None,
            };
            of.map(|n| last.max(n))
        })
    }

    /// The window shows it, in front of that signal of the end's queue.
    pub(super) fn read(&mut self, texture: u32, signal: u64) {
        if parts() {
            self.behind.entry(texture).or_default()[0] = signal;
        }
        self.reads.entry(texture).or_insert_with(|| self.spare.pop().unwrap_or_default()).push(By::Copy);
    }

    pub(super) fn is_unsaid(&self) -> bool {
        self.unsaid
    }

    /// Whether the engine may begin the next frame but one while this end still runs. On the console it waits until the card is done with all of the
    /// frame before the last, for of some memory there are only two: the first and the last of its frame heaps, and what it reads of the card's answers.
    /// So those must be no concern of the end's. Its pages for constants each say themselves when the card is done with them, all else there is three
    /// times or for longer, and by then the end is over: the next one waits for it.
    pub(super) fn is_apart(&self) -> bool {
        !self.unsaid && !self.heaps && !self.hands_over
    }

    /// All that stands between the end and a list that would run beside it.
    pub(super) fn meets(&self, touch: Option<&Touch>) -> Vec<Why> {
        let Some(t) = touch.filter(|t| !self.unsaid && !t.looks_up) else { return vec![Why::Unsaid] };
        let mut whys = Vec::new();
        if t.ours {
            whys.push(Why::Ours);
        }
        for &texture in &t.writes {
            if self.writes.contains(&texture) {
                whys.push(Why::Both { texture });
            } else if let Some(all) = self.reads.get(&texture) {
                whys.extend(all.iter().map(|&by| Why::Writes { texture, by }));
            }
        }
        whys.extend(t.reads.iter().filter(|(texture, _)| self.writes.contains(texture)).map(|&(texture, by)| Why::Reads { texture, by }));
        for w in t.bytes_written.iter().filter(|w| self.at_all.meet(**w)) {
            if let Some(met) = self.bytes_written.iter().chain(&self.bytes_read).find(|e| meet(**e, *w)) {
                whys.push(Why::Bytes { at: met[0], len: met[1] - met[0], last: met[2], program: w[2], of: w[1] - w[0] });
            }
        }
        for r in t.bytes_read.iter().filter(|r| r[1] - r[0] < WIDE && self.at_written.meet(**r)) {
            if let Some(met) = self.bytes_written.iter().find(|e| meet(**e, *r)) {
                whys.push(Why::Bytes { at: met[0], len: met[1] - met[0], last: met[2], program: r[2], of: r[1] - r[0] });
            }
        }
        whys
    }
}

/// What the last frame's end was at, in order.
static AT_AN_END: RwLock<Vec<u32>> = RwLock::new(Vec::new());

/// Those of the textures that the end of a frame reads or writes, going by the last one, and the others in front of them.
pub(super) fn at_an_end(textures: Vec<Arc<Tex>>) -> [Vec<Arc<Tex>>; 2] {
    let at = AT_AN_END.read().unwrap_or_else(|e| e.into_inner());
    apart(&at, textures, |t| t.id)
}

/// Those that are not in `at`, which is in order, and those that are.
fn apart<T>(at: &[u32], mut all: Vec<T>, id: impl Fn(&T) -> u32) -> [Vec<T>; 2] {
    let at_it = all.extract_if(.., |t| at.binary_search(&id(t)).is_ok()).collect();
    [all, at_it]
}

// ---------------------------------------------------------------------------
// The light's measure
// ---------------------------------------------------------------------------

/// The program that measures at the end of a frame how bright the next is to be shown: sixteen bytes. There are two places for them. It takes the last
/// ones from one place, brings them closer to what the picture says and writes the other; the frame after that the other way round.
pub(super) const MEASURES: u64 = 0x3fe8_21a8_916a_4564;
const MEASURE: u64 = 16;

/// Where a list writes the measure.
pub(super) struct Later {
    pub(super) address: u64,
    pub(super) buffers: Weak<super::buffers::Buffers>,
    pub(super) buffer: ID3D12Resource,
    pub(super) from: u64,
    /// The card's address, as in [`Bytes`].
    pub(super) va: u64,
    /// The view it writes through: its place in the run, and in the heap.
    pub(super) place: u32,
    pub(super) at: D3D12_CPU_DESCRIPTOR_HANDLE,
}

// SAFETY: a place in a heap of ours, and a buffer.
unsafe impl Send for Later {}

/// A list with some copies, made where lists are sent.
struct Small {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList7,
    fence: ID3D12Fence,
    n: u64,
}

struct MeasurePlace {
    buffer: ID3D12Resource,
    from: u64,
    va: u64,
    address: u64,
    buffers: Weak<super::buffers::Buffers>,
}

/// Nearly every draw of the next frame can read the measure, and would wait for the end that writes it. So the end writes it into memory of ours, and
/// just before the next end begins, when the frame's draws are through, it is brought to its place. Until then those draws find there what it had
/// before. (As the title has it their measure is one frame newer than that of the lights, of everything behind them and of the frame's end, which all
/// read the other place. Now it is one frame older than theirs. The eye takes some hundred frames to get used to other light, and where the picture
/// changes at once no end runs beside the next frame.)
#[derive(Default)]
pub(super) struct Light {
    own: Option<ID3D12Resource>,
    places: [Option<MeasurePlace>; 2],
    /// Which place has the last one,
    latest: usize,
    /// or will have it: it lies in our own memory.
    pending: bool,
    /// An end is running that may leave it there.
    ready: bool,
    lists: Vec<Small>,
}

impl Light {
    /// An end is about to begin, and this queue has done all that was in front of it.
    pub(super) fn before(&mut self, device: &ID3D12Device, queue: &ID3D12CommandQueue) {
        self.ready = false;
        if self.places.iter().all(Option::is_some) {
            self.ready = self.copies(device, queue).inspect_err(|why| tracing::error!("PC renderer: the light's measure: {why}")).is_ok();
        }
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending
    }

    /// The measure goes to its place now: behind what this queue did.
    pub(super) fn settles(&mut self, device: &ID3D12Device, queue: &ID3D12CommandQueue) {
        if self.pending
            && let Err(why) = self.copies(device, queue)
        {
            tracing::error!("PC renderer: the light's measure: {why}");
        }
    }

    /// A list of the end is about to go that writes it: into our own memory, if that is to be.
    pub(super) fn leaves(&mut self, device: &ID3D12Device, later: &Later) -> bool {
        let other = 1 - self.latest;
        if !self.ready || self.places[other].as_ref().is_none_or(|p| p.va != later.va) {
            return false;
        }
        let Some(own) = &self.own else { return false };
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT(39),
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: (MEASURE / 4) as u32, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
            },
        };
        // SAFETY: a view of a live buffer in our own heap, in a place no list that was sent reads.
        unsafe { device.CreateUnorderedAccessView(own, None, Some(&desc), later.at) };
        (self.latest, self.pending, self.ready) = (other, true, false);
        true
    }

    /// The list writes it in its place.
    pub(super) fn wrote(&mut self, later: &Later) {
        let which = match self.places.iter().position(|p| p.as_ref().is_some_and(|p| p.va == later.va)) {
            Some(which) => which,
            None => {
                let which = 1 - self.latest;
                self.places[which] = Some(MeasurePlace {
                    buffer: later.buffer.clone(), from: later.from, va: later.va,
                    address: later.address, buffers: later.buffers.clone(),
                });
                which
            }
        };
        (self.latest, self.pending, self.ready) = (which, false, false);
    }

    fn copies(&mut self, device: &ID3D12Device, queue: &ID3D12CommandQueue) -> Result<(), String> {
        let own = match &self.own {
            Some(own) => own.clone(),
            None => {
                let own = sixteen(device)?;
                self.own = Some(own.clone());
                own
            }
        };
        if !self.pending {
            return Ok(());
        }
        let Some(latest) = &self.places[self.latest] else { return Err("it has no place".into()) };
        // SAFETY: a list of ours that the card is through with; ranges of sixteen bytes that the title's views showed; everything waits for everything.
        unsafe {
            let through = |s: &Small| s.fence.GetCompletedValue() >= s.n;
            let i = match self.lists.iter().position(through) {
                Some(i) => {
                    self.lists[i].allocator.Reset().map_err(err("the allocator"))?;
                    self.lists[i].list.Reset(&self.lists[i].allocator, None).map_err(err("the list"))?;
                    i
                }
                None => {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(err("an allocator"))?;
                    let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).map_err(err("a list"))?;
                    self.lists.push(Small { allocator, list, fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence"))?, n: 0 });
                    self.lists.len() - 1
                }
            };
            let small = &mut self.lists[i];
            super::rays::barrier(&small.list);
            if let Some(buffers) = latest.buffers.upgrade() {
                buffers.invalidate(latest.address, MEASURE);
            }
            small.list.CopyBufferRegion(&latest.buffer, latest.from, &own, 0, MEASURE);
            super::rays::barrier(&small.list);
            small.list.Close().map_err(err("the list's end"))?;
            queue.ExecuteCommandLists(&[Some(small.list.cast().map_err(err("the list"))?)]);
            small.n += 1;
            queue.Signal(&small.fence, small.n).map_err(err("a signal"))?;
        }
        self.pending = false;
        Ok(())
    }
}

fn sixteen(device: &ID3D12Device) -> Result<ID3D12Resource, String> {
    let device: ID3D12Device10 = device.cast().map_err(err("a device with layouts"))?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 256,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_UNDEFINED, None, None, None, &mut made) }
        .map_err(err("memory for it"))?;
    made.ok_or_else(|| "no memory for it".into())
}

// ---------------------------------------------------------------------------
// Copies
// ---------------------------------------------------------------------------

pub(super) struct Twin {
    pub(super) of: Weak<Tex>,
    pub(super) twin: ID3D12Resource,
    bytes: u64,
    /// The next frame's programs read it, not the end's.
    pub(super) late: bool,
}

/// Shared by all snapshots that can still hand this copy to a recorder.
/// Pruning, replacing or dropping a snapshot retires the copy exactly once,
/// after the last possible lookup, even if the recorder kept an old generation.
struct Published {
    copy: Arc<Twin>,
    lists: TwinLists,
}

impl Drop for Published {
    fn drop(&mut self) {
        self.lists.retire(&self.copy);
    }
}

/// The copies there are, and who reads them. Made anew when something is added.
#[derive(Clone, Default)]
pub(super) struct Known {
    twins: Map<u32, Arc<Published>>,
    readers: Set<(u32, u64)>,
}

impl Known {
    #[cfg(test)]
    pub(super) fn for_test(device: &ID3D12Device, tex: &Arc<Tex>, lists: TwinLists) -> Self {
        let copy = Arc::new(Twin { of: Arc::downgrade(tex), twin: like(device, tex).unwrap(), bytes: tex.bytes, late: false });
        Self { twins: Map::from_iter([(tex.id, Arc::new(Published { copy, lists }))]), readers: Set::from_iter([(tex.id, RAYS)]) }
    }

    fn has_orphans(&self) -> bool {
        self.twins.values().any(|t| t.copy.of.strong_count() == 0)
    }

    /// Remove the lookups immediately. The caller drops what comes back, but after its locks: Published::drop takes the lists' and hands
    /// the resource to the outstanding ones, whose fences can complete in any order. (Lists that begin until then keep it too.)
    #[must_use = "dropped where a lock is held, it takes another"]
    fn discard_orphans(&mut self) -> Vec<Arc<Published>> {
        let gone: Vec<_> = self.twins.extract_if(|_, t| t.copy.of.strong_count() == 0).map(|(_, t)| t).collect();
        if !gone.is_empty() {
            self.readers.retain(|r| self.twins.contains_key(&r.0));
        }
        gone
    }

    pub(super) fn twin(&self, texture: u32, program: u64) -> Option<&Arc<Twin>> {
        self.twins.get(&texture).filter(|_| self.readers.contains(&(texture, program))).map(|t| &t.copy)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.twins.is_empty()
    }

    /// There is a copy of it for the end's programs.
    pub(super) fn has(&self, texture: u32) -> bool {
        self.twins.get(&texture).is_some_and(|t| !t.copy.late)
    }

    /// How many of a texture's planes anybody reads a copy of: Ray Reconstruction takes the depth and leaves the stencil.
    fn planes(&self, tex: &Tex) -> u32 {
        if self.is_for_rays(tex.id) && !super::sides::before("depth") { 1 } else { tex.planes }
    }

    /// Whether Ray Reconstruction alone reads the copy of this texture.
    pub(super) fn is_for_rays(&self, texture: u32) -> bool {
        self.readers.iter().filter(|r| r.0 == texture).all(|r| r.1 == RAYS)
    }

    /// Those whose textures there are.
    pub(super) fn all(&self) -> Vec<(Arc<Tex>, Arc<Twin>)> {
        self.twins.values().filter_map(|t| Some((t.copy.of.upgrade()?, t.copy.clone()))).collect()
    }
}

static KNOWN: RwLock<Option<Arc<Known>>> = RwLock::new(None);
static VERSION: AtomicU64 = AtomicU64::new(1);
/// What is to be added, by whoever records next.
static MET: Mutex<Vec<(u32, u64, bool)>> = Mutex::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);
/// What there is no copy of to be had.
static NEVER: Mutex<Option<HashSet<(u32, u64)>>> = Mutex::new(None);

pub(super) fn known() -> Arc<Known> {
    current(&KNOWN)
}

fn current(known: &RwLock<Option<Arc<Known>>>) -> Arc<Known> {
    static NONE: OnceLock<Arc<Known>> = OnceLock::new();
    let there = known.read().unwrap_or_else(|e| e.into_inner()).clone();
    there.unwrap_or_else(|| NONE.get_or_init(Arc::default).clone())
}

/// Resizing need not teach us any new readers. Retire dead copies even then.
pub(crate) fn prune() {
    prune_known(&KNOWN, &VERSION);
}

pub(super) fn prune_known(known: &RwLock<Option<Arc<Known>>>, version: &AtomicU64) {
    if !known.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|k| k.has_orphans()) {
        return;
    }
    // A concurrent add may have already replaced the snapshot. Existing recorders
    // keep their own generation until they next check the version.
    let retired = {
        let mut state = known.write().unwrap_or_else(|e| e.into_inner());
        let Some(current) = state.as_mut().filter(|k| k.has_orphans()) else { return };
        let retired = Arc::make_mut(current).discard_orphans();
        version.fetch_add(1, AcqRel);
        retired
    };
    drop(retired);
}

/// What a new generation took the place of. It may hold the last share of a copy: to be dropped where no lock is held.
#[must_use = "dropped where a lock is held, it takes another"]
struct Retired {
    _known: [Option<Arc<Known>>; 2],
    _twins: Vec<Arc<Published>>,
}

/// The next generation, which `make` makes of the one there is (`None`: that one stays). `beside`: whoever looks a copy up meanwhile finds the one
/// there is, and need not wait until the card has memory for the next. Only one may be at this at a time; [`prune_known`] may come in between.
fn renew(known: &RwLock<Option<Arc<Known>>>, version: &AtomicU64, beside: bool, make: impl FnOnce(&Known) -> Option<Known>) -> Retired {
    let write = || known.write().unwrap_or_else(|e| e.into_inner());
    let state = (!beside).then(write);
    let old = match &state {
        Some(state) => state.as_ref().cloned().unwrap_or_default(),
        None => current(known),
    };
    let Some(mut now) = make(&old) else { return Retired { _known: [Some(old), None], _twins: Vec::new() } };
    let mut state = state.unwrap_or_else(write);
    // (Again: a texture may have gone since, and what was pruned meanwhile must not come back.)
    let gone = now.discard_orphans();
    let before = state.replace(Arc::new(now));
    version.fetch_add(1, AcqRel);
    drop(state);
    Retired { _known: [Some(old), before], _twins: gone }
}

/// The copies as of now, if they are others than those of `version`.
#[inline]
pub(super) fn known_since(version: &mut u64) -> Option<Arc<Known>> {
    let now = VERSION.load(Acquire);
    (std::mem::replace(version, now) != now).then(known)
}

/// The textures copies of which help with all of these, who reads them, and whether that is the next frame. `ahead`: where programs at the end read a
/// texture that is copied there too, copies for the programs are enough, for the list that copies it then goes in front ([`End::leaves_alone`]).
fn helps(whys: &[Why], ahead: bool) -> Option<Vec<(u32, u64, bool)>> {
    let of = |why: &Why| match *why {
        Why::Writes { texture, by: By::View(program) | By::Word(program) } => Some((texture, program, false)),
        Why::Reads { texture, by: By::View(program) } => Some((texture, program, true)),
        _ => None,
    };
    let programs = |t: u32| whys.iter().any(|w| matches!(*w, Why::Writes { texture, by: By::View(_) | By::Word(_) } if texture == t));
    let goes = |why: &&Why| ahead && matches!(**why, Why::Writes { texture, by: By::Copy } if programs(texture));
    whys.iter().filter(|w| !goes(w)).map(of).collect()
}

/// These stood in the way: from now on there are copies, if that is what helps with all of them.
pub(super) fn learn(whys: &[Why]) -> bool {
    let Some(all) = helps(whys, copies_ahead()) else { return false };
    let never = held(&NEVER);
    if all.iter().any(|(t, p, _)| never.as_ref().is_some_and(|n| n.contains(&(*t, *p)))) {
        return false;
    }
    drop(never);
    held(&MET).extend(all);
    ANY.store(true, Release);
    true
}

/// Makes the copies that were found missing. (Called where lists begin.)
#[inline]
pub(super) fn settle(device: &ID3D12Device, textures: &Textures) {
    if ANY.load(Acquire) {
        add(device, textures);
    }
    if says() {
        names(textures);
    }
}

#[cold]
fn add(device: &ID3D12Device, textures: &Textures) {
    static ADDS: Mutex<()> = Mutex::new(());
    let one_at_a_time = if optimize() {
        // Another recorder is at it. What was met since then stays noted, for a list that begins later.
        match ADDS.try_lock() {
            Ok(adds) => adds,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        }
    } else {
        held(&ADDS)
    };
    if !ANY.swap(false, AcqRel) {
        return;
    }
    let met = std::mem::take(&mut *held(&MET));
    let retired = renew(&KNOWN, &VERSION, optimize(), |old| with_met(device, textures, old, met));
    drop(one_at_a_time);
    drop(retired);
}

/// The copies there are and those that were found missing. `None`: they are all there.
fn with_met(device: &ID3D12Device, textures: &Textures, old: &Known, met: Vec<(u32, u64, bool)>) -> Option<Known> {
    // A wait to settle the light measure can leave no textures to learn. A descriptor restored to its original texture can also
    // report a reader we already know. Keep the version only if every reader and copy still matches, including the side of the present.
    if optimize() && !old.has_orphans() && met.iter().all(|&(texture, program, late)| old.twin(texture, program).is_some_and(|t| t.late == late)) {
        return None;
    }
    let mut now = old.clone();
    // (They make room here. The old generation still has them.)
    drop(now.discard_orphans());
    for (texture, program, late) in met {
        match one(device, textures, &now, (texture, program), late) {
            Ok(published) => {
                now.twins.entry(texture).or_insert_with(|| {
                    let twin = &published.copy;
                    tracing::info!(
                        "PC renderer: {} is copied for the end of the frame ({} bytes, read by {program:016x}{})",
                        twin.of.upgrade().map_or_else(String::new, |t| format!("texture {} of {}x{}", t.id, t.title.width, t.title.height)),
                        twin.bytes,
                        if late { " in the next frame" } else { "" }
                    );
                    published
                });
                now.readers.insert((texture, program));
            }
            Err(why) => {
                tracing::info!("PC renderer: the end of a frame waits for texture {texture}, which {program:016x} reads: {why}");
                held(&NEVER).get_or_insert_default().insert((texture, program));
            }
        }
    }
    Some(now)
}

fn one(device: &ID3D12Device, textures: &Textures, now: &Known, (texture, program): (u32, u64), late: bool) -> Result<Arc<Published>, String> {
    let tex = textures.numbered(texture).ok_or("it is gone")?;
    // SAFETY: plain queries.
    let (desc, info) = unsafe {
        let desc = tex.resource.GetDesc();
        (desc, device.GetResourceAllocationInfo(0, &[desc]))
    };
    // (One with a single number, or for a program that has no work: [`super::quiet`]. Who else reads the picture needs the one of now.)
    if late && (desc.Width, desc.Height, desc.DepthOrArraySize, desc.MipLevels) != (1, 1, 1, 1) && !super::quiet::watches(program) {
        return Err("a frame later it is another picture".into());
    }
    if let Some(there) = now.twins.get(&texture) {
        return if there.copy.late == late { Ok(there.clone()) } else { Err("both ends read it".into()) };
    }
    if desc.SampleDesc.Count != 1 || desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return Err("of its kind there are no copies".into());
    }
    let bytes = info.SizeInBytes;
    if now.twins.len() >= MANY || now.twins.values().map(|t| t.copy.bytes).sum::<u64>() + bytes > ROOM {
        return Err(format!("no room for {bytes} bytes more"));
    }
    let lists = held(&QUEUE).as_ref().filter(|q| q.0 == device.as_raw() as usize).ok_or("no overlap queue on this device")?.2.clone();
    let copy = Arc::new(Twin { of: Arc::downgrade(&tex), twin: like(device, &tex)?, bytes, late });
    Ok(Arc::new(Published { copy, lists }))
}

/// A texture like the other, at home.
fn like(device: &ID3D12Device, other: &Tex) -> Result<ID3D12Resource, String> {
    let device: ID3D12Device10 = device.cast().map_err(err("a device with layouts"))?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    // SAFETY: a plain query, a description made of its answer, and a plain creation.
    unsafe {
        let d = other.resource.GetDesc();
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: d.Dimension,
            Alignment: 0,
            Width: d.Width,
            Height: d.Height,
            DepthOrArraySize: d.DepthOrArraySize,
            MipLevels: d.MipLevels,
            Format: d.Format,
            SampleDesc: d.SampleDesc,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: d.Flags,
            ..Default::default()
        };
        let casts: Vec<_> = other.casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
        let casts = (!casts.is_empty()).then_some(&casts[..]);
        let mut made: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, casts, &mut made)
            .map_err(err("a copy of a texture"))?;
        made.ok_or_else(|| "no copy of a texture".into())
    }
}

/// Copies what is read of a texture into its twin; both are at home.
pub(super) fn copy(list: &ID3D12GraphicsCommandList7, known: &Known, tex: &Arc<Tex>, twin: &ID3D12Resource) {
    let published = &known.twins[&tex.id];
    debug_assert_eq!(&published.copy.twin, twin);
    published.lists.copied(list, tex, &published.copy);
    // SAFETY: a plain query.
    let desc = unsafe { twin.GetDesc() };
    let layers = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(desc.DepthOrArraySize) };
    for part in 0..u32::from(desc.MipLevels) * layers * known.planes(tex) {
        let place = |resource: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: it is there for the call; nobody counts it.
            pResource: unsafe { std::mem::transmute_copy(resource) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part },
        };
        // SAFETY: an open list of ours; two textures of one kind.
        unsafe { list.CopyTextureRegion(&place(twin), 0, 0, 0, &place(&tex.resource), None) };
    }
}

// ---------------------------------------------------------------------------
// The log's line
// ---------------------------------------------------------------------------

#[derive(Default)]
pub(super) struct Counts {
    pub(super) ends: AtomicU64,
    /// Nobody waited; the end was over by itself.
    pub(super) free: AtomicU64,
    pub(super) waited: AtomicU64,
    /// Lists that waited for a part of the end, and those whose part was over by then.
    pub(super) in_part: AtomicU64,
    pub(super) part_over: AtomicU64,
    pub(super) unsaid: AtomicU64,
    pub(super) shown_anew: AtomicU64,
    whys: Mutex<HashMap<String, u64>>,
    /// All reasons there are: how often, and in which list behind the present (the first, and all of them together).
    all: Mutex<HashMap<String, [u64; 3]>>,
}

impl Counts {
    pub(super) fn waits(&self, whys: &[Why]) {
        self.waited.fetch_add(1, Relaxed);
        if let Some(why) = whys.iter().find(|w| !matches!(w, Why::Writes { .. } | Why::Reads { .. })).or(whys.first()) {
            let why = format!("{why:x?}");
            let mut all = held(&self.whys);
            if all.len() < 64 || all.contains_key(&why) {
                *all.entry(why).or_default() += 1;
            }
        }
    }

    /// The `nth` list behind the present could not have run beside the end.
    pub(super) fn meets(&self, whys: &[Why], nth: u64) {
        let mut all = held(&self.all);
        for why in whys {
            let of = all.entry(format!("{why:x?}")).or_insert([0, u64::MAX, 0]);
            *of = [of[0] + 1, of[1].min(nth), of[2] + nth];
        }
    }

    /// For the log, the first ones first.
    pub(super) fn all(&self) -> Vec<String> {
        let all = std::mem::take(&mut *held(&self.all));
        let mut all: Vec<_> = all.into_iter().filter(|(_, n)| n[0] > 9).collect();
        all.sort_by_key(|(_, n)| n[2] / n[0]);
        all.iter().map(|(why, [n, first, sum])| format!("list {} ({first} at the earliest), {n} times: {why}", sum / n)).collect()
    }

    pub(super) fn line(&self) -> Option<String> {
        let n = |v: &AtomicU64| v.load(Relaxed);
        if n(&self.ends) == 0 {
            return None;
        }
        let mut whys: Vec<_> = held(&self.whys).iter().map(|(w, n)| (*n, w.clone())).collect();
        whys.sort_unstable_by(|a, b| b.cmp(a));
        whys.truncate(6);
        Some(format!(
            "; the end of {} frames ran beside the next one: a list waited for it {} times (most often {whys:?}), {} times it was over by then; for a part of it {} times, and {} times that was over; {} ends that did not say what they \
             touch, {} views of copies that showed the texture after all{}",
            n(&self.ends),
            n(&self.waited),
            n(&self.free),
            n(&self.in_part),
            n(&self.part_over),
            n(&self.unsaid),
            n(&self.shown_anew),
            super::quiet::line(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::By::View;
    use super::*;

    fn touch(reads: &[(u32, By)], writes: &[u32], read: &[Bytes], written: &[Bytes]) -> Touch {
        Touch { reads: reads.to_vec(), writes: writes.to_vec(), bytes_read: read.to_vec(), bytes_written: written.to_vec(), ..Default::default() }
    }

    #[test]
    fn dlss_alone_ends_beside_unless_it_is_told_not_to() {
        assert_eq!([None, Some(""), Some("1"), Some(" ON ")].map(Plain::of), [Plain::Beside; 4]);
        assert_eq!(["0", "off", " No "].map(|v| Plain::of(Some(v))), [Plain::Not; 3]);
        assert_eq!(Plain::of(Some("alone")), Plain::Alone);
    }

    #[test]
    fn a_list_waits_for_what_the_end_reads_or_writes_and_for_nothing_else() {
        let mut end = End::default();
        end.add(Some(&touch(&[(6, View(0x53bf)), (6, View(0x7aff)), (14, By::Test)], &[414], &[[0x1000, 0x1100, 8]], &[[0x2000, 0x2010, 9]])), 1);
        let meets = |t: &Touch| end.meets(Some(t));
        assert_eq!(meets(&touch(&[(6, View(1)), (14, By::Copy)], &[7], &[[0x1000, 0x1100, 0]], &[[0x1100, 0x1200, 0], [0x2010, 0x2020, 0]])), [], "both may read, and neighbours do not meet");
        assert_eq!(meets(&touch(&[], &[6], &[], &[])), [Why::Writes { texture: 6, by: View(0x53bf) }, Why::Writes { texture: 6, by: View(0x7aff) }]);
        assert_eq!(meets(&touch(&[(414, View(0x6a62))], &[], &[], &[])), [Why::Reads { texture: 414, by: View(0x6a62) }]);
        assert_eq!(meets(&touch(&[], &[414], &[], &[])), [Why::Both { texture: 414 }]);
        assert_eq!(meets(&touch(&[], &[], &[], &[[0x10f0, 0x1200, 5]])), [Why::Bytes { at: 0x1000, len: 0x100, last: 8, program: 5, of: 0x110 }]);
        assert_eq!(meets(&touch(&[], &[], &[[0x200f, 0x2020, 6]], &[])), [Why::Bytes { at: 0x2000, len: 0x10, last: 9, program: 6, of: 0x11 }]);
        assert_eq!(meets(&Touch { ours: true, ..Default::default() }), [Why::Ours]);
        assert_eq!(end.meets(None), [Why::Unsaid]);
        end.add(None, 1);
        assert_eq!(end.meets(Some(&Touch::default())), [Why::Unsaid]);
        end.begin();
        assert_eq!(end.meets(Some(&touch(&[], &[6, 414], &[], &[]))), []);
    }

    /// The quick look says the same as one at each of them.
    #[test]
    fn stretches_are_met_where_one_of_them_is() {
        let mut n = 7u64;
        let mut next = |most: u64| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (n >> 33) % most
        };
        for _ in 0..200 {
            let (mut spans, mut all) = (Spans::default(), Vec::new());
            for _ in 0..next(12) {
                let from = next(200);
                all.push([from, from + 1 + next(20), 0]);
                spans.add(all[all.len() - 1]);
            }
            assert!(spans.0.windows(2).all(|w| w[0][1] < w[1][0]), "{:?} of {all:?}", spans.0);
            for from in 0..225 {
                let one = [from, from + 1 + next(9), 0];
                assert_eq!(spans.meet(one), all.iter().any(|a| meet(*a, one)), "{one:?} and {all:?}");
            }
        }
    }

    #[test]
    fn the_unlocked_check_can_only_reject_lists_the_end_would_keep_behind() {
        let mut end = End::default();
        end.add(Some(&touch(&[(6, View(1))], &[7], &[], &[[100, 120, 9]])), 1);
        for t in [
            touch(&[(8, By::Copy)], &[], &[], &[]),
            touch(&[(6, By::Copy)], &[], &[], &[]),
            touch(&[(7, By::Copy)], &[], &[], &[]),
            touch(&[(8, View(2))], &[], &[], &[]),
            touch(&[], &[8], &[[100, 120, 0]], &[]),
            touch(&[], &[], &[[110, 130, 0]], &[]),
            Touch { looks_up: true, ..Default::default() },
            Touch { asks: true, ..Default::default() },
        ] {
            let allowed = end.leaves_alone(&t);
            assert_eq!(t.may_go_ahead() && allowed, allowed);
            if optimize() && !says() {
                assert_eq!(t.may_go_ahead(), t.is_plain());
            }
        }
    }

    #[test]
    fn only_copies_of_what_the_end_leaves_alone_go_ahead_of_it() {
        let mut end = End::default();
        end.add(Some(&touch(&[(6, View(0x53bf))], &[414], &[[0x1000, 0x1100, 8]], &[[0x2000, 0x2010, 9]])), 1);
        let copy = |from: u64, to: u64, len: u64| {
            let mut t = Touch::default();
            t.bytes(from, len, false);
            t.bytes(to, len, true);
            t
        };
        assert!(end.leaves_alone(&copy(0x8000, 0x9000, 0x800)));
        assert!(end.leaves_alone(&copy(0x1000, 0x9000, 0x100)), "both read it");
        assert!(!end.leaves_alone(&copy(0x2000, 0x9000, 0x100)) && !end.leaves_alone(&copy(0x8000, 0x1000, 0x100)));
        let mut asks = copy(0x8000, 0x9000, 0x100);
        assert!(asks.is_all(false) && !asks.is_all(true));
        asks.asks = true;
        assert!(!end.leaves_alone(&asks) && asks.is_all(true) && !asks.is_all(false), "the card's clock");
        let mut clock = Touch { asks: true, ..Default::default() };
        clock.bytes(0x9000, 8, true);
        assert!(end.leaves_alone(&clock), "by itself it may");
        assert!(end.leaves_alone(&touch(&[(7, By::Copy)], &[], &[], &[])));
        for (texture, by) in [(6, By::Copy), (414, By::Copy), (7, View(1))] {
            assert!(!end.leaves_alone(&touch(&[(texture, by)], &[], &[], &[])), "{texture}");
        }
        assert!(!end.leaves_alone(&Touch::default()), "nobody knows what it is for");
        let mut program = Touch { program: 5, ..Default::default() };
        program.bytes(0x8000, 16, false);
        assert!(!end.leaves_alone(&program));
        end.add(None, 1);
        assert!(!end.leaves_alone(&copy(0x8000, 0x9000, 0x800)));
    }

    #[test]
    fn draws_that_go_round_the_same_buffers_are_noted_once() {
        let mut t = Touch::default();
        for draw in 0..100 {
            t.program = 5 + draw % 2;
            for stream in 1..=4 {
                t.bytes(stream << 20, 0x1000, false);
            }
            [7, 8].into_iter().for_each(|texture| t.reads(texture, View(t.program)));
        }
        let noted: Set<Bytes> = t.bytes_read.iter().copied().collect();
        assert_eq!((noted.len(), t.reads.iter().collect::<HashSet<_>>().len()), (8, 4), "each is there, with both programs");
        if once() {
            assert!(t.bytes_read.len() < 400 && t.reads.len() < 200, "{} and {}", t.bytes_read.len(), t.reads.len());
        }
        // What is written is noted as ever, and so is the same place at another length.
        t.bytes(1 << 20, 0x1000, true);
        t.bytes(1 << 20, 0x2000, false);
        assert_eq!((t.bytes_written.len(), t.bytes_read.last()), (1, Some(&[1 << 20, (1 << 20) + 0x2000, t.program])));
    }

    #[test]
    fn an_end_is_apart_from_who_begins_a_frame_unless_he_could_get_in_its_way() {
        // (Pages, and the frame heaps behind them.)
        frames_data(0x10_0000, 0x3000, 0x1000, 0x2000);
        let of = |bytes: &[(u64, bool, u64)], asks: bool| {
            let mut t = Touch { asks, ..Default::default() };
            for &(va, written, program) in bytes {
                t.program = program;
                t.bytes(va, 0x10, written);
            }
            let mut end = End::default();
            end.begin();
            end.add(Some(&t), 1);
            let is = end.is_apart();
            end.begin();
            assert!(end.is_apart(), "the next one begins anew");
            is
        };
        assert!(of(&[(0x10_0000, false, 5), (0x10_0ff0, false, 5), (0x20_0000, false, 5), (0x20_0000, true, 5)], false));
        assert!(!of(&[(0x10_1000, false, 5)], false), "a frame heap");
        assert!(!of(&[(0x10_2000, false, 5)], false), "one the processor reads too");
        has_three_turns();
        frames_data(0x10_0000, 0x3000, 0x1000, 0x2000);
        assert!(!of(&[(0x10_1fff, false, 5)], false));
        assert!(of(&[(0x10_2000, false, 5)], false), "of which there are three");
        THREE_TURNS.store(false, Relaxed);
        assert!(!of(&[(0x20_0000, true, 0)], false), "a copy, perhaps for the processor");
        assert!(!of(&[], true), "the card's clock");
        let mut end = End::default();
        end.add(None, 1);
        assert!(!end.is_apart());
        frames_data(0, 0, 0, 0);
    }

    #[test]
    fn frames_data_span_tracks_arena_across_window_boundary() {
        has_three_turns();
        frames_data_span(0x10_0000, 0x2000, 0x90_0000, 0x2000, 0x1000, 0x3000);
        assert_eq!(frame_place(0x10_0000), Some(0));
        assert_eq!(frame_place(0x10_1fff), Some(0x1fff));
        assert_eq!(frame_place(0x10_2000), None);
        assert_eq!(frame_place(0x90_0000), Some(0x2000));
        assert_eq!(frame_place(0x90_1fff), Some(0x3fff));
        assert_eq!(frame_place(0x90_2000), None);
        THREE_TURNS.store(false, Relaxed);
        frames_data(0, 0, 0, 0);
    }

    #[test]
    fn the_light_is_brought_to_its_place_before_the_next_end() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let buffer = sixteen(&gpu.device).expect("a buffer");
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
        // SAFETY: a plain creation and a plain question.
        let heap: ID3D12DescriptorHeap = unsafe { gpu.device.CreateDescriptorHeap(&desc) }.expect("a heap");
        let at = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
        let later = |from: u64| Later { buffer: buffer.clone(), from, va: 0x1000 + from, place: 0, at, address: from, buffers: Weak::new() };
        let has = || [0, 64].map(|from| gpu.read_buffer(&buffer, from, 16)[0]);
        gpu.write_buffer(&buffer, 0, &[1; 16]);
        gpu.write_buffer(&buffer, 64, &[2; 16]);
        let mut light = Light::default();
        // Both places have to be known.
        light.before(&gpu.device, &gpu.queue);
        assert!(!light.leaves(&gpu.device, &later(0)));
        light.wrote(&later(0));
        light.before(&gpu.device, &gpu.queue);
        assert!(!light.leaves(&gpu.device, &later(64)));
        light.wrote(&later(64));
        assert_eq!(has(), [1, 2]);
        // The end writes the third into our own memory: who reads its place meanwhile finds the first.
        light.before(&gpu.device, &gpu.queue);
        assert!(light.leaves(&gpu.device, &later(0)) && light.is_pending());
        gpu.write_buffer(light.own.as_ref().expect("our own"), 0, &[3; 16]);
        assert_eq!(has(), [1, 2]);
        // The next end takes the third from there. It never leaves two in a row for one place.
        light.before(&gpu.device, &gpu.queue);
        assert_eq!(has(), [3, 2]);
        assert!(!light.is_pending() && !light.leaves(&gpu.device, &later(0)) && light.leaves(&gpu.device, &later(64)));
        gpu.write_buffer(light.own.as_ref().expect("our own"), 0, &[4; 16]);
        // Without a next end it goes there all the same.
        light.settles(&gpu.device, &gpu.queue);
        assert_eq!((has(), light.is_pending()), ([3, 4], false));
        assert!(!light.leaves(&gpu.device, &later(0)), "no end is running");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn pruning_retires_only_orphaned_twins_and_their_readers_once() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let live = textures.of(0x100, &[3, 0, 0, 0, 16, 0, 16, 1 | 1 << 16, 10, 1, 0, 0, 5, 0]).unwrap();
        let twin = |of| Arc::new(Published {
            copy: Arc::new(Twin { of, twin: like(&gpu.device, &live).unwrap(), bytes: live.bytes, late: false }),
            lists: TwinLists::default(),
        });
        let snapshot = Arc::new(Known {
            twins: Map::from_iter([(1, twin(Arc::downgrade(&live))), (2, twin(Weak::new()))]),
            readers: Set::from_iter([(1, RAYS), (2, RAYS), (2, 7)]),
        });
        let state = RwLock::new(Some(snapshot.clone()));
        let orphan = Arc::downgrade(&snapshot.twins[&2].copy);
        let version = AtomicU64::new(4);
        prune_known(&state, &version);
        let current = state.read().unwrap().clone().unwrap();
        assert!(current.twin(1, RAYS).is_some());
        assert_eq!(current.readers.len(), 1);
        assert_eq!(current.twins.len(), 1);
        assert!(snapshot.twin(2, RAYS).is_some());
        drop(snapshot);
        assert!(orphan.upgrade().is_none());
        prune_known(&state, &version);
        assert_eq!(version.load(Acquire), 5);
        assert!(Arc::ptr_eq(&current, state.read().unwrap().as_ref().unwrap()));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Has `f` run when the card's memory of a copy goes.
    fn when_it_goes(twin: &Twin, f: impl FnOnce() + Send + 'static) {
        use windows::Win32::Graphics::Direct3D::ID3DDestructionNotifier;
        type Call = Box<dyn FnOnce() + Send>;
        unsafe extern "system" fn destroyed(data: *mut std::ffi::c_void) {
            // SAFETY: D3D invokes this once with the registered box.
            let call = unsafe { Box::from_raw(data.cast::<Call>()) };
            call();
        }
        let notifier = twin.twin.cast::<ID3DDestructionNotifier>().unwrap();
        // SAFETY: the box goes to `destroyed`.
        unsafe { notifier.RegisterDestructionCallback(Some(destroyed), Box::into_raw(Box::new(Box::new(f) as Call)).cast()) }.unwrap();
    }

    fn picture(textures: &Textures) -> Arc<Tex> {
        let shape = crate::render::textures::Shape { dimension: 3, width: 16, height: 16, depth: 1, mips: 1, format: 28, samples: 1, flags: 0 };
        Arc::new(textures.make(shape).unwrap())
    }

    type State = Arc<RwLock<Option<Arc<Known>>>>;

    /// Tells whether the copies could be looked up and changed when the last copy went.
    fn tells_of_locks(state: &State, twin: &Twin) -> std::sync::mpsc::Receiver<bool> {
        let (tx, rx) = std::sync::mpsc::channel();
        let state = state.clone();
        when_it_goes(twin, move || _ = tx.send(state.try_write().is_ok()));
        rx
    }

    #[test]
    fn a_retired_twin_goes_when_no_lock_is_held() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let soon = std::time::Duration::from_secs(2);
        for way in 0..3 {
            let tex = picture(&textures);
            let known = Known::for_test(&gpu.device, &tex, TwinLists::default());
            let weak = Arc::downgrade(known.twin(tex.id, RAYS).unwrap());
            let state: State = Arc::new(RwLock::new(Some(Arc::new(known))));
            let free = tells_of_locks(&state, &weak.upgrade().unwrap());
            let version = AtomicU64::new(1);
            drop(tex);
            if way == 0 {
                prune_known(&state, &version);
            } else {
                drop(renew(&state, &version, way == 1, |old| {
                    let mut now = old.clone();
                    drop(now.discard_orphans());
                    Some(now)
                }));
            }
            assert!(weak.upgrade().is_none() && current(&state).is_empty(), "{way}");
            assert_eq!((free.recv_timeout(soon), version.load(Acquire)), (Ok(true), 2), "{way}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Copies are made beside the lookups. One whose texture goes meanwhile is pruned, and does not come back with the next generation.
    #[test]
    fn copies_can_be_looked_up_and_pruned_while_more_are_made() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let (stays, goes) = (picture(&textures), picture(&textures));
        let gone = goes.id;
        let mut both = Known::for_test(&gpu.device, &stays, TwinLists::default());
        let other = Known::for_test(&gpu.device, &goes, TwinLists::default());
        both.twins.extend(other.twins);
        both.readers.extend(other.readers);
        let weak = Arc::downgrade(both.twin(gone, RAYS).unwrap());
        let state: State = Arc::new(RwLock::new(Some(Arc::new(both))));
        let free = tells_of_locks(&state, &weak.upgrade().unwrap());
        let version = AtomicU64::new(1);
        let retired = renew(&state, &version, true, |old| {
            assert!(state.try_read().is_ok_and(|k| k.as_ref().unwrap().twin(stays.id, RAYS).is_some()));
            let mut now = old.clone();
            drop(goes);
            prune_known(&state, &version);
            assert_eq!((version.load(Acquire), current(&state).twins.len()), (2, 1));
            assert!(weak.upgrade().is_some(), "the generation this one is made of has it");
            now.readers.insert((stays.id, 7));
            Some(now)
        });
        let now = current(&state);
        assert!(now.twin(stays.id, 7).is_some() && now.twin(gone, RAYS).is_none() && !now.readers.contains(&(gone, RAYS)));
        assert!(version.load(Acquire) == 3 && weak.upgrade().is_some());
        drop(retired);
        assert!(weak.upgrade().is_none());
        assert_eq!(free.recv_timeout(std::time::Duration::from_secs(2)), Ok(true));
        // Nothing new: the generation stays, and so does its number.
        drop(renew(&state, &version, true, |_| None));
        assert!(Arc::ptr_eq(&now, &current(&state)) && version.load(Acquire) == 3);
        // The other way (`LARP_PC_OVERLAP_OPT=0`) nobody looks one up meanwhile.
        drop(renew(&state, &version, false, |old| {
            assert!(state.try_read().is_err());
            Some(old.clone())
        }));
        assert_eq!((version.load(Acquire), current(&state).twins.len()), (4, 1));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// GitHub #109: a list that has begun may name a copy in its views without saying so. The copy outlives every such list, on whichever way it
    /// was retired and however late that is after its lookup went.
    #[test]
    fn a_retired_twin_outlives_the_lists_that_had_begun() {
        use crate::render::recorder::Lists;
        use crate::render::submit::{Order, QUEUES, Submission};
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        // (Other tests have queues of their own meanwhile.)
        let (s, lists) = std::iter::repeat_with(|| {
            let s = Submission::new(&gpu.device, gpu.queue.clone(), crate::render::mapper::Mapper::new(&gpu.device).unwrap()).unwrap();
            let lists = held(&QUEUE).as_ref().filter(|q| q.1 == *s.queue(QUEUES + 2)).map(|q| q.2.clone());
            (s, lists)
        })
        .take(100)
        .find_map(|(s, lists)| Some((s, lists?)))
        .expect("a submission of our own");
        let textures = Textures::new(&gpu.device).unwrap();
        for way in 0..3 {
            let tex = picture(&textures);
            let known = Known::for_test(&gpu.device, &tex, lists.clone());
            let weak = Arc::downgrade(known.twin(tex.id, RAYS).unwrap());
            let state: State = Arc::new(RwLock::new(Some(Arc::new(known))));
            let went = tells_of_locks(&state, &weak.upgrade().unwrap());
            let version = AtomicU64::new(1);
            let begin = || {
                let open = s.open(false).unwrap();
                // SAFETY: a fresh list of ours.
                unsafe { open.list.Close() }.unwrap();
                open
            };
            let first = begin();
            drop(tex);
            let mut second = None;
            if way == 0 {
                prune_known(&state, &version);
            } else {
                let retired = renew(&state, &version, way == 1, |old| Some(old.clone()));
                // The lookup is gone, the retirement comes later: a list that begins between the two keeps it as well.
                assert!(current(&state).is_empty());
                second = Some(begin());
                drop(retired);
            }
            assert!(current(&state).is_empty() && weak.strong_count() == 1 + usize::from(second.is_some()), "{way}");
            s.forgotten(vec![Order::Run(first)]);
            if let Some(second) = second {
                assert!(weak.upgrade().is_some() && went.try_recv().is_err(), "{way}");
                s.forgotten(vec![Order::Run(second)]);
            }
            went.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
            assert!(weak.upgrade().is_none(), "{way}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn the_next_end_has_the_memory_of_the_last_and_nothing_it_said() {
        let mut end = End::default();
        end.add(Some(&touch(&[(6, View(1)), (6, View(2)), (9, By::Copy), (3, By::Test)], &[414, 6], &[], &[])), 1);
        let mut at = vec![77];
        end.is_at(&mut at);
        assert_eq!(at, [3, 6, 414], "in order, each once, without what is only copied");
        end.begin();
        assert!(end.reads.is_empty() && end.spare.iter().all(Vec::is_empty));
        if optimize() {
            assert_eq!(end.spare.len(), 3);
            assert!(end.spare.iter().all(|v| v.capacity() > 0));
        }
        end.add(Some(&touch(&[(6, View(3))], &[], &[], &[])), 1);
        end.read(8, 1);
        assert_eq!(end.meets(Some(&touch(&[], &[6, 9, 8, 414], &[], &[]))), [Why::Writes { texture: 6, by: View(3) }, Why::Writes { texture: 8, by: By::Copy }]);
        end.is_at(&mut at);
        assert_eq!(at, [6]);
    }

    #[test]
    fn textures_at_an_end_go_behind_the_others_in_their_order() {
        let of = |at: &[u32]| apart(at, vec![5u32, 2, 9, 1, 7], |t| *t);
        assert_eq!(of(&[1, 5, 8]), [vec![2, 9, 7], vec![5, 1]]);
        assert_eq!(of(&[]), [vec![5, 2, 9, 1, 7], vec![]]);
        assert_eq!(of(&[1, 2, 5, 7, 9]), [vec![], vec![5, 2, 9, 1, 7]]);
    }

    #[test]
    fn a_texture_that_is_copied_at_the_end_has_copies_for_its_programs() {
        let depth = |by| Why::Writes { texture: 53, by };
        assert_eq!(helps(&[depth(View(1)), depth(By::Copy), depth(By::Word(7))], true), Some(vec![(53, 1, false), (53, 7, false)]));
        assert_eq!(helps(&[depth(View(1)), depth(By::Copy)], false), None);
        assert_eq!(helps(&[depth(By::Copy)], true), None, "nothing is left to change");
        assert_eq!(helps(&[depth(View(1)), Why::Writes { texture: 54, by: By::Copy }], true), None, "of the other nobody reads a copy");
        assert_eq!(helps(&[depth(View(1)), depth(By::Test)], true), None);
    }

    #[test]
    fn a_copy_of_a_texture_goes_ahead_and_what_it_wrote_is_read_itself() {
        if !copies_ahead() {
            return;
        }
        let into = |from: u32, to: u32| {
            let mut t = touch(&[(to, By::Copy), (from, By::Copy)], &[], &[], &[]);
            t.copies_into(to);
            t
        };
        let mut end = End::default();
        // (The end reads a copy of 53, which nobody tells of, 6 itself, and it writes 7.)
        end.add(Some(&touch(&[(6, View(1))], &[7], &[], &[])), 1);
        let depth = into(53, 60);
        assert!(depth.is_all(false) && end.leaves_alone(&depth));
        for (from, to) in [(6, 60), (7, 60), (53, 6), (53, 7)] {
            assert!(!end.leaves_alone(&into(from, to)), "{from} to {to}");
        }
        let mut drawn = into(53, 60);
        drawn.writes.push(61);
        assert!(!drawn.is_all(false) && !end.leaves_alone(&drawn), "it does more than copy");
        end.went_ahead(Some(&depth));
        assert!(end.before.contains(&60) && !end.before.contains(&53));
        assert!(end.meets(Some(&touch(&[], &[53], &[], &[]))).is_empty(), "the next frame's depth waits for nothing");
        end.begin();
        assert!(end.before.is_empty());
    }

    #[test]
    fn only_what_copies_help_with_is_learned() {
        assert!(!learn(&[Why::Unsaid]));
        assert!(!learn(&[Why::Writes { texture: 1, by: View(2) }, Why::Both { texture: 3 }]));
        assert!(!learn(&[Why::Writes { texture: 1, by: By::Test }]), "nobody has a view to change");
    }
}
