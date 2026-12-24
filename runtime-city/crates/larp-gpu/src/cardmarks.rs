//! How far the card is in the title's work (`COGNAC_CARD_MARKS=1`, off
//! unless asked): ahead of each draw and dispatch the card itself writes the
//! number that draw was recorded under into memory the CPU reads. When the
//! card stops for good, [`report`] names the draws and dispatches between
//! the last one everything before which had run and the last one begun: what
//! it stands in is among them. Two words a draw, and no more barriers than
//! before, so what runs beside what stays as it was.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::host::HostList;

/// Draws kept by number: more than the lists in the air hold.
const RING: usize = 1 << 15;
/// Draws named at most in a report.
const NAMED: u32 = 60;

struct Kept {
    number: AtomicU32,
    name: [AtomicUsize; 2],
    list: AtomicUsize,
    work: AtomicU64,
}

struct Made {
    _buffer: ID3D12Resource,
    va: u64,
    /// Word 0: the last draw begun; word 1: the last draw everything
    /// before which had run.
    words: usize,
    ring: Vec<Kept>,
}

// SAFETY: D3D12 objects are free-threaded; `words` is a persistent mapping.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

static NEXT: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static LAST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn made() -> Option<&'static Made> {
    static MADE: OnceLock<Option<Made>> = OnceLock::new();
    MADE.get_or_init(|| {
        if !larp_core::switch::on("COGNAC_CARD_MARKS") {
            return None;
        }
        let (buffer, data) = crate::host::host()?.shared_buffer(crate::hostmem::Pool::Diagnostics, 64)?;
        tracing::info!("card marks: the card notes each draw it begins and ends (COGNAC_CARD_MARKS)");
        // SAFETY: a live buffer.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        let ring = (0..RING)
            .map(|_| Kept {
                number: AtomicU32::new(0),
                name: [const { AtomicUsize::new(0) }; 2],
                list: AtomicUsize::new(0),
                work: AtomicU64::new(0),
            })
            .collect();
        Some(Made { _buffer: buffer, va, words: data as usize, ring })
    })
    .as_ref()
}

/// Ahead of a draw or dispatch with pipeline `p` on `list`.
pub(crate) fn at(list: &HostList, p: &crate::pipeline::host::HostPipeline) {
    let Some(m) = made() else { return };
    let Ok(l) = list.list.cast::<ID3D12GraphicsCommandList2>() else { return };
    let n = NEXT.fetch_add(1, Relaxed).wrapping_add(1);
    LAST.set(n);
    let name = p.card_name.get_or_init(|| Box::leak(crate::cardzones::name_of(p).into_boxed_str()));
    let k = &m.ring[n as usize % RING];
    k.name[0].store(name.as_ptr() as usize, Relaxed);
    k.name[1].store(name.len(), Relaxed);
    k.list.store(std::ptr::from_ref(list) as usize, Relaxed);
    k.work.store(0, Relaxed);
    k.number.store(n, Relaxed);
    let words = [0u64, 4].map(|o| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: m.va + o, Value: n });
    let modes = [D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT];
    // SAFETY: an open list; the buffer lives as long as the process.
    unsafe { l.WriteBufferImmediate(2, words.as_ptr(), Some(modes.as_ptr())) };
}

/// The vertices or groups of the draw last noted on this thread, `None` for
/// an indirect one.
pub(crate) fn work(size: Option<u64>) {
    if let Some(m) = made() {
        let n = LAST.get();
        let k = &m.ring[n as usize % RING];
        if k.number.load(Relaxed) == n {
            k.work.store(size.map_or(u64::MAX, |s| s + 1), Relaxed);
        }
    }
}

fn line(m: &Made, n: u32) -> String {
    let k = &m.ring[n as usize % RING];
    if k.number.load(Relaxed) != n {
        return "no longer kept".into();
    }
    // SAFETY: a leaked name's own pointer and length.
    let name = unsafe {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(k.name[0].load(Relaxed) as *const u8, k.name[1].load(Relaxed)))
    };
    let size = match k.work.load(Relaxed) {
        0 => "size not noted".to_owned(),
        u64::MAX => "indirect".to_owned(),
        s => format!("{} vertices or groups", s - 1),
    };
    format!("{name}, {size}, list {:#x}", k.list.load(Relaxed))
}

/// Says what the card stands in.
pub(crate) fn report() {
    let Some(m) = made() else { return };
    // SAFETY: the buffer's mapping, which the card writes.
    let [begun, ended] = [0, 1].map(|i| unsafe { (m.words as *const u32).add(i).read_volatile() });
    tracing::warn!("card marks: everything ahead of draw {ended} has run ({}), the last begun is {begun} ({})", line(m, ended), line(m, begun));
    // Lists are recorded side by side, so the numbers between belong to
    // several of them; the two ends' own lists are what matters.
    let lists = [begun, ended].map(|n| m.ring[n as usize % RING].list.load(Relaxed));
    let (from, to) = if begun.wrapping_sub(ended) < RING as u32 { (ended, begun) } else { (begun, ended) };
    let mut said = 0;
    for n in from..=to {
        if lists.contains(&m.ring[n as usize % RING].list.load(Relaxed)) && said < NAMED {
            said += 1;
            tracing::warn!("card marks:   {n}: {}", line(m, n));
        }
    }
    // And what follows in the list the last begun one is of.
    let mut after = 0;
    for n in to + 1..to.saturating_add(400) {
        if m.ring[n as usize % RING].list.load(Relaxed) == lists[0] && m.ring[n as usize % RING].number.load(Relaxed) == n && after < 6 {
            after += 1;
            tracing::warn!("card marks:   {n} (after it in its list): {}", line(m, n));
        }
    }
}
