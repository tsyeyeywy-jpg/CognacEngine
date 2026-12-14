//! Streamed resources' physical chunks: written once by the loader, final
//! from their placement to their release. The mechanism is
//! `crate::finals` (class [`Class::Streamed`]); this module holds what the
//! pager says.
//!
//! **What the title says.** Every streamed resource is placed by its
//! store's place function on the streaming thread, and every place
//! function ends with `xmem_pager_writeback_ranges_if_unaliased_q(map)`
//! (0x1450F75C0, its 31 callers): the walk of the map's physical chunks
//! that writes their cache lines back on the console when the pager's two
//! windows are one. No place function writes a physical chunk, and no code
//! of the title's was found that writes one afterwards. A chunk goes back
//! to the pager through `xmem_stream_free_single_chunk_q(address, size,
//! is_physical)` (0x144F8EB60), or, below 0x801 bytes (a chunk of the tiny
//! slab, whose 4 KiB block goes back through that function only when it
//! empties) and for a map with a page count, through
//! `xmem_resource_map_release_q` (0x144F8EA40), which walks the map's
//! chunks. A freed range can be handed out again at once, also to owners
//! that write it and are never placed (external allocations of the request
//! pool, whose tiny chunks come from the same slab).
//!
//! **What is done with it.** The front end detours the three functions
//! (`larp_game::hooks`, per build) and tells this module of each placed
//! physical chunk ([`placed`]) and each released one ([`released`]). A
//! placed chunk's range is final with a new generation; a placement over a
//! final range replaces it (the tiny slab handing a range to another
//! resource), a release ends it, and so does a write of the layer's own
//! (a buffer placed in a chunk keeps its file's bind flags, so the GPU may
//! write one). The pages of a placed chunk that hold only loaded textures'
//! bytes, which are on the card under their handles from the place on,
//! have their content given up or are kept clean, as `COGNAC_STREAM_GIVE_UP`
//! and the PC's free memory decide ([`placed`]). The pieces of the buffers whose memory lies
//! in a chunk are released by the allocator, when the memory comes back to
//! it (`crate::pager`, `crate::pieces`).
//!
//! **Where the GPU reads a chunk.** A buffer placed in a chunk is read at
//! its piece's address (`crate::pieces`), not in the chunk. The map names a
//! chunk by its address in the pager's CPU window (window A); the title's
//! remaining conversions move an address `x` with `A <= x < A + size` to
//! `x - A + B` in the GPU window (window B), reading
//! `xmem_pager_cpu_window_A` (0x149E1DAC0), `xmem_pager_window_size`
//! (0x149E1DAC8) and `xmem_pager_gpu_window_B` (0x149E1DAD0); the arena is
//! published as both windows (`crate::pager`). The registry holds ranges at
//! the addresses the GPU is given ([`Windows::bound`]), for an arena
//! address that reaches the card with no piece; host copies are keyed by
//! the address bound.
//!
//! Diagnostics builds count it in the frame lines ([`report`]);
//! `COGNAC_STREAMED_FINAL_CHECK=1` checks the title's statement
//! (`crate::finals`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use crate::finals::{Class, Ended};

/// The pager's windows, as the title's globals hold them at a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    /// Window A's base (`xmem_pager_cpu_window_A`).
    pub cpu: usize,
    /// The bytes of each window (`xmem_pager_window_size`).
    pub size: usize,
    /// Window B's base (`xmem_pager_gpu_window_B`).
    pub gpu: usize,
}

impl Windows {
    /// The address the GPU is given for title address `at`: moved from
    /// window A to window B, as `gctx_set_root_srv` does; else itself.
    pub(crate) fn bound(&self, at: usize) -> usize {
        if at >= self.cpu && at - self.cpu < self.size { at - self.cpu + self.gpu } else { at }
    }
}

/// The windows last told ([`placed`], [`released`]): our own writes into
/// window A are found in the registry through them.
static WINDOWS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn windows() -> Option<Windows> {
    let w = Windows { cpu: WINDOWS[0].load(Relaxed), size: WINDOWS[1].load(Relaxed), gpu: WINDOWS[2].load(Relaxed) };
    (w.size != 0).then_some(w)
}

fn note_windows(w: Windows) {
    if WINDOWS[1].load(Relaxed) == w.size && WINDOWS[0].load(Relaxed) == w.cpu && WINDOWS[2].load(Relaxed) == w.gpu {
        return;
    }
    WINDOWS[0].store(w.cpu, Relaxed);
    WINDOWS[2].store(w.gpu, Relaxed);
    WINDOWS[1].store(w.size, Relaxed);
    tracing::debug!(
        cpu = format_args!("{:#x}", w.cpu),
        gpu = format_args!("{:#x}", w.gpu),
        size = format_args!("{:#x}", w.size),
        "streamed chunks: the pager's windows (a chunk's range is kept at its window-B address, which the GPU is given)"
    );
}

/// The window-B address of title address `at` if it lies in window A (a
/// write of ours there meets a chunk's final range at that address).
pub(crate) fn alias(at: usize) -> Option<usize> {
    let w = windows()?;
    let bound = w.bound(at);
    (bound != at).then_some(bound)
}

/// Diagnostics: placements and releases told.
#[cfg(feature = "diagnostics")]
static TOLD: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The title placed a resource whose physical chunks are `chunks`
/// (address in window A as its map names it, bytes): each is final from
/// now on, with a new generation, in place of any final range it overlaps.
/// Called by the front end's detour of
/// `xmem_pager_writeback_ranges_if_unaliased_q`, on the thread whose place
/// constructors ran.
///
/// **The loaded textures' pages.** The place's loaded textures were handed
/// out with their bytes, detiled into upload memory then
/// (`crate::mips::hand_out_loaded`), and noted for this thread. Here the
/// 4 KiB pages that lie wholly inside those of this place's chunks
/// (`crate::mips::placed_pages`) have their content given up to the system
/// with the range left committed ([`give_up`]) or are kept, marked clean
/// ([`keep_softly`]), as `COGNAC_STREAM_GIVE_UP` and the PC's free memory
/// decide ([`gives_up_now`]). Nothing reads such a page
/// after the place: its bytes are textures', whose views and objects are
/// the handles' (a view or an object in a resource's chunk is counted,
/// `crate::mips`); the write watch counts only writes; a final range is
/// read only by a host copy that passes over it (and by the check, at such
/// a copy); a piece's system copy (`crate::pieces`) is a buffer's, and the
/// page holds no buffer's byte. A later hand-out of the range writes it as
/// ever.
pub fn placed(windows: Windows, chunks: &[(usize, usize)]) {
    let _zone = larp_tracy::zone_fine!("streamed: chunks placed");
    note_windows(windows);
    #[cfg(feature = "diagnostics")]
    TOLD[0].fetch_add(1, Relaxed);
    let chunks: Vec<(usize, usize)> = chunks.iter().copied().filter(|&(title, size)| title != 0 && size != 0).collect();
    // In window A, where the title's memory is.
    let given = crate::mips::placed_pages(&chunks);
    crate::mips::placed_arena_textures(&chunks);
    for &(title, size) in &chunks {
        let start = windows.bound(title);
        let Some(end) = start.checked_add(size) else { continue };
        crate::finals::make(Class::Streamed, start, end, title, "a placement");
    }
    if gives_up_now() {
        give_up(&given);
    } else {
        keep_softly(&given);
    }
}

/// What is done with loaded textures' pages at their place
/// (`COGNAC_STREAM_GIVE_UP`, read once): given up at once ([`GiveUp::Always`]:
/// `on`, `1`, the layer's way before), kept ([`GiveUp::Never`]: `off`, `0`),
/// or given up only while the PC's free memory is low ([`GiveUp::Auto`]:
/// unset, `auto`, anything else; [`auto_gives_up`]). Under Wine `auto` gives
/// them up at every place, as before: kept pages cannot be marked clean
/// there ([`keep_softly`]), so they would stay dirty until the title
/// releases their chunks. The switch is for measuring `auto` against the
/// old way; it goes, `auto` staying, once a run of the city has confirmed
/// `auto` (fewer page faults, no memory shortage).
///
/// A page given up holds nothing at its next hand-out: the storage read that
/// fills it takes a demand-zero fault for each 4 KiB it writes (the system
/// finds, zeroes and maps a page in the reading thread), and the give-up
/// itself takes the pages out of the working set, which flushes their
/// translations on every processor that runs a thread of the process. Every
/// texture the title streams goes through both, so the arena's warm pages
/// (`crate::pager`) saved nothing for them. A page kept is written in place
/// at its next hand-out. Kept pages are marked clean ([`keep_softly`]:
/// `MEM_RESET`, on Windows): they stay in the working set, and the system
/// evicts them under memory pressure without a page file write (a later
/// touch then takes the demand-zero fault a given-up page takes). So what
/// keeping costs is
/// memory the system can take back cheaply: a loaded texture's bytes stay
/// resident in the PC as well as on the card until the title releases their
/// chunk (at most the title's pool budget in all) or the system needs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GiveUp {
    Always,
    Never,
    Auto,
}

fn parse_give_up(value: Option<&str>) -> GiveUp {
    match value.map(str::trim) {
        Some(s) if s == "1" || s.eq_ignore_ascii_case("on") || s.eq_ignore_ascii_case("always") => GiveUp::Always,
        Some(s) if s == "0" || s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("never") => GiveUp::Never,
        _ => GiveUp::Auto,
    }
}

/// Whether the streaming arena's free pages kept committed for reuse
/// (`crate::pager`, `COGNAC_STREAM_WARM_MB`) are marked clean once released,
/// as loaded textures' pages kept at their place are ([`keep_softly`], with
/// every `COGNAC_STREAM_GIVE_UP` mode): on Windows; never under Wine, where a
/// reset drops the pages at once (`madvise(MADV_DONTNEED)`), which would
/// undo what keeping them warm saves. `COGNAC_STREAM_WARM_MB=0` keeps no page
/// warm, so none is left dirty either.
pub(crate) fn warm_pages_kept_clean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| warm_pages_kept_clean_on(crate::host::on_wine()))
}

/// [`warm_pages_kept_clean`] on a host under Wine or not.
fn warm_pages_kept_clean_on(wine: bool) -> bool {
    !wine
}

/// The mode a host runs with `asked`: under Wine ([`keep_softly`] keeps
/// pages dirty there) `auto` gives them up at every place; an explicit
/// choice stands everywhere.
fn give_up_on_host(asked: GiveUp, wine: bool) -> GiveUp {
    if wine && asked == GiveUp::Auto { GiveUp::Always } else { asked }
}

/// The PC's free physical memory under which [`GiveUp::Auto`] gives pages
/// up: the larger of 2 GiB and a sixteenth of its memory (2 GiB of 16 or
/// 32 GB, 4 GiB of 64 GB). Kept pages are clean ([`keep_softly`]), so the
/// system takes them back without its page file once memory runs short;
/// the floor only stops adding to them then. (It was the larger of 4 GiB and
/// a sixth, 5.3 GB of 32 GB: a city run on a 32 GB PC recording video had
/// 5.2 GB free at the world's start and kept nothing for the whole run.)
fn low_floor(total: u64) -> u64 {
    (2u64 << 30).max(total / 16)
}

/// How far above [`low_floor`] the free memory must climb again before
/// [`GiveUp::Auto`] stops giving pages up, so that it does not flip at
/// every check near the floor.
const LOW_SLACK: u64 = 1 << 30;

/// Whether [`GiveUp::Auto`] gives pages up with `figures` (available and
/// total physical memory, none if the system gave no figures: then it does,
/// as before), `was_low` what it decided last.
fn auto_gives_up(figures: Option<(u64, u64)>, was_low: bool) -> bool {
    let Some((available, total)) = figures else { return true };
    if total == 0 {
        return true;
    }
    let floor = low_floor(total);
    if was_low { available < floor + LOW_SLACK } else { available < floor }
}

/// Bytes of loaded textures' pages kept resident at their place since the
/// start ([`gives_up_now`] false).
static KEPT: AtomicU64 = AtomicU64::new(0);

/// [`KEPT`].
pub(crate) fn kept_bytes() -> u64 {
    KEPT.load(Relaxed)
}

/// Whether this place gives its loaded textures' pages up ([`GiveUp`]);
/// [`GiveUp::Auto`] asks the system's free memory at most every half second.
fn gives_up_now() -> bool {
    static MODE: OnceLock<GiveUp> = OnceLock::new();
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    static ASKED_MS: AtomicU64 = AtomicU64::new(u64::MAX);
    static LOW: AtomicBool = AtomicBool::new(true);
    static FLIPS: AtomicU64 = AtomicU64::new(0);
    let mode = *MODE.get_or_init(|| {
        let asked = parse_give_up(std::env::var("COGNAC_STREAM_GIVE_UP").ok().as_deref());
        let mode = give_up_on_host(asked, crate::host::on_wine());
        if mode != asked {
            tracing::info!(
                "streamed memory: loaded textures' pages given up at every place, as before: under Wine kept pages \
                 cannot be marked clean (COGNAC_STREAM_GIVE_UP=off keeps them)"
            );
            return mode;
        }
        let floor = crate::host::physical_ram().map_or(0, |(_, total)| low_floor(total) >> 20);
        match mode {
            GiveUp::Auto => tracing::info!(
                "streamed memory: loaded textures' pages stay resident at their place while the PC has {floor} MB \
                 or more free, and are given up below that (COGNAC_STREAM_GIVE_UP: on gives them up at every place \
                 as before, off never)"
            ),
            GiveUp::Always => tracing::info!("streamed memory: loaded textures' pages given up at every place (COGNAC_STREAM_GIVE_UP)"),
            GiveUp::Never => tracing::info!("streamed memory: loaded textures' pages always stay resident (COGNAC_STREAM_GIVE_UP)"),
        }
        mode
    });
    match mode {
        GiveUp::Always => true,
        GiveUp::Never => false,
        GiveUp::Auto => {
            let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
            let asked = ASKED_MS.load(Relaxed);
            if asked != u64::MAX && now.saturating_sub(asked) < 500 {
                return LOW.load(Relaxed);
            }
            ASKED_MS.store(now, Relaxed);
            let figures = crate::host::physical_ram();
            let was = LOW.load(Relaxed);
            let low = auto_gives_up(figures, was && asked != u64::MAX);
            if LOW.swap(low, Relaxed) != low && asked != u64::MAX && FLIPS.fetch_add(1, Relaxed) < 16 {
                tracing::info!(
                    free_mb = figures.map_or(0, |(a, _)| a >> 20),
                    "streamed memory: loaded textures' pages {} (COGNAC_STREAM_GIVE_UP=auto)",
                    if low { "given up at their place: the PC's free memory is low" } else { "stay resident again" }
                );
            }
            low
        }
    }
}

/// `pages` (as for [`give_up`]) stay resident and are marked clean with
/// `VirtualAlloc(MEM_RESET)`: they stay in the working set, so the next
/// hand-out writes them with no fault, and the system may evict them when it
/// needs memory without writing them to the page file (their content is then
/// gone, which nothing needs, [`placed`]). Under Wine `MEM_RESET` drops the
/// pages at once (`madvise(MADV_DONTNEED)`), the give-up's cost, so there
/// they are kept as they are, dirty: only with `COGNAC_STREAM_GIVE_UP=off`
/// ([`gives_up_now`]). Counted in [`KEPT`].
fn keep_softly(pages: &[(usize, usize)]) {
    use windows_sys::Win32::System::Memory::{MEM_RESET, PAGE_NOACCESS, VirtualAlloc};
    if pages.is_empty() {
        return;
    }
    let bytes: u64 = pages.iter().map(|&(a, b)| (b - a) as u64).sum();
    KEPT.fetch_add(bytes, Relaxed);
    if crate::host::on_wine() {
        return;
    }
    let _zone = larp_tracy::zone!("streamed: loaded textures' pages kept clean");
    for &(a, b) in pages {
        // SAFETY: committed pages of a chunk the title just placed that hold
        // only loaded textures' bytes, which are on the card now and which
        // nothing reads here again ([`placed`]); the protection is ignored
        // for a reset. A refusal leaves them as they are (kept, dirty).
        let _ = unsafe { VirtualAlloc(a as *const _, b - a, MEM_RESET, PAGE_NOACCESS) };
    }
}

/// The content of `pages` (title memory, committed; sorted, apart) goes back
/// to the system, the range left committed: `DiscardVirtualMemory`, which
/// on Windows takes the pages out of the process's working set at once;
/// where it refuses, `VirtualAlloc` with `MEM_RESET` (under Wine both come
/// to `madvise(MADV_DONTNEED)` on the range: the memory goes back at once
/// and a later read finds zeros). What each did is counted
/// (`crate::mips::given_up`).
fn give_up(pages: &[(usize, usize)]) {
    use windows_sys::Win32::System::Memory::{DiscardVirtualMemory, MEM_RESET, PAGE_NOACCESS, VirtualAlloc};
    if pages.is_empty() {
        return;
    }
    let _zone = larp_tracy::zone!("streamed: loaded textures' pages given up");
    let (mut discarded, mut reset, mut refused) = (0u64, 0u64, 0u64);
    for &(a, b) in pages {
        let len = b - a;
        // SAFETY: committed pages of a chunk the title just placed that
        // hold only loaded textures' bytes, which are on the card now and
        // which nothing reads here again (above).
        let done = unsafe { DiscardVirtualMemory(a as *mut _, len) } == 0;
        if done {
            discarded += len as u64;
            continue;
        }
        // SAFETY: as above; the protection is ignored for a reset.
        let done = !unsafe { VirtualAlloc(a as *const _, len, MEM_RESET, PAGE_NOACCESS) }.is_null();
        if done {
            reset += len as u64;
        } else {
            refused += len as u64;
        }
    }
    crate::mips::given_up(discarded, reset, refused);
}

/// The title finished writing the vertices of a vertex-buffer editor copy
/// whose vertex buffer is `len` bytes at `memory` (0 if the owner has no
/// copy): its bytes go up into the buffer's piece (`crate::pieces`). Called
/// by the front end's detours of the three fill functions, after each
/// returns.
pub fn filled(windows: Windows, memory: usize, len: usize) {
    let _zone = larp_tracy::zone_fine!("streamed: filled");
    if memory == 0 || len == 0 {
        return;
    }
    note_windows(windows);
    crate::pieces::filled(memory, len);
}

/// Which of the title's releases a [`released`] is.
#[derive(Clone, Copy, Debug)]
pub enum Release {
    /// `xmem_stream_free_single_chunk_q` of a physical chunk.
    Chunk,
    /// A physical chunk of a map `xmem_resource_map_release_q` releases
    /// other than through that function.
    InMap,
}

/// The title gives the physical chunk at `title` (window A), `size` bytes,
/// back to the pager: what is final there stops being so. Called before
/// the title's function runs, so before the range can be handed out again.
pub fn released(windows: Windows, title: usize, size: usize, how: Release) {
    let _zone = larp_tracy::zone_fine!("streamed: released");
    // Textures the title placed there leave `crate::texevents`.
    crate::texevents::released(windows.bound(title), size.max(1));
    note_windows(windows);
    #[cfg(feature = "diagnostics")]
    TOLD[1].fetch_add(1, Relaxed);
    let start = windows.bound(title);
    crate::finals::end(
        start,
        start.saturating_add(size.max(1)),
        match how {
            Release::Chunk => Ended::Released,
            Release::InMap => Ended::ReleasedInMap,
        },
    );
}

/// The frame lines (diagnostics; `crate::finals::report`).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    use crate::finals::Reader;
    use crate::finals::counts::*;
    let c = take(Class::Streamed);
    let told: [u64; 2] = std::array::from_fn(|i| TOLD[i].swap(0, Relaxed));
    let per = |i: usize| c[i] as f64 / frames;
    let mb = |i: usize| c[i] as f64 / 1e6 / frames;
    let (now, now_bytes) = now(Class::Streamed);
    tracing::debug!(
        "  streamed chunks: now {} final ranges, {:.1} MB; per frame {:.1} placements of \
         {:.1} chunks ({:.2} MB), {:.1} releases; ranges ended by: a placement over them {:.1}, a release {:.1}, a \
         release in a map (tiny chunks, maps going back whole) {:.1}, a copy-back of shader writes {:.2}, another write \
         of ours {:.2}; {:.2} remaps of the runtime's over final ranges (nothing ended); since the start {} ranges \
         ended by copy-backs (final ranges the GPU wrote)",
        now,
        now_bytes as f64 / 1e6,
        told[0] as f64 / frames,
        per(MADE),
        mb(MADE_BYTES),
        told[1] as f64 / frames,
        per(ENDED + Ended::Replaced as usize),
        per(ENDED + Ended::Released as usize),
        per(ENDED + Ended::ReleasedInMap as usize),
        per(ENDED + Ended::CopiedBack as usize),
        per(ENDED + Ended::Written as usize),
        per(REMAPS),
        ever(Class::Streamed, EVER_COPIED_BACK),
    );
    tracing::debug!(
        "  streamed chunks per frame, not asked and not copied because final: buffer refreshes {:.0} pieces {:.2} MB \
         ({:.0} refreshes with nothing else to do), root views by size {:.0} pieces {:.2} MB ({:.0} whole); \
         copied once: buffer refreshes {:.0} ({:.2} MB), root views by size {:.0} ({:.2} MB); root views bound with a \
         size: {:.0} inside one final range, {:.1} partly in final ranges, {:.0} in none",
        per(SKIPS),
        mb(SKIP_BYTES),
        per(SKIPPED_WHOLE),
        per(SKIPS + 1),
        mb(SKIP_BYTES + 1),
        per(SKIPPED_WHOLE + 1),
        per(UPLOADS),
        mb(UPLOAD_BYTES),
        per(UPLOADS + 1),
        mb(UPLOAD_BYTES + 1),
        per(VIEWS_INSIDE),
        per(VIEWS_PARTLY),
        per(VIEWS_OUTSIDE),
    );
    let readers = ["other readers", "buffer refreshes", "root views by size"];
    tracing::debug!(
        "  streamed chunks per frame, read from title memory inside final ranges: {}; once per generation {:.2} MB; \
         by the check {:.2} MB",
        readers.iter().enumerate().map(|(i, w)| format!("{w} {:.2} MB", mb(READ_INSIDE + i))).collect::<Vec<_>>().join(", "),
        mb(READ_INSIDE + Reader::Once as usize),
        mb(READ_INSIDE + Reader::Check as usize),
    );
    if crate::finals::check::on(Class::Streamed) {
        tracing::debug!(
            "  streamed chunks checked (COGNAC_STREAMED_FINAL_CHECK) per frame: {:.0} ranges checksummed again \
             ({:.1} MB read for checksums in all); since the start {} ranges whose title bytes changed while final \
             (expected 0), {} whose bytes could not be read at their first copy (not checked)",
            per(CHECKS),
            mb(CHECK_BYTES),
            ever(Class::Streamed, EVER_CHANGED),
            ever(Class::Streamed, EVER_UNREADABLE),
        );
    }
}

#[cfg(test)]
mod give_up_tests {
    use super::*;

    #[test]
    fn the_variable_names_the_way() {
        assert_eq!(parse_give_up(None), GiveUp::Auto);
        assert_eq!(parse_give_up(Some("")), GiveUp::Auto);
        assert_eq!(parse_give_up(Some("auto")), GiveUp::Auto);
        assert_eq!(parse_give_up(Some("lots")), GiveUp::Auto);
        for on in ["1", "on", "ON", " always "] {
            assert_eq!(parse_give_up(Some(on)), GiveUp::Always, "{on}");
        }
        for off in ["0", "off", "Off", "never"] {
            assert_eq!(parse_give_up(Some(off)), GiveUp::Never, "{off}");
        }
    }

    /// Under Wine `auto` gives pages up at every place, as before (kept
    /// pages would stay dirty there); explicit choices stand on every host.
    #[test]
    fn wine_gives_up_unless_told_to_keep() {
        assert_eq!(give_up_on_host(GiveUp::Auto, true), GiveUp::Always);
        assert_eq!(give_up_on_host(GiveUp::Never, true), GiveUp::Never);
        assert_eq!(give_up_on_host(GiveUp::Always, true), GiveUp::Always);
        assert_eq!(give_up_on_host(GiveUp::Auto, false), GiveUp::Auto);
        assert_eq!(give_up_on_host(GiveUp::Never, false), GiveUp::Never);
    }

    /// The arena's warm pages are marked clean on Windows, never under Wine
    /// (a reset drops them there).
    #[test]
    fn warm_pages_are_kept_clean_on_windows_only() {
        assert!(warm_pages_kept_clean_on(false));
        assert!(!warm_pages_kept_clean_on(true));
    }

    #[test]
    fn auto_gives_up_only_while_free_memory_is_low() {
        const GB: u64 = 1 << 30;
        // The floor: 2 GiB, or a sixteenth of a large PC's memory.
        assert_eq!(low_floor(16 * GB), 2 * GB);
        assert_eq!(low_floor(32 * GB), 2 * GB);
        assert_eq!(low_floor(64 * GB), 4 * GB);
        // No figures: given up, as before.
        assert!(auto_gives_up(None, false));
        assert!(auto_gives_up(Some((20 * GB, 0)), false));
        // A 32 GB PC with 11 GB free keeps them, and so does the city run's
        // 5.2 GB (5344 MB) free; under 2 GiB free it gives them up.
        assert!(!auto_gives_up(Some((11 * GB, 32 * GB)), false));
        assert!(!auto_gives_up(Some((5344 << 20, 32 * GB)), false));
        assert!(auto_gives_up(Some((GB + GB / 2, 32 * GB)), false));
        // Once low, free memory must pass the floor by the slack to keep them again.
        let floor = low_floor(32 * GB);
        assert!(auto_gives_up(Some((floor + GB / 2, 32 * GB)), true));
        assert!(!auto_gives_up(Some((floor + GB / 2, 32 * GB)), false));
        assert!(!auto_gives_up(Some((floor + LOW_SLACK, 32 * GB)), true));
        // A 16 GB PC with 3 GB free keeps them; with 1.5 GB it gives them up.
        assert!(!auto_gives_up(Some((3 * GB, 16 * GB)), false));
        assert!(auto_gives_up(Some((GB + GB / 2, 16 * GB)), false));
    }
}
