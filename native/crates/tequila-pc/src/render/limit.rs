//! How much of the card's memory the game may take, and what goes beside it when that is not enough (`docs/PC_RENDER.md`, "A limit for the card's
//! memory").
//!
//! Windows says what it gives us of the card. The player may want the game to stay under less ([`set_most`]). And with [`set_beside`] the textures of the
//! files go into ordinary memory where the card would come nearer than a tenth to that: the card reads them there over the bus, which is slow, but
//! what it draws into and its structures for rays keep their places. (Without it Windows chooses what goes, and brings it back late.)
use std::sync::{Mutex, OnceLock, PoisonError};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Bytes the player lets the game have (0: what Windows gives).
static MOST: AtomicU64 = AtomicU64::new(0);
static BESIDE: AtomicBool = AtomicBool::new(false);
/// So much stays free under the limit at the least.
const FREE: u64 = 512 << 20;
/// So much of the PC's memory, and of what Windows can promise of it, is left to others.
const OTHERS: u64 = 2 << 30;

/// Published by the files worker from its local DXGI sample, after the player's cap. The other allocators need no driver call or lock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Pressure {
    Normal,
    Small,
    Tight,
}

const SMALL: u64 = 10 << 30;
static PRESSURE: AtomicU8 = AtomicU8::new(Pressure::Normal as u8);

/// Use the effective budget, including a player's cap. Zero means DXGI has no sample.
pub(super) fn tuned(room: u64) -> bool {
    (1..=(8 << 30)).contains(&room) && trims().tune_8gb
}

/// Match card::trim_short's entry margin for burst checks and unused textures.
pub(super) fn headroom(room: u64, fg: bool) -> u64 {
    if tuned(room) {
        if fg { 1024 << 20 } else { 768 << 20 }
    } else if room <= SMALL {
        1536 << 20
    } else {
        1 << 30
    }
}

impl Pressure {
    /// Reuse the worker's short-memory latch so heap release and cache trimming
    /// enter and leave Tight on the same sample, including the 256 MiB exit margin.
    pub(super) fn sample(room: u64, used: u64, was_short: bool, fg: bool) -> (Self, bool) {
        let tuned = tuned(room);
        let short = super::card::trim_short(was_short, used, room, fg, tuned || super::card::adaptive_trim());
        let tight = if tuned { short } else { room.saturating_sub(used) < headroom(room, fg) };
        let pressure = if room == 0 {
            Self::Normal
        } else if tight {
            Self::Tight
        } else if room <= SMALL {
            Self::Small
        } else {
            Self::Normal
        };
        (pressure, short)
    }

    pub(super) fn publish(self) {
        PRESSURE.store(self as u8, Relaxed);
    }
}

pub(super) fn pressure() -> Pressure {
    match PRESSURE.load(Relaxed) {
        _ if super::card::short() => Pressure::Tight,
        p if p == Pressure::Tight as u8 => Pressure::Tight,
        p if p == Pressure::Small as u8 => Pressure::Small,
        _ => Pressure::Normal,
    }
}

pub(super) struct Trims {
    pub tune_8gb: bool,
    pub cache: bool,
    pub burst: bool,
    pub heaps: bool,
    pub compact: bool,
    pub space: bool,
    pub targets: bool,
}

pub(super) fn trims() -> &'static Trims {
    static TRIMS: OnceLock<Trims> = OnceLock::new();
    TRIMS.get_or_init(|| {
        let on = |name| !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        Trims {
            tune_8gb: on("LARP_PC_8GB_TUNE"),
            cache: on("LARP_PC_VRAM_CACHE"),
            burst: on("LARP_PC_VRAM_BURST"),
            heaps: on("LARP_PC_VRAM_HEAPS"),
            compact: on("LARP_PC_VRAM_COMPACT"),
            space: on("LARP_PC_VRAM_SPACE"),
            targets: on("LARP_PC_VRAM_TARGETS"),
        }
    })
}

/// So much of the card's memory the game gets along with where that costs nothing anybody sees: textures that are not shown are kept only as far as
/// they fit below it ([`super::files`]), and holes between the files' textures are closed sooner ([`super::files_card`]). What is shown may take more:
/// this is no limit, no picture becomes coarser for it. `LARP_PC_VRAM_AIM_MB=<MiB>`; without it, or with 0, there is none.
pub(super) fn aim() -> Option<u64> {
    static AIM: OnceLock<Option<u64>> = OnceLock::new();
    *AIM.get_or_init(|| {
        let aim = aim_of(std::env::var("LARP_PC_VRAM_AIM_MB").ok().as_deref());
        if let Some(bytes) = aim {
            tracing::info!("PC renderer: the card's memory: textures nobody shows are kept as far as they fit under {} MiB", bytes >> 20);
        }
        aim
    })
}

fn aim_of(asked: Option<&str>) -> Option<u64> {
    asked.and_then(|v| v.trim().parse::<u64>().ok()).filter(|&mib| mib > 0).and_then(|mib| mib.checked_mul(1 << 20))
}

/// The game is to stay under so many MiB of the card's memory; none: under what Windows gives it. Counts at once.
pub(crate) fn set_most(mib: Option<u64>) {
    let bytes = mib.unwrap_or(0) << 20;
    if MOST.swap(bytes, Relaxed) != bytes {
        tracing::info!("PC renderer: the card's memory: {}", mib.map_or("as much as Windows gives".into(), |mib| format!("{mib} MiB at the most")));
    }
}

/// Textures of the files go into ordinary memory when the card's comes near its limit. Counts at once.
pub(crate) fn set_beside(on: bool) {
    if BESIDE.swap(on, Relaxed) != on {
        tracing::info!("PC renderer: textures go beside the card when its memory comes near the limit: {}", if on { "yes" } else { "no" });
    }
}

pub(crate) fn beside() -> bool {
    by_hand() || GUARDS.load(Relaxed)
}

/// Whether the player explicitly requested textures beside the card.
pub(crate) fn by_hand() -> bool {
    BESIDE.load(Relaxed)
}

/// SHI8 v1.4 Video Memory Guard: spills textures to system RAM temporarily only while VRAM stays full.
static GUARD: AtomicBool = AtomicBool::new(true);
static GUARDS: AtomicBool = AtomicBool::new(false);
const BRINK: u64 = 96 << 20;
const GUARDED: u64 = 256 << 20;
const ROOMY: i64 = 576 << 20;
const FULL_FOR: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Guard {
    full: Option<Instant>,
    on: bool,
}

impl Guard {
    fn look(&mut self, [used, room]: [u64; 2], now: Instant) -> bool {
        if room == 0 {
            return self.on;
        }
        if self.on {
            self.on = left_by(false, [used, room]) < ROOMY;
        } else if used + BRINK >= room {
            self.on = now.saturating_duration_since(*self.full.get_or_insert(now)) >= FULL_FOR;
        } else {
            self.full = None;
        }
        if self.on {
            self.full = None;
        }
        self.on
    }
}

pub(crate) fn set_guard(on: bool) {
    if GUARD.swap(on, Relaxed) != on {
        tracing::info!("SHI8: video memory guard {}", if on { "on" } else { "off" });
    }
}

pub(super) fn watch([used, room]: [u64; 2]) {
    static ONE: Mutex<Guard> = Mutex::new(Guard { full: None, on: false });
    let mut guard = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let on = if GUARD.load(Relaxed) && !by_hand() {
        guard.look([used, room], Instant::now())
    } else {
        *guard = Guard::default();
        false
    };
    if GUARDS.swap(on, Relaxed) != on {
        let what = if on { "card full: spilling textures temporarily" } else { "room recovered: textures stay on card" };
        tracing::info!("SHI8: video memory guard: {what} ({} of {} MiB)", used >> 20, room >> 20);
    }
}

/// Of so many bytes that there are, those the game may have.
pub(crate) fn of(bytes: u64) -> u64 {
    match MOST.load(Relaxed) {
        0 => bytes,
        most => bytes.min(most),
    }
}

/// What is left until textures go beside the card (below nought: what is over), with `used` bytes of a limit of `room`.
pub(super) fn left(stands: [u64; 2]) -> i64 {
    left_by(by_hand(), stands)
}

pub(super) fn left_by(by_hand: bool, [used, room]: [u64; 2]) -> i64 {
    let most = if by_hand { spill_at(room) } else { room.saturating_sub(GUARDED) };
    most as i64 - used as i64
}

fn spill_at(room: u64) -> u64 {
    room.saturating_sub((room / 10).max(FREE))
}

/// Show a separate target only when a cap or the texture placement policy sets one.
pub(super) fn target(budget: u64, room: u64, spill: bool) -> Option<u64> {
    if spill { Some(spill_at(room)) } else { (room < budget).then_some(room) }
}

/// Memory of the PC's own that only the card uses.
pub(super) fn ordinary() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

/// How much of the PC's memory is left, and of what Windows can promise of it: the less of both.
pub(crate) fn ordinary_left() -> Option<u64> {
    // SAFETY: a plain question with a structure that says how large it is.
    let said = unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some(all)
    };
    said.map(|all| all.ullAvailPhys.min(all.ullAvailPageFile))
}

/// Whether the PC has so many bytes of its memory for the card, with enough left for everybody else.
pub(super) fn ordinary_has(bytes: u64) -> bool {
    ordinary_left().is_some_and(|left| left >= bytes + OTHERS)
}

/// A mapped system heap consumes both Windows commit and the adapter's non-local budget.
/// Only ask on the slow path for a new heap. An unknown budget is no reason to risk paging.
pub(super) fn room_for_tiles(bytes: u64) -> bool {
    ordinary_has(bytes) && super::card::groups().is_some_and(|[_, non_local]| fits_beside(non_local, bytes))
}

fn fits_beside([budget, used]: [u64; 2], bytes: u64) -> bool {
    budget.saturating_sub(used).saturating_sub(FREE) >= bytes
}

/// When the engine last began to make all its pictures anew for another upscaler, with ANR before or after it.
static REMAKES: Mutex<Option<Instant>> = Mutex::new(None);
/// So long new buffers stay on a small card then while this much is left. The old pictures and what made them are still there, so the card looks full for a
/// moment, and 320 MiB of buffers came to lie beside it for the rest of the run: 7 frames a second in place of 20 on an RTX 3070 Ti of 8 GB.
const REMAKING: Duration = Duration::from_secs(10);
pub(super) const REMAKING_LEAST: u64 = 64 << 20;

pub(super) fn remakes() {
    *REMAKES.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

pub(super) fn remaking() -> bool {
    REMAKES.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|since| since.elapsed() < REMAKING)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_number_there_is_no_aim() {
        assert_eq!([None, Some(""), Some("0"), Some("six"), Some("-1")].map(aim_of), [None; 5]);
        assert_eq!(aim_of(Some(" 6144 ")), Some(6 << 30));
    }

    #[test]
    fn mapped_tiles_leave_room_in_the_non_local_budget_too() {
        const HEAP: u64 = 4 << 20;
        assert!(fits_beside([FREE + 2 * HEAP, HEAP], HEAP));
        assert!(!fits_beside([FREE + 2 * HEAP, HEAP + 1], HEAP));
        assert!(!fits_beside([0, 0], HEAP));
        assert!(!fits_beside([HEAP, 2 * HEAP], HEAP));
    }

    #[test]
    fn effective_budget_and_actual_headroom_both_count() {
        use Pressure::*;
        const GIB: u64 = 1 << 30;
        let pressure = |room, used, was_short| Pressure::sample(room, used, was_short, false).0;
        assert_eq!(pressure(0, GIB, true), Normal);
        assert_eq!(pressure(8 * GIB, 5 * GIB, false), Small);
        assert_eq!(pressure(8 * GIB, 9 * GIB, false), Tight);
        assert!(!tuned(0));
        assert!(!tuned(8 * GIB + 1));
        assert_eq!(pressure(10 * GIB, 10 * GIB - (1536 << 20), true), Small);
        assert_eq!(pressure(10 * GIB, 9 * GIB, false), Tight);
        for room in [12 * GIB, 16 * GIB, 24 * GIB] {
            assert_eq!(pressure(room, room - GIB, true), Normal);
            assert_eq!(pressure(room, room - GIB + 1, false), Tight);
        }
    }

    #[test]
    fn capped_eight_gib_budgets_recover_only_after_the_exit_margin() {
        use Pressure::*;
        const MIB: u64 = 1 << 20;
        for room in [7400 * MIB, 8 << 30] {
            for (fg, enter) in [(false, 768 * MIB), (true, 1024 * MIB)] {
                let mut short = false;
                let mut sample = |free| {
                    let (pressure, next) = Pressure::sample(room, room - free, short, fg);
                    short = next;
                    pressure
                };
                if !trims().tune_8gb {
                    assert_eq!(headroom(room, fg), 1536 * MIB);
                    assert_eq!(sample(1077 * MIB), Tight);
                    assert_eq!(sample(1536 * MIB), Small);
                    continue;
                }
                assert_eq!(headroom(room, fg), enter);
                assert_eq!(sample(1077 * MIB), Small);
                assert_eq!(sample(enter), Small);
                assert_eq!(sample(enter - 1), Tight);
                assert_eq!(sample(enter), Tight);
                assert_eq!(sample(enter + 256 * MIB - 1), Tight);
                assert_eq!(sample(enter + 256 * MIB), Small);
                assert_eq!(sample(enter + 1), Small);
            }
        }
    }

    #[test]
    fn the_panel_distinguishes_the_cap_and_spill_point_from_the_budget() {
        const GB: u64 = 1 << 30;
        assert_eq!(target(12 * GB, 12 * GB, false), None);
        assert_eq!(target(12 * GB, 10 * GB, false), Some(10 * GB));
        assert_eq!(target(12 * GB, 10 * GB, true), Some(9 * GB));
        assert_eq!(target(4 * GB, 4 * GB, true), Some(4 * GB - FREE));
    }

    #[test]
    fn a_tenth_stays_free_and_half_a_gigabyte_at_the_least() {
        const GIB: u64 = 1 << 30;
        assert_eq!(left_by(true, [4 * GIB, 10 * GIB]), 5 * GIB as i64);
        assert_eq!(left_by(true, [4 * GIB, 4 * GIB]), -(FREE as i64));
        assert_eq!(left_by(true, [GIB, 0]), -(GIB as i64));
        // Where only the guard sees to it, a quarter of a gigabyte does.
        assert_eq!(left_by(false, [4 * GIB, 10 * GIB]), (6 * GIB - GUARDED) as i64);
        assert_eq!(left_by(false, [4 * GIB, 4 * GIB]), -(GUARDED as i64));
        assert_eq!(left_by(false, [GIB, 0]), -(GIB as i64));
    }
}
