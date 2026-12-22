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
//! kind of the PC's while the PC has 4 GiB free, two from 1.25 GiB, `COGNAC_PC_HEAP_SPARES`:
//! [`spares_most`]): made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A spare idle for [`IDLE_MS`] and [`IDLE_FRAMES`] (no piece taken of
//! it, no other heap of its kind emptied) goes too ([`trim_idle`], once a
//! second). When the PC has at least 1.25 GiB free, one spare of each system
//! memory kind stays ready for later bursts: creating a heap can stall the
//! thread that needs it, and a thread of its own makes the next one when the
//! room in the heaps there are comes to an end ([`ahead`]). `COGNAC_OPT_IDLE_HEAPS=0` skips the sweep.
//! A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **Tiles have heaps of their own**, small ones ([`TILE_HEAP`]). A streamed place's geometry is
//! let go when the player leaves it, but for the pieces the next place shares, and in heaps of
//! 128 MiB beside the frame's buffers those held nearly every heap: a drive on an RTX 3060 had 18
//! heaps, 2.3 GB, for 1.0 GB of pieces after its first change of scene, for the rest of the run.
//! Large chunks (streamed geometry's, the positions') and ray tracing's 64 KiB ones lie apart, so
//! that a structure of a few KiB does not hold a heap of geometry.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before).
const HEAP: u64 = 128 << 20;
/// The size of a heap of the PC's memory: half of the card's, since its
/// making faults every page of it in (94 to 155 ms for 128 MiB on an RTX
/// 3060), on the thread that needs a piece where [`ahead`] was not in time.
const PC_HEAP: u64 = 64 << 20;
const MOST: u64 = 32 << 20;
/// The size of a heap of tiles ([`Kind::Tiles`], [`Kind::SmallTiles`]), and the most of one kind's
/// spares, 32 MiB of them.
const TILE_HEAP: u64 = 16 << 20;
const TILE_SPARES: usize = 2;
/// The chunks that go to [`Kind::SmallTiles`]: those under this.
const SMALL_TILES: u64 = 1 << 20;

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
    /// The card's memory for tiles of reserved buffers ([`tiles`]), in large chunks.
    Tiles = 4,
    /// The same, in chunks under [`SMALL_TILES`].
    SmallTiles = 5,
}

/// How many [`Kind`]s there are.
const KINDS: usize = 6;

/// Whether the heaps of the kind at `kind` lie in the card's memory.
fn on_card(kind: usize) -> bool {
    [Kind::Card, Kind::Tiles, Kind::SmallTiles].iter().any(|&k| k as usize == kind)
}

/// The size of a heap of the kind at `kind`.
fn heap_size(kind: usize) -> u64 {
    match kind {
        _ if kind == Kind::Tiles as usize || kind == Kind::SmallTiles as usize => TILE_HEAP,
        _ if on_card(kind) => HEAP,
        _ => PC_HEAP,
    }
}

impl Kind {
    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if on_card(self as usize) { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc }
    }
}

struct Heap {
    heap: ID3D12Heap,
    size: u64,
    free: Free,
    /// While it is empty: the moment it emptied (`crate::host::moment`);
    /// `None` while a piece of it is taken.
    empty_since: Option<u64>,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free.empty(self.size)
    }

    /// Whether it is a spare nothing took a piece of since `idle` says of
    /// the moment it emptied ([`trim_idle`]).
    fn idle(&self, idle: impl Fn(u64) -> bool) -> bool {
        idle_spare(&self.free, self.size, self.empty_since, idle)
    }
}

/// [`Heap::idle`] apart from the heap: empty, and emptied at a moment that
/// `idle` says is long enough ago.
fn idle_spare(free: &Free, size: u64, empty_since: Option<u64>, idle: impl Fn(u64) -> bool) -> bool {
    free.empty(size) && empty_since.is_some_and(idle)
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

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// Said once: no more heaps of this kind can be made.
    refused: bool,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

static POOLS: Mutex<[Pool; KINDS]> = Mutex::new([const { Pool { heaps: Vec::new(), refused: false } }; KINDS]);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released, of them spares released idle.
static COUNT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn pools() -> std::sync::MutexGuard<'static, [Pool; KINDS]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

type HeldPiece = (ID3D12Heap, usize, u64);

impl Pool {
    /// No heap has room for the largest piece left ([`MOST`]).
    fn room_ends(&self) -> bool {
        !self.heaps.iter().flatten().any(|h| h.free.bytes >= MOST && h.free.fit(MOST).is_some())
    }

    /// Whether the next heap of `kind` is to be made now, ahead of its use.
    /// Uploads: as soon as no heap of theirs stands empty. A burst takes more
    /// than the last of a heap at once, and the making (33 to 71 ms for 64
    /// MiB) begun at the heap's end held 22 of 28 of them on the thread that
    /// needed the piece, in the four minutes of a run on an RTX 3060.
    fn wants_next(&self, kind: usize) -> bool {
        self.room_ends() || kind == Kind::Upload as usize && !self.heaps.iter().flatten().any(Heap::empty)
    }

    fn take_piece(&mut self, len: u64) -> Option<HeldPiece> {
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
}

// At most one thread grows a given PC-memory pool at a time. The others
// check again after the driver returns: its 128 MiB heap may fit all their
// requests, each of which takes no more than 32 MiB. Threads that find
// room on the first lookup, frees and other heap kinds never wait here.
static PC_GROW: [Mutex<()>; KINDS] = [const { Mutex::new(()) }; KINDS];

/// Cut a piece from the fullest suitable heap, growing the pool on a miss.
/// Keep the pool lock out of CreateHeap so existing space remains usable.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<HeldPiece> {
    let index = kind as usize;
    {
        let pool = &mut pools()[index];
        let piece = pool.take_piece(len);
        let last = !on_card(index) && pool.wants_next(index);
        if piece.is_some() || pool.refused {
            if last && !pool.refused {
                ahead(kind);
            }
            return piece;
        }
    }
    let _pc_growth = if on_card(index) {
        None
    } else {
        let growth = PC_GROW[index].lock().unwrap_or_else(|e| e.into_inner());
        {
            let pool = &mut pools()[index];
            let piece = pool.take_piece(len);
            if piece.is_some() || pool.refused {
                return piece;
            }
        }
        Some(growth)
    };
    grow(device, kind, len)
}

/// Whether the PC has the memory for one more heap of its own beside what the
/// title asks for: a gigabyte free, and half of one of commit.
fn room_ahead(ram: Option<(u64, u64)>, commit: Option<(u64, u64)>) -> bool {
    ram.is_some_and(|(available, _)| available >= 1 << 30)
        && commit.is_some_and(|(used, limit)| limit.saturating_sub(used) >= 512 << 20)
}

/// Has a heap of the PC's memory made for `kind` on a thread of its own, as a
/// spare, when the room in its heaps comes to an end ([`Pool::room_ends`]):
/// made where the piece was needed, two of them stood in one frame of 406 ms
/// (a mission's start, 153 and 156 ms). One at a time, and none while the PC
/// has no room for it ([`room_ahead`]).
fn ahead(kind: Kind) {
    static ASKED: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
    static MAKER: OnceLock<Option<std::sync::mpsc::Sender<Kind>>> = OnceLock::new();
    /// Tenths of a second since the start.
    fn tenths() -> u64 {
        crate::host::moment() & 0xffff_ffff
    }
    // One request in the air for each kind; asked again after 300 ms, so a
    // PC short of memory is not looked at at every piece.
    let now = tenths();
    let asked = &ASKED[kind as usize];
    let at = asked.load(Ordering::Relaxed);
    if now < at || asked.compare_exchange(at, u64::MAX, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let maker = MAKER.get_or_init(|| {
        let (send, take) = std::sync::mpsc::channel::<Kind>();
        let made = std::thread::Builder::new().name("larp-heaps".into()).spawn(move || {
            for kind in take {
                make_ahead(kind);
                ASKED[kind as usize].store(tenths() + 3, Ordering::Relaxed);
            }
        });
        made.ok().map(|_| send)
    });
    if let Some(maker) = maker {
        let _ = maker.send(kind);
    }
}

fn make_ahead(kind: Kind) {
    let Some(host) = crate::host::host_if_initialized() else { return };
    if !room_ahead(crate::host::physical_ram(), crate::host::system_commit()) {
        return;
    }
    // A thread that needs a heap meanwhile waits for this one.
    let _growth = PC_GROW[kind as usize].lock().unwrap_or_else(|e| e.into_inner());
    let wanted = {
        let pool = &pools()[kind as usize];
        !pool.refused && pool.wants_next(kind as usize)
    };
    if wanted {
        let _ = grow(&host.device, kind, 0);
    }
}

fn room_for_upload_spare(ram: Option<(u64, u64)>, commit: Option<(u64, u64)>) -> bool {
    matches!(ram, Some((available, total)) if available >= 8 << 30 && total >= 24 << 30)
        && matches!(commit, Some((used, limit)) if limit.saturating_sub(used) >= 8 << 30)
}

/// Move a single 64 MiB system-memory upload heap creation off the first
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
            if pool.refused || !pool.heaps.iter().any(Option::is_some) || pool.heaps.iter().flatten().any(Heap::empty) {
                return;
            }
        }
        let start = std::time::Instant::now();
        if grow(&host.device, Kind::Upload, 0).is_some() {
            tracing::info!("world load: prepared one 64 MiB upload spare in {} us", start.elapsed().as_micros());
        }
    });
}

#[test]
fn a_heap_is_made_ahead_only_with_a_gigabyte_and_commit_to_spare() {
    let ram = |mb: u64| Some((mb << 20, 32 << 30));
    let commit = |left: u64| Some(((52 << 30) - (left << 20), 52 << 30));
    assert!(room_ahead(ram(1300), commit(900)));
    assert!(!room_ahead(ram(900), commit(900)));
    assert!(!room_ahead(ram(1300), commit(400)));
    assert!(!room_ahead(None, commit(900)));
    assert!(!room_ahead(ram(1300), None));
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
    let (reuse, next, offset) = take(&host.device, Kind::Upload, PC_HEAP).unwrap();
    let warm = start.elapsed();
    assert_eq!((next, offset), (index, 0));
    assert_eq!(heap, reuse);
    put_back(Kind::Upload as usize, index, 0, PC_HEAP);
    eprintln!("64 MiB D3D12 upload heap: create {cold:?}, reuse {warm:?}");
}

/// A zero length requests an empty spare. Failure to speculate must
/// never disable subsequent allocations for this pool.
#[track_caller]
fn grow(device: &ID3D12Device, kind: Kind, len: u64) -> Option<HeldPiece> {
    let size = heap_size(kind as usize);
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card | Kind::Tiles | Kind::SmallTiles => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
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
    let Some(heap) = made.ok().and(heap) else {
        if len == 0 {
            return None;
        }
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        if !pool.refused {
            pool.refused = true;
            tracing::warn!(kind = kind as usize, "no heap for placed buffers: buffers of this kind are committed from now on");
        }
        return None;
    };
    let elapsed = start.elapsed();
    if elapsed.as_millis() >= 8 {
        tracing::info!("placed heap {} MiB kind {} (0 GPU, 1 upload, 2 readback, 3 shared, 4 tiles, 5 small tiles), warm {}, create {} us",
            size >> 20, kind as usize, len == 0, elapsed.as_micros());
    }
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(
        device,
        &heap,
        if on_card(kind as usize) { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers".into());
    let made = Heap {
        heap: heap.clone(),
        size,
        free: Free::first_taken(size, len),
        empty_since: (len == 0).then(crate::host::moment),
    };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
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
/// here), up to two from 1.25 to 4 GiB, and one under that. A new heap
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
    if on_card(kind) {
        return spares_for(kind, 1, free);
    }
    let most = *ASKED.get_or_init(|| {
        let most = parse_spares(std::env::var("COGNAC_PC_HEAP_SPARES").ok().as_deref());
        tracing::info!(
            most,
            "placed buffers: empty heaps of the PC's memory kept for the next buffers, each kind, while the PC has 4 GiB \
             free; up to two from 1.25 to 4 GiB (COGNAC_PC_HEAP_SPARES; 1 keeps one)"
        );
        most
    });
    spares_for(kind, most, free)
}

/// [`spares_most`] with the variable's count `most`.
fn spares_for(kind: usize, most: usize, free: impl FnOnce() -> Option<u64>) -> usize {
    if kind == Kind::Tiles as usize || kind == Kind::SmallTiles as usize {
        return TILE_SPARES;
    }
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
// A 32 GB PC with a browser open has 1 to 2 GiB free through a whole run:
// a second spare is kept down to there. Across all three PC heap kinds
// this retains at most 192 MiB more than the one-spare rule.
const SPARES_PAIR_FREE: u64 = 1280 << 20;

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
    let place = if on_card(kind) { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc };
    crate::hostmem::heap_of_pieces_gone(place, h.size);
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
    usize::from(!on_card(kind) && free.is_some_and(|bytes| bytes >= SPARES_PAIR_FREE))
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
            let free_bytes = if on_card(kind) {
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
    let bytes: u64 = idle.iter().chain(&surplus).map(|(_, h)| h.size).sum();
    for (kind, h) in idle {
        release(kind, h, true);
    }
    for (kind, h) in surplus {
        release(kind, h, false);
    }
    if n > 0 {
        tracing::debug!(
            heaps = n,
            mb = bytes >> 20,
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

/// The kind of heap a chunk of `len` bytes is cut from; `None` where it is no whole number of
/// tiles or larger than a heap.
fn tile_kind(len: u64) -> Option<Kind> {
    if len == 0 || !len.is_multiple_of(STEP) || len > TILE_HEAP {
        return None;
    }
    Some(if len < SMALL_TILES { Kind::SmallTiles } else { Kind::Tiles })
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most [`TILE_HEAP`]) of a heap of the card's
/// memory for `pool`, with no buffer in it; `None` where it is larger or no heap has room and
/// none can be made.
pub(crate) fn tiles(device: &ID3D12Device, pool: crate::hostmem::Pool, len: u64) -> Option<Tiles> {
    let kind = tile_kind(len)?;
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
            .filter(|&(kind, _)| on_card(kind) == card)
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
    use super::*;

    #[test]
    fn idle_spare_floor_depends_on_memory_kind_and_headroom() {
        let upload = Kind::Upload as usize;
        assert_eq!(idle_spare_floor(upload, Some(SPARES_PAIR_FREE)), 1);
        assert_eq!(idle_spare_floor(upload, Some(SPARES_PAIR_FREE - 1)), 0);
        assert_eq!(idle_spare_floor(upload, None), 0);
        assert_eq!(idle_spare_floor(Kind::Card as usize, Some(SPARES_FREE)), 0);
    }

    /// Large and small chunks lie in heaps apart, all of them in the
    /// card's memory, and a heap of tiles goes back once its own size is
    /// free, not a buffer heap's.
    #[test]
    fn tiles_lie_in_small_heaps_of_their_own() {
        assert!(matches!(tile_kind(STEP), Some(Kind::SmallTiles)));
        assert!(matches!(tile_kind(SMALL_TILES), Some(Kind::Tiles)));
        assert!(matches!(tile_kind(4 << 20), Some(Kind::Tiles)));
        assert!(tile_kind(0).is_none() && tile_kind(STEP + 1).is_none() && tile_kind(TILE_HEAP + STEP).is_none());
        for kind in [Kind::Tiles, Kind::SmallTiles] {
            assert!(on_card(kind as usize));
            assert_eq!(heap_size(kind as usize), TILE_HEAP);
            assert_eq!(spares_for(kind as usize, PC_SPARES, || Some(u64::MAX)), TILE_SPARES);
        }
        assert_eq!(heap_size(Kind::Card as usize), HEAP);
        for kind in [Kind::Upload, Kind::ReadBack, Kind::Shared] {
            assert_eq!(heap_size(kind as usize), PC_HEAP);
        }
        // The largest piece still fits a heap of the PC's twice.
        assert!(MOST * 2 <= PC_HEAP);
        assert!(!on_card(Kind::Shared as usize));
        let mut free = Free::first_taken(TILE_HEAP, 4 << 20);
        free.give_back(0, 4 << 20);
        assert!(free.empty(TILE_HEAP) && !free.empty(HEAP));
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
            assert_eq!(spares_for(kind, PC_SPARES, || Some(SPARES_PAIR_FREE)), 2, "kind {kind}");
            assert_eq!(spares_for(kind, PC_SPARES, || Some(SPARES_PAIR_FREE - 1)), 1, "kind {kind}");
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

    /// A spare goes only once it is empty and emptied long enough ago; a
    /// heap with a piece taken, or one that has not emptied, never does,
    /// whatever the clock says.
    #[test]
    fn only_a_spare_left_empty_long_enough_is_idle() {
        let long_ago = |m: u64| m <= 10;
        let mut free = Free::first_taken(HEAP, STEP);
        // A piece taken: not idle, however long ago anything happened.
        assert!(!idle_spare(&free, HEAP, None, long_ago));
        assert!(!idle_spare(&free, HEAP, Some(0), long_ago));
        free.give_back(0, STEP);
        assert!(free.empty(HEAP));
        // Empty, but never marked as emptied (a heap being made): kept.
        assert!(!idle_spare(&free, HEAP, None, long_ago));
        // Emptied just now: kept, as the spare for the next buffers.
        assert!(!idle_spare(&free, HEAP, Some(11), long_ago));
        // Emptied long enough ago: it goes.
        assert!(idle_spare(&free, HEAP, Some(10), long_ago));
    }
}
