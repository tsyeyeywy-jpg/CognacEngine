//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! A piece is whole multiples of 64 KiB, the alignment D3D12 places a
//! buffer on; it is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not. So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), and a list's indirect arguments. Host copies of
//! title memory, which are read where nothing was written, stay committed
//! (the fed graphics heap's is placed over a heap of its own, new and
//! zeroed: `Host::uav_buffer_in_heap`).
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too.
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for the spares of each kind kept
//! empty for the next buffers (one of the card's memory, up to three of each
//! kind of the PC's while the PC has 4 GiB free, `COGNAC_PC_HEAP_SPARES`:
//! [`spares_most`]): made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A spare idle for [`IDLE_MS`] and [`IDLE_FRAMES`] (no piece taken of
//! it, no other heap of its kind emptied) goes too ([`trim_idle`], once a
//! second). When the PC has at least 4 GiB free, one spare of each system
//! memory kind stays ready for later bursts: creating a new 128 MiB heap can
//! stall the thread that needs it. `COGNAC_OPT_IDLE_HEAPS=0` skips the sweep.
//! A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **The next upload heap is made ahead.** A heap of the PC's memory costs
//! the thread that makes it a page fault for each 4 KiB of it, 10 to 154 ms
//! in recorded sessions, and that thread is one a frame waits for: the one
//! that submits, or a storage worker whose texture the frame shows next.
//! Spares cover what fits them; a burst that needs one heap more made it
//! where it stood (a city run, frame 7877: 108 ms in `CreateHeap`, 46,289
//! faults, a frame of 128 ms, with 7.8 GB of the PC's memory free). So a
//! piece of upload memory taken that leaves the pool room for fewer than
//! [`AHEAD_ROOM`] of the largest pieces asks for the next heap, and a thread
//! of its own makes it ([`Ahead`], [`make_ahead`]) while the pieces left are
//! taken. What it makes is a new heap and nothing else: no list, buffer or
//! submission has ever named it, so no fence has a say in it, and it enters
//! the pool once, under the lock, with every piece free. Pieces of the heaps
//! there are come back only as they always did, when the host destroys the
//! buffer in them. One heap at most is under way; one that turns out not to
//! be needed is a spare like the others and goes by their rules. Adapted
//! from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later), `heaps.rs`
//! `needs_room` and `request_growth`, whose comments credit iPixzl/larp's
//! upload burst handling and otormund's vodka #677.
//!
//! **A heap refused is asked for again.** What a heap is refused for is
//! mostly the memory of that moment (the PC's commit in a loading burst, the
//! card's in a dense street). A buffer that finds no room then is committed,
//! as before, and [`REFUSED_REST_MS`] later the next one asks for a heap
//! again ([`Growth`]).
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`Pool::install`]). A heap is released after the lock is let go
//! ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before).
const HEAP: u64 = 128 << 20;
const MOST: u64 = 32 << 20;

/// How long a kind's spare (an empty heap of it: one of the card's memory,
/// up to [`spares_most`] of the PC's) stays with nothing taken of it before
/// it goes ([`trim_idle`]): both this many milliseconds and
/// this many frames (`crate::host::long_ago`), so a heap is not let go in a
/// load whose frames take seconds, nor when frames come by the hundred.
/// A minute: a heap made again when a burst comes back is a driver call of
/// 128 MiB on the thread that needs the piece, so the spare stays through
/// the lulls of play (in a city run 1–2 spares went idle a minute at 30 s)
/// and goes only when the scene has really moved on.
const IDLE_MS: u64 = 60_000;
const IDLE_FRAMES: u64 = 600;

/// The piece a buffer of `size` bytes takes (whole 64 KiB steps); `None`
/// where it is larger than [`MOST`] (the caller commits it).
fn piece_len(size: u64) -> Option<u64> {
    let len = size.max(1).next_multiple_of(STEP);
    (len <= MOST).then_some(len)
}
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;

/// Where a buffer's memory is and how it is reached.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
}

impl Kind {
    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self == Kind::Card { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc }
    }
}

/// A heap of the pool's (the tests make their own of `H`).
struct Heap<H = ID3D12Heap> {
    heap: H,
    free: Free,
    /// While it is empty: the moment it emptied (`crate::host::moment`);
    /// `None` while a piece of it is taken.
    empty_since: Option<u64>,
}

impl<H> Heap<H> {
    fn empty(&self) -> bool {
        self.free.empty(HEAP)
    }

    /// Whether it is a spare nothing took a piece of since `idle` says of
    /// the moment it emptied ([`trim_idle`]).
    fn idle(&self, idle: impl Fn(u64) -> bool) -> bool {
        idle_spare(&self.free, self.empty_since, idle)
    }
}

/// [`Heap::idle`] apart from the heap: empty, and emptied at a moment that
/// `idle` says is long enough ago.
fn idle_spare(free: &Free, empty_since: Option<u64>, idle: impl Fn(u64) -> bool) -> bool {
    free.empty(HEAP) && empty_since.is_some_and(idle)
}

/// A heap's free pieces, apart from the heap (no device needed to test them).
struct Free {
    /// Offset to length, none touching another.
    pieces: BTreeMap<u64, u64>,
    /// Their bytes.
    bytes: u64,
}

impl Free {
    /// A new heap of `size` bytes whose first piece, `len` bytes at 0, is taken.
    fn first_taken(size: u64, len: u64) -> Free {
        let mut pieces = BTreeMap::new();
        if size > len {
            pieces.insert(len, size - len);
        }
        Free {
            pieces,
            bytes: size - len,
        }
    }

    /// The first free piece at least `len` long: its offset and length.
    fn fit(&self, len: u64) -> Option<(u64, u64)> {
        self.pieces
            .iter()
            .find(|&(_, &n)| n >= len)
            .map(|(&at, &n)| (at, n))
    }

    /// `len` bytes taken from the front of the free piece of `n` at `at` ([`Free::fit`]'s).
    fn take(&mut self, at: u64, n: u64, len: u64) {
        self.pieces.remove(&at);
        if n > len {
            self.pieces.insert(at + len, n - len);
        }
        self.bytes -= len;
    }

    /// A piece free again: joined with the free pieces beside it.
    fn give_back(&mut self, mut at: u64, mut len: u64) {
        self.bytes += len;
        if let Some((&before, &n)) = self.pieces.range(..at).next_back()
            && before + n == at
        {
            self.pieces.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = self.pieces.get(&(at + len)) {
            self.pieces.remove(&(at + len));
            len += n;
        }
        self.pieces.insert(at, len);
    }

    /// Every piece of a heap of `size` bytes is free.
    fn empty(&self, size: u64) -> bool {
        self.bytes == size
    }
}

struct Pool<H = ID3D12Heap> {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap<H>>>,
    /// Whether it may be given another heap.
    growth: Growth,
    /// Where its next heap stands (upload memory's alone, the others'
    /// stays [`Ahead::Idle`]).
    ahead: Ahead,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

impl<H> Pool<H> {
    const fn new() -> Pool<H> {
        Pool { heaps: Vec::new(), growth: Growth::Ready, ahead: Ahead::Idle }
    }
}

/// Whether a kind may be given another heap.
///
/// One refused for want of memory is asked for again a moment later: the
/// memory comes back when the burst that took it ends. Before, a single
/// refusal had every buffer of its kind that found no room committed for the
/// rest of the run, each an allocation of the graphics kernel's made and let
/// go every frame; and ray tracing's memory ([`tiles`]), which is had in no
/// other way, stayed refused. Any other error says that the host makes no such
/// heaps, and that stands.
///
/// Adapted from VODKA v0.7.4 (skuza-oss/vodka, GPL-3.0-or-later),
/// `crates/larp-gpu/src/heaps.rs`, `Growth`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Growth {
    /// It may.
    Ready,
    /// The last one was refused for want of memory: not before this time
    /// ([`crate::host::now_ms`]).
    RetryAfter(u64),
    /// The host makes none: never.
    Unsupported,
}

/// How long a kind that was refused a heap for want of memory asks for none.
const REFUSED_REST_MS: u64 = 1_000;

impl Growth {
    /// Whether a heap may be asked for now. `now` is asked only where the
    /// answer hangs on it.
    fn allowed(self, now: impl FnOnce() -> u64) -> bool {
        match self {
            Growth::Ready => true,
            Growth::RetryAfter(at) => now() >= at,
            Growth::Unsupported => false,
        }
    }

    /// After a heap was refused at `now` with `error` (`None`: no error and
    /// no heap).
    fn failed(self, error: Option<HRESULT>, now: u64) -> Growth {
        if self != Growth::Unsupported && error == Some(E_OUTOFMEMORY) {
            Growth::RetryAfter(now.saturating_add(REFUSED_REST_MS))
        } else {
            Growth::Unsupported
        }
    }
}

/// Where the upload memory's next heap stands (module comment, "The next
/// upload heap is made ahead"), under the pools' lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ahead {
    /// Nothing is under way.
    Idle,
    /// Asked for: on its way to the thread that makes it, or made there now.
    Asked,
    /// It was not to be had (the PC's memory short, the driver's refusal):
    /// not asked for again before this time ([`crate::host::now_ms`]).
    Rests(u64),
}

impl Ahead {
    /// The pool's room is low: whether the next heap is to be asked for now,
    /// which it then is. `now` is asked only where the answer hangs on it.
    fn ask(&mut self, now: impl FnOnce() -> u64) -> bool {
        let may = match *self {
            Ahead::Idle => true,
            Ahead::Asked => false,
            Ahead::Rests(until) => now() >= until,
        };
        if may {
            *self = Ahead::Asked;
        }
        may
    }
}

/// The upload heaps' free space below which the next heap is asked for, in
/// pieces of the largest size ([`MOST`]): the recorded peak of a drive
/// streamed some 160 MB a second, so two pieces last longer than a heap
/// takes to make.
const AHEAD_ROOM: u64 = 2;
/// How long a heap that was not to be had is not asked for again.
const AHEAD_REST_MS: u64 = 5_000;

static POOLS: Mutex<[Pool; 4]> = Mutex::new([const { Pool::new() }; 4]);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released, of them spares released idle.
static COUNT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn pools() -> std::sync::MutexGuard<'static, [Pool; 4]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A piece taken: its heap, the heap's number and the offset.
type HeldPiece<H = ID3D12Heap> = (H, usize, u64);

impl<H: Clone> Pool<H> {
    fn take_piece(&mut self, len: u64) -> Option<HeldPiece<H>> {
        let (_, i, at, n) = self
            .heaps
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let h = h.as_ref()?;
                let (at, n) = h.free.fit(len)?;
                Some((h.free.bytes, i, at, n))
            })
            .min_by_key(|&(free, ..)| free)?;
        let h = self.heaps[i].as_mut()?;
        h.free.take(at, n, len);
        h.empty_since = None;
        Some((h.heap.clone(), i, at))
    }

    /// The piece of `len` bytes a buffer gets of the heaps there are, or
    /// `Some(None)` where they have no room and no heap may be made now
    /// ([`Growth`]); `None`: a heap is to be made for it.
    fn offer(&mut self, len: u64, now: impl FnOnce() -> u64) -> Option<Option<HeldPiece<H>>> {
        let piece = self.take_piece(len);
        (piece.is_some() || !self.growth.allowed(now)).then_some(piece)
    }
}

impl<H> Pool<H> {
    /// A heap just made is the pool's from now on: its number. One could be
    /// made, so the next may be asked for.
    fn install(&mut self, made: Heap<H>) -> usize {
        if self.resting() {
            self.growth = Growth::Ready;
        }
        match self.heaps.iter().position(Option::is_none) {
            Some(i) => {
                self.heaps[i] = Some(made);
                i
            }
            None => {
                self.heaps.push(Some(made));
                self.heaps.len() - 1
            }
        }
    }

    /// The last heap asked for was refused for want of memory.
    fn resting(&self) -> bool {
        matches!(self.growth, Growth::RetryAfter(_))
    }

    /// A heap that a buffer needed was refused at `now` with `error`: whether
    /// that is to be said (the first since one was made, or the last).
    fn refused(&mut self, error: Option<HRESULT>, now: u64) -> bool {
        let before = self.growth;
        self.growth = before.failed(error, now);
        before == Growth::Ready || (before != self.growth && self.growth == Growth::Unsupported)
    }

    /// How many pieces of the largest size ([`MOST`]) the heaps' free space
    /// has room for, counted up to `enough`.
    fn room(&self, enough: u64) -> u64 {
        let mut room = 0;
        for h in self.heaps.iter().flatten().filter(|h| h.free.bytes >= MOST) {
            for &n in h.free.pieces.values() {
                room += n / MOST;
                if room >= enough {
                    return room;
                }
            }
        }
        room
    }

    /// After a piece was taken: whether the next heap is to be asked for
    /// ([`Ahead::ask`]). Not while the kind rests after a refusal ([`Growth`]);
    /// after that, yes: the heap is then made on its own thread and not by the
    /// next buffer that finds no room.
    fn asks_ahead(&mut self, now: impl Fn() -> u64) -> bool {
        self.ahead != Ahead::Asked && self.wants_one(&now) && self.ahead.ask(now)
    }

    /// Whether the room is low enough for a heap made ahead, and one may be
    /// asked for.
    fn wants_one(&self, now: impl FnOnce() -> u64) -> bool {
        self.growth.allowed(now) && self.room(AHEAD_ROOM) < AHEAD_ROOM
    }
}

// At most one thread grows a given PC-memory pool at a time. The others
// check again after the driver returns: its 128 MiB heap may fit all their
// requests, each of which takes no more than 32 MiB. Threads that find
// room on the first lookup, frees and other heap kinds never wait here.
static PC_GROW: [Mutex<()>; 4] = [const { Mutex::new(()) }; 4];

/// Cut a piece from the fullest suitable heap, growing the pool on a miss.
/// Keep the pool lock out of CreateHeap so existing space remains usable.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<HeldPiece> {
    let index = kind as usize;
    // The piece, or none where no heap may be made now; none at all where
    // one is to be made. One of upload memory that leaves little room asks
    // for the next heap, with the lock let go.
    let of_the_heaps_there_are = || {
        let (piece, ahead) = {
            let pool = &mut pools()[index];
            let piece = pool.offer(len, crate::host::now_ms)?;
            let ahead = kind == Kind::Upload && piece.is_some() && pool.asks_ahead(crate::host::now_ms);
            (piece, ahead)
        };
        if ahead {
            ask_ahead();
        }
        Some(piece)
    };
    if let Some(piece) = of_the_heaps_there_are() {
        return piece;
    }
    let _pc_growth = if kind == Kind::Card {
        None
    } else {
        // (Where the next heap is being made ahead, this waits for it.)
        let growth = PC_GROW[index].lock().unwrap_or_else(|e| e.into_inner());
        if let Some(piece) = of_the_heaps_there_are() {
            return piece;
        }
        Some(growth)
    };
    grow(device, kind, len)
}

/// Asks the thread that makes the next upload heap for it ([`make_ahead`]),
/// started at the first ask. Called with no lock held, once for each
/// [`Ahead::Asked`].
fn ask_ahead() {
    use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
    static MAKER: OnceLock<Option<SyncSender<()>>> = OnceLock::new();
    let maker = MAKER.get_or_init(|| {
        let (ask, asked) = sync_channel(1);
        let work = move || {
            while asked.recv().is_ok() {
                make_ahead();
            }
        };
        match std::thread::Builder::new().name("larp-upload-heaps".into()).spawn(work) {
            Ok(_) => Some(ask),
            Err(error) => {
                tracing::warn!(%error, "placed buffers: no thread to make upload heaps ahead, the threads that need them make them");
                None
            }
        }
    });
    if maker.as_ref().is_none_or(|ask| matches!(ask.try_send(()), Err(TrySendError::Disconnected(())))) {
        pools()[Kind::Upload as usize].ahead = Ahead::Rests(u64::MAX);
    }
}

/// Makes the next upload heap, on the thread of its own ([`ask_ahead`]): a
/// whole empty one, if the pool still wants it once no other thread makes
/// one ([`PC_GROW`]: a thread that needs a heap meanwhile waits there, and
/// finds this one) and the PC has the memory ([`room_ahead`]). As
/// [`warm_upload`], on NVIDIA's driver on Windows, where a heap's making was
/// measured; `COGNAC_PC_HEAP_SPARES=1`, the one spare of before, turns it
/// off.
fn make_ahead() {
    let index = Kind::Upload as usize;
    let settle = |ahead: Ahead| pools()[index].ahead = ahead;
    let rest = |ms: u64| settle(Ahead::Rests(crate::host::now_ms().saturating_add(ms)));
    let Some(host) = crate::host::host_if_initialized() else { return rest(AHEAD_REST_MS) };
    if crate::host::on_wine() || host.nvidia_device_id().is_none() {
        return rest(u64::MAX);
    }
    let ram = crate::host::physical_ram();
    if spares_most(index, || ram.map(|(available, _)| available)) < 2 || !room_ahead(ram, crate::host::system_commit()) {
        return rest(AHEAD_REST_MS);
    }
    let _growth = PC_GROW[index].lock().unwrap_or_else(|e| e.into_inner());
    let wanted = pools()[index].wants_one(crate::host::now_ms);
    if wanted && grow(&host.device, Kind::Upload, 0).is_none() {
        return rest(AHEAD_REST_MS);
    }
    settle(Ahead::Idle);
}

/// Whether the PC has the memory for a heap made ahead (`ram`: physical
/// memory available and in all; `commit`: in use and the limit): what is
/// left of each after it is no less than the free memory the spares ask for
/// ([`SPARES_FREE`]). Not known: no.
fn room_ahead(ram: Option<(u64, u64)>, commit: Option<(u64, u64)>) -> bool {
    const LEAST: u64 = SPARES_FREE + HEAP;
    matches!(ram, Some((available, _)) if available >= LEAST)
        && matches!(commit, Some((used, limit)) if limit.saturating_sub(used) >= LEAST)
}

fn room_for_upload_spare(ram: Option<(u64, u64)>, commit: Option<(u64, u64)>) -> bool {
    matches!(ram, Some((available, total)) if available >= 8 << 30 && total >= 24 << 30)
        && matches!(commit, Some((used, limit)) if limit.saturating_sub(used) >= 8 << 30)
}

/// Move a single 128 MiB system-memory upload heap creation off the first
/// world frame. Only prime a pool already in use, once per process. This is
/// a normal spare: existing trimming and pressure rules continue to apply.
pub(crate) fn warm_upload() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(host) = crate::host::host_if_initialized() else { return };
        if crate::host::on_wine() || host.nvidia_device_id().is_none()
            || !room_for_upload_spare(crate::host::physical_ram(), crate::host::system_commit()) {
            return;
        }
        let i = Kind::Upload as usize;
        if spares_most(i, || crate::host::physical_ram().map(|p| p.0)) < 2 {
            return;
        }
        let _growth = PC_GROW[i].lock().unwrap_or_else(|e| e.into_inner());
        {
            let pool = &pools()[i];
            if !pool.growth.allowed(crate::host::now_ms)
                || !pool.heaps.iter().any(Option::is_some)
                || pool.heaps.iter().flatten().any(Heap::empty)
            {
                return;
            }
        }
        let start = std::time::Instant::now();
        if grow(&host.device, Kind::Upload, 0).is_some() {
            tracing::info!("world load: prepared one 128 MiB upload spare in {} us", start.elapsed().as_micros());
        }
    });
}

#[test]
fn upload_spare_checks_physical_and_commit_headroom() {
    let large = Some((9 << 30, 31 << 30));
    assert!(room_for_upload_spare(large, large));
    assert!(!room_for_upload_spare(Some((9 << 30, 16 << 30)), large));
    assert!(!room_for_upload_spare(Some((5 << 30, 31 << 30)), large));
    assert!(!room_for_upload_spare(large, Some((26 << 30, 32 << 30))));
    assert!(!room_for_upload_spare(large, None));
    assert!(!room_for_upload_spare(None, large));
}

#[test]
#[ignore = "requires an isolated D3D12 adapter test process"]
fn prepared_upload_heap_reuses_the_same_memory() {
    let host = crate::host::host().expect("D3D12");
    let start = std::time::Instant::now();
    let (heap, index, _) = grow(&host.device, Kind::Upload, 0).unwrap();
    let cold = start.elapsed();
    let start = std::time::Instant::now();
    let (reuse, next, offset) = take(&host.device, Kind::Upload, HEAP).unwrap();
    let warm = start.elapsed();
    assert_eq!((next, offset), (index, 0));
    assert_eq!(heap, reuse);
    put_back(Kind::Upload as usize, index, 0, HEAP);
    eprintln!("128 MiB D3D12 upload heap: create {cold:?}, reuse {warm:?}");
}

/// The whole way of a heap made ahead, on the real driver: the piece that
/// leaves little room asks for it, the thread makes it, and the pieces that
/// need it take it as it is.
#[test]
#[ignore = "requires an isolated D3D12 adapter test process: NVIDIA's on Windows, with over 4 GiB of memory and commit free"]
fn the_next_upload_heap_is_there_before_it_is_needed() {
    let host = crate::host::host().expect("D3D12");
    let index = Kind::Upload as usize;
    let heaps = || pools()[index].heaps.iter().flatten().count();
    let timed = |len: u64| {
        let start = std::time::Instant::now();
        let piece = take(&host.device, Kind::Upload, len).expect("a piece");
        (piece, start.elapsed())
    };
    let (first, cold) = timed(MOST);
    let (second, _) = timed(MOST);
    assert_eq!((heaps(), pools()[index].ahead), (1, Ahead::Idle));
    // Room for one more of the largest pieces: the next heap is asked for.
    let (third, asked) = timed(MOST);
    assert_ne!(pools()[index].ahead, Ahead::Rests(u64::MAX), "no thread, or no NVIDIA card");
    let start = std::time::Instant::now();
    while pools()[index].ahead == Ahead::Asked {
        assert!(start.elapsed().as_secs() < 30, "the heap was never made");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let making = start.elapsed();
    assert_eq!((heaps(), pools()[index].ahead), (2, Ahead::Idle));
    let (fourth, _) = timed(MOST);
    let (fifth, warm) = timed(MOST);
    assert_eq!(heaps(), 2, "the piece that needed a new heap made none");
    assert_eq!([first.1, second.1, third.1, fourth.1], [0; 4]);
    assert_eq!((fifth.1, fifth.2), (1, 0));
    assert_ne!(first.0, fifth.0);
    for (_, number, at) in [&first, &second, &third, &fourth, &fifth] {
        put_back(index, *number, *at, MOST);
    }
    assert!(pools()[index].heaps.iter().flatten().all(Heap::empty));
    eprintln!("the first heap where it was needed {cold:?}; the next asked for in {asked:?}, made in {making:?}, taken in {warm:?}");
}

/// A zero length requests an empty spare. Failure to speculate must
/// never disable subsequent allocations for this pool.
#[track_caller]
fn grow(device: &ID3D12Device, kind: Kind, len: u64) -> Option<HeldPiece> {
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: HEAP,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Kind::Upload => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    let start = std::time::Instant::now();
    // SAFETY: plain creation.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let error = made.as_ref().err().map(|e| e.code());
    let Some(heap) = made.ok().and(heap) else {
        if len == 0 {
            return None;
        }
        let (say, again) = {
            let pool = &mut pools()[kind as usize];
            (pool.refused(error, crate::host::now_ms()), pool.resting())
        };
        if say {
            tracing::warn!(
                kind = kind as usize,
                ?error,
                "no heap for placed buffers: buffers of this kind that find no room are committed {}",
                if again { "until one can be made, which is tried again every second" } else { "from now on" }
            );
        }
        return None;
    };
    let elapsed = start.elapsed();
    if elapsed.as_millis() >= 8 {
        tracing::info!("placed heap 128 MiB kind {} (0 GPU, 1 upload, 2 readback, 3 shared), warm {}, create {} us, on thread {}",
            kind as usize, len == 0, elapsed.as_micros(), std::thread::current().name().unwrap_or("of the title's"));
    }
    crate::made::at("heap of placed buffers", HEAP);
    crate::hostmem::heap_of_pieces(kind.place(), HEAP);
    crate::residency::set_heap(
        device,
        &heap,
        if kind == Kind::Card { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers".into());
    let made = Heap {
        heap: heap.clone(),
        free: Free::first_taken(HEAP, len),
        empty_since: (len == 0).then(crate::host::moment),
    };
    let (number, again) = {
        let pool = &mut pools()[kind as usize];
        let again = pool.resting();
        (pool.install(made), again)
    };
    if again {
        tracing::info!(kind = kind as usize, "placed buffers: a heap could be made again after one was refused");
    }
    Some((heap, number, 0))
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back"); the spare notes the moment, as the start of its idle
/// time ([`trim_idle`]).
fn put_back(kind: usize, heap: usize, at: u64, len: u64) {
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else { return };
        h.free.give_back(at, len);
        if !h.empty() {
            return;
        }
        let now = crate::host::moment();
        let mut spares = 0;
        for (i, h) in pool.heaps.iter_mut().enumerate() {
            // Its kind is in use (a heap of it just emptied), so each spare's
            // idle time starts again.
            if let Some(h) = h.as_mut().filter(|h| i != heap && h.empty()) {
                h.empty_since = Some(now);
                spares += 1;
            }
        }
        let most = spares_most(kind, || crate::host::physical_ram().map(|(available, _)| available));
        let mut going = heaps_going(spares, most);
        if going == 0 {
            // This heap is a spare now.
            if let Some(h) = pool.heaps[heap].as_mut() {
                h.empty_since = Some(now);
            }
            Vec::new()
        } else {
            // The kind has its spares: this heap goes, and so do the spares
            // beyond what the kind keeps now (fewer once the PC's free
            // memory fell under [`SPARES_FREE`]).
            let mut released: Vec<Heap> = pool.heaps[heap].take().into_iter().collect();
            going -= 1;
            for slot in &mut pool.heaps {
                if going == 0 {
                    break;
                }
                if slot.as_ref().is_some_and(Heap::empty)
                    && let Some(h) = slot.take()
                {
                    released.push(h);
                    going -= 1;
                }
            }
            released
        }
    };
    // Dropped outside the lock: the host's release of the heaps.
    for h in released {
        release(kind, h, false);
    }
}

/// How many of a kind's empty heaps go when one more empties beside
/// `other_spares` empty ones, with the kind keeping `most` spares: none
/// while the one that emptied can be a spare, else that one and the spares
/// beyond `most`.
fn heaps_going(other_spares: usize, most: usize) -> usize {
    if other_spares < most { 0 } else { other_spares - most + 1 }
}

/// How many empty heaps (spares) a kind keeps for the next buffers: one of
/// the card's memory; of the PC's memory (upload, read-back, shared), up to
/// `COGNAC_PC_HEAP_SPARES` (default [`PC_SPARES`]; `1` is the one spare of
/// before) while the PC has [`SPARES_FREE`] or more free (`free`, asked only
/// here), up to two from 3 to 4 GiB, and one under 3 GiB. A new heap
/// of PC memory costs the thread that makes it a page fault for each of its 4 KiB pages inside the
/// driver's making (32,768 for 128 MiB, 94 to 146 ms in `CreateHeap` on an
/// RTX 3060; made again soon after a release, none): in a city run on a
/// 32 GB PC, each burst of uploads that needed one more heap than the spare
/// made it, and frames of 34,000 to 73,000 page faults (110 to 212 ms) stood
/// where one or two heaps were made. The spares go back once idle
/// ([`trim_idle`]), as the one spare did. The variable is for comparing the
/// two and goes once the default is confirmed.
fn spares_most(kind: usize, free: impl FnOnce() -> Option<u64>) -> usize {
    static ASKED: OnceLock<usize> = OnceLock::new();
    if kind == Kind::Card as usize {
        return 1;
    }
    let most = *ASKED.get_or_init(|| {
        let most = parse_spares(std::env::var("COGNAC_PC_HEAP_SPARES").ok().as_deref());
        tracing::info!(
            most,
            "placed buffers: empty heaps of the PC's memory kept for the next buffers, each kind, while the PC has 4 GiB \
             free; up to two from 3 to 4 GiB (COGNAC_PC_HEAP_SPARES; 1 keeps one)"
        );
        most
    });
    spares_for(kind, most, free)
}

/// [`spares_most`] with the variable's count `most`.
fn spares_for(kind: usize, most: usize, free: impl FnOnce() -> Option<u64>) -> usize {
    if kind == Kind::Card as usize || most <= 1 {
        return 1;
    }
    match free() {
        Some(bytes) if bytes >= SPARES_FREE => most,
        Some(bytes) if bytes >= SPARES_PAIR_FREE => 2,
        _ => 1,
    }
}

/// `COGNAC_PC_HEAP_SPARES`: a count from 1 to 8; unset, empty or anything else
/// is [`PC_SPARES`].
fn parse_spares(value: Option<&str>) -> usize {
    value.and_then(|v| v.trim().parse::<usize>().ok()).filter(|n| (1..=8).contains(n)).unwrap_or(PC_SPARES)
}

/// [`spares_most`]'s default for the kinds of the PC's memory, and the free
/// memory it asks for more than one.
const PC_SPARES: usize = 3;
const SPARES_FREE: u64 = 4 << 30;
// Keep a second spare through moderate memory pressure. Across all three
// PC heap kinds this retains at most 384 MiB more than the one-spare rule.
const SPARES_PAIR_FREE: u64 = 3 << 30;

/// The host's release of `h`, a heap of `kind` with every piece free, taken
/// out of its pool already (so nothing cuts from it): counted, and said to
/// the account. Called with no lock held.
///
/// The driver's release of 128 MiB (its pages unmapped and given back) is
/// handed to the layer's reaper thread (`crate::host::reap_now`), as the
/// releases of upload buffers are: [`put_back`] runs where a buffer is let
/// go and [`trim_idle`] before a submission starts, both on the threads
/// that make the frame. Nothing names the heap any more (every piece is
/// free and it left its pool under the lock), so when it goes is the
/// reaper's affair. Its bytes are not counted against the reaper's budget
/// (`0`): that budget bounds the upload memory it holds back, and a heap
/// waits there only until the thread runs; a whole heap is larger than the
/// budget and would otherwise always be released here. With
/// `COGNAC_OPT_RELEASE_HELD=0` (no reaper) it is released here, as before.
fn release(kind: usize, h: Heap, idle: bool) {
    let place = if kind == Kind::Card as usize { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc };
    crate::hostmem::heap_of_pieces_gone(place, HEAP);
    COUNT[3].fetch_add(1, Ordering::Relaxed);
    if idle {
        COUNT[4].fetch_add(1, Ordering::Relaxed);
    }
    crate::host::reap_now(0, Released(h.heap));
}

/// A released heap on its way to the reaper thread ([`release`]).
struct Released(#[allow(dead_code)] ID3D12Heap);
// SAFETY: D3D12 heaps are free-threaded (as `Pool`'s), and this one is no
// longer named by anything of the layer's: only its release is left.
unsafe impl Send for Released {}

/// Keep one empty heap of each system memory kind while RAM has room.
fn idle_spare_floor(kind: usize, free: Option<u64>) -> usize {
    usize::from(kind != Kind::Card as usize && free.is_some_and(|bytes| bytes >= SPARES_FREE))
}

/// Gives back spares idle for [`IDLE_MS`] and [`IDLE_FRAMES`] above the
/// idle floor, and any beyond the current capacity ([`spares_most`]).
/// Called once a second before a submission starts ([`crate::host`]).
/// Only empty heaps leave their pool, under its lock, as in [`put_back`].
/// `COGNAC_OPT_IDLE_HEAPS=0` skips this sweep.
pub(crate) fn trim_idle() {
    if !crate::perf_flags::opt_idle_heaps() {
        return;
    }
    let mut idle: Vec<(usize, Heap)> = Vec::new();
    let mut surplus: Vec<(usize, Heap)> = Vec::new();
    {
        let mut pools = pools();
        // Sample once per sweep, only if a system memory kind has a spare.
        let mut free = None;
        for (kind, pool) in pools.iter_mut().enumerate() {
            let mut spares = pool.heaps.iter().flatten().filter(|h| h.empty()).count();
            if spares == 0 {
                continue;
            }
            let free_bytes = if kind == Kind::Card as usize {
                None
            } else {
                *free.get_or_insert_with(|| crate::host::physical_ram().map(|(available, _)| available))
            };
            let floor = idle_spare_floor(kind, free_bytes);
            for slot in &mut pool.heaps {
                if spares <= floor {
                    break;
                }
                if slot.as_ref().is_some_and(|h| h.idle(|m| crate::host::long_ago(m, IDLE_MS, IDLE_FRAMES)))
                    && let Some(h) = slot.take()
                {
                    idle.push((kind, h));
                    spares -= 1;
                }
            }
            // Spares beyond what the kind keeps now go at once, idle or not.
            if spares > 1 {
                let most = spares_most(kind, || free_bytes);
                let mut going = spares.saturating_sub(most);
                for slot in &mut pool.heaps {
                    if going == 0 {
                        break;
                    }
                    if slot.as_ref().is_some_and(Heap::empty)
                        && let Some(h) = slot.take()
                    {
                        surplus.push((kind, h));
                        going -= 1;
                    }
                }
            }
        }
    }
    let n = idle.len() + surplus.len();
    for (kind, h) in idle {
        release(kind, h, true);
    }
    for (kind, h) in surplus {
        release(kind, h, false);
    }
    if n > 0 {
        tracing::debug!(
            heaps = n,
            mb = (n as u64 * HEAP) >> 20,
            "placed buffers: spare heaps nothing took a piece of for {} s, or beyond what their kind keeps with the \
             PC's free memory now, went back to the system",
            IDLE_MS / 1000
        );
    }
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Piece::query, add_ref: Piece::add_ref, release: Piece::release };

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let len = piece_len(size)?;
    let (heap, number, at) = take(device, kind, len)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a heap of ours and a piece of it nothing else lies in.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in the heap, in bytes (on 64 KiB, a tile's size).
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most the largest piece a buffer is cut from)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
pub(crate) fn tiles(device: &ID3D12Device, kind: Kind, pool: crate::hostmem::Pool, len: u64) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles { heap, number, at, len, kind, pool })
}

/// For the session's line (`crate::sessionwatch`): of the heaps held, those
/// in the card's memory and those in the PC's, the empty ones among all
/// (the kinds' spares), and the spares let go idle since the start
/// ([`trim_idle`]).
pub(crate) fn spares() -> [u64; 4] {
    let pools = pools();
    let held = |card: bool| -> u64 {
        pools
            .iter()
            .enumerate()
            .filter(|&(kind, _)| (kind == Kind::Card as usize) == card)
            .map(|(_, p)| p.heaps.iter().flatten().count() as u64)
            .sum()
    };
    let empty = pools.iter().map(|p| p.heaps.iter().flatten().filter(|h| h.empty()).count() as u64).sum();
    [held(true), held(false), empty, COUNT[4].load(Ordering::Relaxed)]
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools().iter().map(|p| p.heaps.iter().flatten().count() as u64).sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL};

    use super::*;

    #[test]
    fn idle_spare_floor_depends_on_memory_kind_and_headroom() {
        let upload = Kind::Upload as usize;
        assert_eq!(idle_spare_floor(upload, Some(SPARES_FREE)), 1);
        assert_eq!(idle_spare_floor(upload, Some(SPARES_FREE - 1)), 0);
        assert_eq!(idle_spare_floor(upload, None), 0);
        assert_eq!(idle_spare_floor(Kind::Card as usize, Some(SPARES_FREE)), 0);
    }

    #[test]
    fn a_piece_is_whole_steps_up_to_the_largest() {
        assert_eq!(piece_len(0), Some(STEP));
        assert_eq!(piece_len(STEP + 1), Some(2 * STEP));
        assert_eq!(piece_len(MOST - 1), Some(MOST));
        assert_eq!(piece_len(MOST), Some(MOST));
        // Larger buffers are committed, not placed.
        assert_eq!(piece_len(MOST + 1), None);
    }

    /// A heap as large as its largest piece: that piece fills it and
    /// leaves no free piece behind.
    #[test]
    fn a_heap_filled_by_one_piece_is_empty_once_it_is_back() {
        let mut free = Free::first_taken(MOST, MOST);
        assert!(free.pieces.is_empty());
        assert!(!free.empty(MOST));
        assert_eq!(free.fit(STEP), None);
        free.give_back(0, MOST);
        assert!(free.empty(MOST));
        assert_eq!(free.pieces.iter().collect::<Vec<_>>(), [(&0, &MOST)]);
    }

    #[test]
    fn a_heap_is_empty_only_after_its_last_piece_is_back() {
        let mut free = Free::first_taken(HEAP, STEP);
        let mut taken = vec![(0, STEP)];
        for len in [3 * STEP, 8 * STEP, 100 * STEP] {
            let (at, n) = free.fit(len).expect("room");
            free.take(at, n, len);
            taken.push((at, len));
        }
        // The rest of the heap, so that no byte is free.
        let (at, n) = free.fit(STEP).expect("room");
        free.take(at, n, n);
        taken.push((at, n));
        assert_eq!(free.bytes, 0);
        // Back out of order, the last one between two free pieces.
        for &i in &[0, 2, 4, 1] {
            let (at, len) = taken[i];
            free.give_back(at, len);
            assert!(!free.empty(HEAP));
        }
        let (at, len) = taken[3];
        free.give_back(at, len);
        assert!(free.empty(HEAP));
        assert_eq!(free.pieces.iter().collect::<Vec<_>>(), [(&0, &HEAP)]);
    }

    /// The card's kind keeps one spare; the PC's kinds keep up to three
    /// while the PC has 4 GiB free, one with less or no figure, and the
    /// variable's count from 1 to 8.
    #[test]
    fn spares_by_kind_and_free_memory() {
        const GB: u64 = 1 << 30;
        assert_eq!(spares_for(Kind::Card as usize, PC_SPARES, || Some(20 * GB)), 1);
        for kind in [Kind::Upload as usize, Kind::ReadBack as usize, Kind::Shared as usize] {
            assert_eq!(spares_for(kind, PC_SPARES, || Some(5 * GB)), PC_SPARES, "kind {kind}");
            assert_eq!(spares_for(kind, 8, || Some(5 * GB)), 8, "kind {kind}");
            assert_eq!(spares_for(kind, 1, || Some(5 * GB)), 1, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || Some(3 * GB)), 2, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || Some(3 * GB - 1)), 1, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || Some(4 * GB - 1)), 2, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || Some(4 * GB)), PC_SPARES, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || None), 1, "kind {kind}");
        }
        assert_eq!(parse_spares(None), PC_SPARES);
        assert_eq!(parse_spares(Some("")), PC_SPARES);
        assert_eq!(parse_spares(Some(" 1 ")), 1);
        assert_eq!(parse_spares(Some("8")), 8);
        assert_eq!(parse_spares(Some("0")), PC_SPARES);
        assert_eq!(parse_spares(Some("9")), PC_SPARES);
        assert_eq!(parse_spares(Some("many")), PC_SPARES);
    }

    /// A heap that empties stays as a spare while its kind has fewer than it
    /// keeps; else it goes with the spares beyond them, so a kind whose
    /// count fell (the PC's free memory under 4 GiB) comes down to it.
    #[test]
    fn an_emptied_heap_goes_with_the_spares_beyond_the_count() {
        assert_eq!(heaps_going(0, 1), 0);
        assert_eq!(heaps_going(1, 1), 1);
        assert_eq!(heaps_going(2, 3), 0);
        assert_eq!(heaps_going(3, 3), 1);
        // Three spares kept with 4 GiB free, then less free: one stays.
        assert_eq!(heaps_going(3, 1), 3);
        assert_eq!(heaps_going(8, 3), 6);
    }

    /// A heap of the tests' pools, named by a number no other has; `len`
    /// bytes of it taken from its start.
    fn numbered(id: u32, len: u64) -> Heap<u32> {
        Heap { heap: id, free: Free::first_taken(HEAP, len), empty_since: None }
    }

    fn never() -> u64 {
        panic!("the clock is read only while the next heap rests")
    }

    #[test]
    fn the_next_upload_heap_is_asked_for_once_as_the_room_runs_low() {
        let mut pool = Pool::<u32>::new();
        // No room at all: the take that finds it so makes its heap itself,
        // and leaves room for three more of the largest pieces.
        assert_eq!(pool.take_piece(MOST), None);
        assert_eq!(pool.install(numbered(1, MOST)), 0);
        assert_eq!(pool.room(8), 3);
        assert!(!pool.asks_ahead(never));
        assert_eq!(pool.take_piece(MOST), Some((1, 0, MOST)));
        assert_eq!(pool.room(8), AHEAD_ROOM);
        assert!(!pool.asks_ahead(never), "two of the largest still fit");
        assert_eq!(pool.take_piece(STEP), Some((1, 0, 2 * MOST)));
        assert!(pool.asks_ahead(never), "one of the largest fits now");
        assert_eq!(pool.ahead, Ahead::Asked);
        // Asked for once, however many pieces are taken until it is there.
        assert_eq!(pool.take_piece(MOST), Some((1, 0, 2 * MOST + STEP)));
        assert!(!pool.asks_ahead(never));
        // It is there: the next pieces come from what is left of the first
        // heap while that has room, then from it.
        assert_eq!(pool.install(numbered(2, 0)), 1);
        pool.ahead = Ahead::Idle;
        assert_eq!(pool.take_piece(STEP), Some((1, 0, 3 * MOST + STEP)));
        assert!(!pool.asks_ahead(never));
        assert_eq!(pool.take_piece(MOST), Some((2, 1, 0)));
        // A kind no more heaps can be made of asks for none.
        pool.growth = Growth::Unsupported;
        while pool.take_piece(MOST).is_some() {}
        assert_eq!(pool.room(1), 0);
        assert!(!pool.asks_ahead(never));
    }

    /// Free space in pieces smaller than the largest is no room for one.
    #[test]
    fn the_room_is_counted_in_whole_large_pieces() {
        let mut pool = Pool::<u32>::new();
        pool.install(numbered(1, 0));
        // Every other half of a largest piece taken: half the heap is free,
        // and no largest piece fits.
        for i in 0..HEAP / MOST {
            let h = pool.heaps[0].as_mut().expect("the heap");
            let (at, n) = h.free.pieces.iter().next_back().map(|(&a, &n)| (a, n)).expect("room");
            let (want, half) = (i * MOST, MOST / 2);
            assert_eq!(at, want);
            h.free.take(at, n, half);
            // (The half behind it stays free, apart from the next.)
            let rest = h.free.pieces.remove(&(want + half)).expect("the rest");
            h.free.pieces.insert(want + half, half);
            if rest > half {
                h.free.pieces.insert(want + MOST, rest - half);
            }
        }
        assert_eq!(pool.heaps[0].as_ref().map(|h| h.free.bytes), Some(HEAP / 2));
        assert_eq!(pool.room(1), 0);
        assert!(pool.asks_ahead(never));
    }

    /// Want of memory is of the moment: one refusal does not end a kind's
    /// heaps for the run. (As VODKA's
    /// `transient_memory_pressure_does_not_disable_a_pool_for_the_session`.)
    #[test]
    fn a_heap_refused_for_want_of_memory_is_asked_for_again_a_second_later() {
        let no_memory = Some(E_OUTOFMEMORY);
        assert!(Growth::Ready.allowed(never));
        let rests = Growth::Ready.failed(no_memory, 100);
        assert!(!rests.allowed(|| 1_099));
        assert!(rests.allowed(|| 1_100));
        // Refused once more: a second more.
        assert_eq!(rests.failed(no_memory, 1_100), Growth::RetryAfter(2_100));
        // Any other error, or neither an error nor a heap: the host makes none.
        let others = [E_INVALIDARG, E_NOTIMPL, windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED];
        for error in others.map(Some).into_iter().chain([None]) {
            let unsupported = rests.failed(error, 1_100);
            assert!(!unsupported.allowed(|| u64::MAX), "{error:?}");
            assert_eq!(unsupported.failed(no_memory, 1_200), Growth::Unsupported);
            assert_eq!(Growth::Ready.failed(error, 1_100), Growth::Unsupported);
        }
    }

    /// The way of the buffers ([`take`]) through a want of memory: those that
    /// find room in the heaps there are take it all the while, the others are
    /// committed, one a second asks for a heap, and once it is made all is as
    /// before.
    #[test]
    fn a_pool_goes_through_a_want_of_memory_and_comes_back() {
        let no_memory = Some(E_OUTOFMEMORY);
        let mut pool = Pool::<u32>::new();
        assert_eq!(pool.offer(MOST, never), None, "its first heap is to be made");
        pool.install(numbered(1, HEAP - STEP));
        assert_eq!(pool.offer(MOST, never), None, "no room: the next one is");
        assert!(pool.refused(no_memory, 10_000), "said");
        assert_eq!(pool.offer(MOST, || 10_999), Some(None), "committed, and no heap is asked for");
        assert_eq!(pool.offer(STEP, never), Some(Some((1, 0, HEAP - STEP))), "there is room for this one");
        assert_eq!(pool.offer(STEP, || 10_999), Some(None));
        // Every second one asks, and as long as none is to be had it is not
        // said again.
        for second in 11..15 {
            assert_eq!(pool.offer(MOST, || second * 1_000), None);
            assert!(!pool.refused(no_memory, second * 1_000));
            assert_eq!(pool.offer(MOST, || second * 1_000 + 999), Some(None));
        }
        assert_eq!(pool.offer(MOST, || 15_000), None);
        assert_eq!(pool.install(numbered(2, MOST)), 1);
        assert_eq!(pool.growth, Growth::Ready);
        assert_eq!(pool.offer(MOST, never), Some(Some((2, 1, MOST))));
        // The next want of memory is said as the first was; a host that makes
        // none any more, once.
        assert!(pool.refused(no_memory, 20_000));
        assert!(pool.refused(None, 21_000) && !pool.refused(None, 22_000));
        assert!(!pool.refused(no_memory, 23_000));
        assert_eq!(pool.offer(HEAP, || u64::MAX), Some(None));
    }

    /// The thread that makes the next upload heap ahead: asked for nothing
    /// while the kind rests after a refusal, and again after it, so that the
    /// heap is not made by a buffer a frame waits for. What that thread cannot
    /// have is its own affair: it does not keep a buffer that needs a heap from
    /// asking.
    #[test]
    fn the_next_heap_is_asked_for_ahead_again_after_a_refusal() {
        let no_memory = Some(E_OUTOFMEMORY);
        let mut pool = Pool::<u32>::new();
        pool.install(numbered(1, 3 * MOST));
        assert!(pool.refused(no_memory, 10_000));
        assert!(pool.take_piece(STEP).is_some());
        assert!(pool.room(AHEAD_ROOM) < AHEAD_ROOM && !pool.asks_ahead(|| 10_999));
        assert_eq!(pool.ahead, Ahead::Idle);
        assert!(!pool.wants_one(|| 10_999), "nor made by the thread, asked just before the refusal");
        assert!(pool.asks_ahead(|| 11_000));
        assert_eq!(pool.ahead, Ahead::Asked);
        // Made there: an empty heap like any other, and the kind's rest ends.
        assert!(pool.wants_one(|| 11_000));
        assert_eq!(pool.install(numbered(2, 0)), 1);
        pool.ahead = Ahead::Idle;
        assert_eq!(pool.growth, Growth::Ready);
        assert_eq!(pool.offer(MOST, never), Some(Some((2, 1, 0))));
        // Not to be had there (the PC's memory is short of what a heap made
        // ahead asks for): a buffer with no room has one made all the same.
        pool.ahead = Ahead::Rests(60_000);
        assert_eq!(pool.offer(HEAP, never), None);
        // A host that makes none: never asked ahead either.
        pool.ahead = Ahead::Idle;
        pool.growth = Growth::Unsupported;
        while pool.take_piece(MOST).is_some() {}
        assert!(!pool.asks_ahead(|| u64::MAX) && !pool.wants_one(|| u64::MAX));
    }

    #[test]
    fn a_heap_that_was_not_to_be_had_rests_before_it_is_asked_for_again() {
        let mut ahead = Ahead::Rests(5_000);
        assert!(!ahead.ask(|| 4_999));
        assert_eq!(ahead, Ahead::Rests(5_000));
        assert!(ahead.ask(|| 5_000));
        assert_eq!(ahead, Ahead::Asked);
        assert!(!ahead.ask(never));
        // Never again where none can be made ahead at all.
        assert!(!Ahead::Rests(u64::MAX).ask(|| u64::MAX - 1));
    }

    #[test]
    fn a_heap_is_made_ahead_only_with_memory_and_commit_to_spare() {
        const LEAST: u64 = SPARES_FREE + HEAP;
        let total = 32 << 30;
        // The city session whose heap took 108 ms: 7.8 GB free, 19 GB of
        // commit left.
        assert!(room_ahead(Some((7800 << 20, total)), Some((37_800 << 20, 56_700 << 20))));
        assert!(room_ahead(Some((LEAST, total)), Some((total - LEAST, total))));
        assert!(!room_ahead(Some((LEAST - 1, total)), Some((0, total))));
        assert!(!room_ahead(Some((total, total)), Some((total - LEAST + 1, total))));
        // Past the limit (it shrank), or not known: none.
        assert!(!room_ahead(Some((total, total)), Some((total + 1, total))));
        assert!(!room_ahead(None, Some((0, total))));
        assert!(!room_ahead(Some((total, total)), None));
    }

    /// Takes, returns, releases and heaps made ahead in any order: a piece
    /// handed out never meets one still held, whichever heap it is of; a
    /// heap made ahead is a new one; one at most is under way, and none is
    /// made while the room is not low.
    #[test]
    fn no_piece_of_a_heap_made_ahead_or_before_is_handed_out_twice() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut pool = Pool::<u32>::new();
        let mut ids = 0u32;
        let mut held: Vec<(HeldPiece<u32>, u64)> = Vec::new();
        let (mut ahead, mut demanded, mut asks, mut released) = (0, 0, 0, 0);
        for step in 0..8_000u64 {
            // What is held swings between a few pieces and some sixty: the
            // pool grows by several heaps and gives them back.
            let many = if step / 500 % 2 == 0 { 60 } else { 4 };
            let mut touched = None;
            match next(8) {
                // The host destroys a buffer.
                0..4 if held.len() > many || (next(2) == 0 && !held.is_empty()) => {
                    let ((id, number, at), len) = held.swap_remove(next(held.len() as u64) as usize);
                    let spares = pool.heaps.iter().flatten().filter(|h| h.empty()).count();
                    let h = pool.heaps[number].as_mut().expect("a heap with a piece held stays");
                    assert_eq!(h.heap, id);
                    h.free.give_back(at, len);
                    // Beyond the spares it goes, its number free again.
                    if h.empty() && heaps_going(spares, PC_SPARES) > 0 {
                        pool.heaps[number] = None;
                        released += 1;
                    }
                    touched = Some(number);
                }
                // One is placed.
                0..7 => {
                    let len = match next(4) {
                        0 => MOST,
                        1 => STEP,
                        _ => STEP * (1 + next(MOST / STEP)),
                    };
                    let piece = pool.take_piece(len).unwrap_or_else(|| {
                        ids += 1;
                        demanded += 1;
                        (ids, pool.install(numbered(ids, len)), 0)
                    });
                    let (id, number, at) = piece;
                    assert!(at + len <= HEAP);
                    for &((other, n, from), size) in &held {
                        assert!(other != id || at + len <= from || from + size <= at, "step {step}: a held piece was handed out");
                        assert!((other == id) == (n == number), "step {step}: a number names one heap at a time");
                    }
                    held.push((piece, len));
                    let under_way = pool.ahead == Ahead::Asked;
                    if pool.asks_ahead(|| step) {
                        asks += 1;
                        assert!(!under_way && pool.room(AHEAD_ROOM) < AHEAD_ROOM);
                        assert_eq!(pool.ahead, Ahead::Asked);
                    }
                    touched = Some(number);
                }
                // The thread that makes heaps ahead has its turn.
                _ if pool.ahead == Ahead::Asked => {
                    if pool.room(AHEAD_ROOM) < AHEAD_ROOM {
                        ids += 1;
                        ahead += 1;
                        let number = pool.install(numbered(ids, 0));
                        assert!(held.iter().all(|((id, n, _), _)| *id != ids && *n != number), "a heap made ahead has no piece held");
                        touched = Some(number);
                    }
                    pool.ahead = Ahead::Idle;
                }
                _ => {}
            }
            // Every byte of a heap is free or held, once.
            if let Some(number) = touched {
                let out: u64 = held.iter().filter(|((_, n, _), _)| *n == number).map(|(_, len)| len).sum();
                assert_eq!(pool.heaps[number].as_ref().map_or(HEAP, |h| h.free.bytes) + out, HEAP);
            }
        }
        assert!(ahead > 10 && ahead <= asks, "{ahead} heaps made ahead, {asks} asked for");
        assert!(demanded > 0 && released > 10, "{demanded} made where they were needed, {released} released");
    }

    /// A spare goes only once it is empty and emptied long enough ago; a
    /// heap with a piece taken, or one that has not emptied, never does,
    /// whatever the clock says.
    #[test]
    fn only_a_spare_left_empty_long_enough_is_idle() {
        let long_ago = |m: u64| m <= 10;
        let mut free = Free::first_taken(HEAP, STEP);
        // A piece taken: not idle, however long ago anything happened.
        assert!(!idle_spare(&free, None, long_ago));
        assert!(!idle_spare(&free, Some(0), long_ago));
        free.give_back(0, STEP);
        assert!(free.empty(HEAP));
        // Empty, but never marked as emptied (a heap being made): kept.
        assert!(!idle_spare(&free, None, long_ago));
        // Emptied just now: kept, as the spare for the next buffers.
        assert!(!idle_spare(&free, Some(11), long_ago));
        // Emptied long enough ago: it goes.
        assert!(idle_spare(&free, Some(10), long_ago));
    }
}
