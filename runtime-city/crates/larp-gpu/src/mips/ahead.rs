//! A change's host texture, made before the drain that first needs it.
//!
//! A texture of a mip handle is made by the first that asks for it, and that was the drain ahead of
//! a submission (`crate::host::Host::texture_send`) for nearly every one: on the thread that submits,
//! under the submission lock, with the frame waiting. Standing still that is a handful a frame. On
//! the way into a new street it is hundreds at once: in a drive of 2026-12-24 the longest stretches
//! of the submissions' beginning (20 to 86 ms) were nearly all in the seconds with thousands of new
//! levels.
//!
//! So the storage worker that landed and detiled a change's bytes makes the texture they go into
//! ([`here`]), as the texture thread does for the textures the title places itself, and a thread of
//! its own makes those of the changes that bring no bytes (levels dropped or kept, copied on the
//! card: [`aside`]), whose completion holds the handles' lock. The drain finds them made, or makes
//! what neither has reached. The same texture by the same call either way.
//!
//! What takes the time is not the texture (25 us) but the 16 MiB heap a texture finds no room
//! without: 6 to 8 ms, up to 35 ([`tests`], an RTX 3060). On another thread it is out of the way of
//! the one that submits, which waits for it neither in the driver (`crate::heaps`'s test of heaps
//! made aside) nor at the pool's lock (`crate::texheap`).
//!
//! `COGNAC_OPT_MIPS_AHEAD=0`: by the first that needs it, as before.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, Weak, mpsc};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::texevents::{Hosted, Maker};

/// Textures made here, the microseconds the longest took, and the same of those the drain made,
/// since the last line ([`counts`]).
static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// `hosted`'s texture, made now and counted if none needed it before.
fn made(hosted: &Hosted, by: Maker, at: usize) -> Option<&ID3D12Resource> {
    if !wanted(hosted) {
        return hosted.made();
    }
    let start = std::time::Instant::now();
    let texture = hosted.texture(by);
    MADE[at].fetch_add(1, Relaxed);
    MADE[at + 1].fetch_max(start.elapsed().as_micros() as u64, Relaxed);
    texture
}

/// Whether `hosted` still has to be made.
fn wanted(hosted: &Hosted) -> bool {
    hosted.made().is_none() && !hosted.unmade()
}

/// `hosted` made on this thread, which holds no lock.
pub(super) fn here(hosted: &Hosted) {
    if crate::perf_flags::MIPS_AHEAD.on() {
        let _ = made(hosted, Maker::Thread, 0);
    }
}

/// `hosted` made soon, on a thread for it.
pub(super) fn aside(hosted: &Arc<Hosted>) {
    static MAKER: OnceLock<mpsc::Sender<Weak<Hosted>>> = OnceLock::new();
    if !crate::perf_flags::MIPS_AHEAD.on() || !wanted(hosted) {
        return;
    }
    let maker = MAKER.get_or_init(|| {
        let (send, take) = mpsc::channel::<Weak<Hosted>>();
        // (With no such thread nothing takes them, and the drain makes them all.)
        let _ = std::thread::Builder::new().name("mip textures".into()).spawn(move || {
            // (one let go meanwhile is not made)
            take.into_iter().filter_map(|hosted| hosted.upgrade()).for_each(|hosted| here(&hosted));
        });
        send
    });
    let _ = maker.send(Arc::downgrade(hosted));
}

/// `hosted`'s texture for a drain, which makes it if neither has reached it. `None`: the host had no
/// memory for it.
pub(crate) fn drain(hosted: &Hosted) -> Option<&ID3D12Resource> {
    made(hosted, Maker::Drain, 2)
}

/// [`MADE`], begun anew.
pub(super) fn counts() -> [u64; 4] {
    std::array::from_fn(|i| MADE[i].swap(0, Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streamed(size: u32, mips: u32) -> Arc<Hosted> {
        let key = [3, 0, 0, 0, size, 0, size, 1 | mips << 16, 98, 1, 0, 0, 0, 0];
        let shape = crate::texevents::handle_shape(&key, 0).expect("a BC7 texture");
        Hosted::for_handle(&shape).expect("D3D12")
    }

    #[test]
    #[ignore = "requires a D3D12 adapter"]
    fn a_texture_asked_for_aside_is_made_once_by_whoever_comes_first() {
        let all: Vec<_> = (0..64).map(|_| streamed(256, 9)).collect();
        all.iter().for_each(aside);
        for hosted in &all {
            let drain = std::ptr::from_ref(hosted.texture(Maker::Drain).expect("memory for it"));
            here(hosted);
            assert_eq!(drain, std::ptr::from_ref(hosted.made().expect("made")));
        }
    }

    /// Textures of several sizes made and let go by four threads at once: every one gets a piece, and
    /// every piece goes back.
    #[test]
    #[ignore = "requires a D3D12 adapter: run alone"]
    fn threads_that_need_heaps_at_once_all_get_pieces() {
        drop(streamed(512, 10).texture(Maker::Drain).cloned());
        let taken = || crate::texheap::bytes().expect("the allocator")[1];
        let before = taken();
        std::thread::scope(|scope| {
            for thread in 0..4u32 {
                scope.spawn(move || {
                    let mut kept = Vec::new();
                    for i in 0..160u32 {
                        let (size, mips) = [(1024, 11), (512, 10), (256, 9), (2048, 12)][((i + thread) % 4) as usize];
                        let hosted = streamed(size, mips);
                        assert!(hosted.texture(Maker::Thread).is_some());
                        kept.push(hosted);
                        if i % 3 == 2 {
                            kept.swap_remove((i / 3) as usize % kept.len());
                        }
                    }
                });
            }
        });
        assert_eq!(taken(), before);
    }

    /// The submitting thread's part while another makes heaps: a texture let go and one made where
    /// there is room, in the same pool. A third makes upload heaps meanwhile, as a burst of
    /// streaming does: a heap of 1 to 2 ms then takes 9, and up to 24.
    #[test]
    #[ignore = "requires a D3D12 adapter; timing: run alone in release with --nocapture"]
    fn a_heap_in_the_making_holds_nobody_up() {
        use std::sync::atomic::AtomicBool;
        use std::time::{Duration, Instant};
        for aside in [false, true, false, true, false, true] {
            crate::texheap::heaps_aside(aside);
            let done = AtomicBool::new(false);
            let (took, mut waits) = std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !done.load(Relaxed) {
                        crate::heaps::one_upload_heap();
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
                let maker = scope.spawn(|| {
                    let mut waits = Vec::new();
                    let mut kept = Vec::new();
                    while !done.load(Relaxed) {
                        let hosted = streamed(1024, 11);
                        let start = Instant::now();
                        hosted.texture(Maker::Thread).expect("memory for it");
                        let took = start.elapsed().as_secs_f64() * 1e3;
                        if took > 0.5 {
                            waits.push(took);
                        }
                        kept.push(hosted);
                        if kept.len() == 400 {
                            kept.clear();
                        }
                    }
                    waits
                });
                let mut took = [Vec::new(), Vec::new()];
                let until = Instant::now() + Duration::from_secs(3);
                while Instant::now() < until {
                    let hosted = streamed(512, 10);
                    let start = Instant::now();
                    hosted.texture(Maker::Drain).expect("memory for it");
                    took[0].push(start.elapsed().as_secs_f64() * 1e3);
                    let start = Instant::now();
                    drop(hosted);
                    took[1].push(start.elapsed().as_secs_f64() * 1e3);
                    std::thread::sleep(Duration::from_micros(300));
                }
                done.store(true, Relaxed);
                (took, maker.join().expect("the maker"))
            });
            let line = |took: &mut Vec<f64>| {
                took.sort_by(f64::total_cmp);
                let at = |part: f64| took[((took.len() - 1) as f64 * part) as usize];
                let (half, most, nearly, longest) = (at(0.5), at(0.95), at(0.99), at(1.0));
                format!("median {half:.3} ms, 95% {most:.2}, 99% {nearly:.2}, longest {longest:.1} ({} of them)", took.len())
            };
            eprintln!("heaps made with the lock {}: {}", if aside { "free" } else { "held" }, line(&mut waits));
            for (what, mut took) in ["made where there is room", "let go"].into_iter().zip(took) {
                eprintln!("    a texture {what}: {}", line(&mut took));
            }
        }
        crate::texheap::heaps_aside(true);
    }

    /// What the submitting thread no longer does: a texture made, and one found made.
    #[test]
    #[ignore = "requires a D3D12 adapter; timing: run alone in release with --nocapture"]
    fn what_a_streamed_texture_costs_whoever_makes_it() {
        use std::time::Instant;
        for (size, mips) in [(128, 8), (256, 9), (512, 10), (1024, 11), (2048, 12)] {
            let count = if size > 1024 { 100 } else { 300 };
            let mut kept = Vec::new();
            for round in ["first", "again"] {
                let all: Vec<_> = (0..count).map(|_| streamed(size, mips)).collect();
                let mut took: Vec<f64> = all
                    .iter()
                    .map(|hosted| {
                        let start = Instant::now();
                        hosted.texture(Maker::Drain).expect("memory for it");
                        start.elapsed().as_secs_f64() * 1e6
                    })
                    .collect();
                let start = Instant::now();
                all.iter().for_each(|hosted| assert!(hosted.texture(Maker::Drain).is_some()));
                let found = start.elapsed().as_secs_f64() * 1e6 / f64::from(count);
                let sum: f64 = took.iter().sum();
                took.sort_by(f64::total_cmp);
                eprintln!(
                    "{size}x{size} {round}: {count} made in {:.1} ms; each {:.0} us, median {:.0}, longest {:.0}; found made {found:.2} us",
                    sum / 1e3,
                    sum / f64::from(count),
                    took[took.len() / 2],
                    took[took.len() - 1],
                );
                kept.push(all);
            }
        }
    }
}
