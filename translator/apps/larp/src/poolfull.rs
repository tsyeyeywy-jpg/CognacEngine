//! Redirects the title's element-pool `int3` trap (`title+0xC32642`) on full or
//! unbacked pool takes to its checked empty (0) return path, and logs power-of-two
//! occurrences.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use larp_game::hooks::PoolFull;

struct At {
    base: usize,
    p: PoolFull,
}

static AT: OnceLock<At> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static EMPTY_TAKES: AtomicU64 = AtomicU64::new(0);

type Take = extern "system" fn(u32, usize, *const usize, usize, u32) -> usize;

#[derive(Debug, Clone, Copy)]
struct Header {
    storage: usize,
    count: u32,
    in_use: u32,
    head: u32,
}

unsafe fn header(global: usize, p: &PoolFull) -> Option<Header> {
    let pool = unsafe { (global as *const usize).read_volatile() };
    if pool == 0 {
        return None;
    }
    let u32_at = |offset: usize| unsafe { ((pool + offset) as *const u32).read_volatile() };
    Some(Header {
        storage: unsafe { ((pool + p.storage_at) as *const usize).read_volatile() },
        count: u32_at(p.count_at),
        in_use: u32_at(p.in_use_at),
        head: u32_at(p.head_at),
    })
}

fn note_empty() {
    let Some(at) = AT.get() else { return };
    let Some(h) = (unsafe { header(at.base + at.p.pool, &at.p) }) else { return };
    let reason = if h.storage == 0 {
        format!("unbacked storage ({} elements)", h.count)
    } else if h.head == at.p.empty {
        format!("pool full ({}/{} in use)", h.in_use, h.count)
    } else {
        return;
    };
    let n = EMPTY_TAKES.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            "pool full: returned empty instead of trapping at title+{:#x}: {reason} ({n} so far)",
            at.p.trap.rva + 7,
        );
    }
}

extern "system" fn take(kind: u32, source: usize, key: *const usize, flag: usize, extra: u32) -> usize {
    let original: Take = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let got = original(kind, source, key, flag, extra);
    if got == 0 && !key.is_null() && unsafe { key.read() } != 0 {
        note_empty();
    }
    got
}

pub fn install(blake3_hex: &str, base: usize) {
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.pool_full) else {
        return;
    };
    let take_bytes = unsafe { std::slice::from_raw_parts((base + p.take.rva) as *const u8, p.take.entry.len()) };
    let trap_bytes = unsafe { std::slice::from_raw_parts((base + p.trap.rva) as *const u8, p.trap.old.len()) };
    if take_bytes != p.take.entry || trap_bytes != p.trap.old {
        tracing::warn!("hook: pool full site bytes mismatch; skipped");
        return;
    }
    let _ = AT.set(At { base, p });
    if let Err(e) = unsafe { larp_loader::patch(base + p.trap.rva, p.trap.old, p.trap.new) } {
        tracing::warn!("hook: pool full trap patch failed: {e}");
        return;
    }
    match unsafe {
        larp_loader::detour(
            base + p.take.rva,
            p.take.entry,
            p.take.rip_relative,
            take as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => tracing::info!(
            "hook: full pool take returns empty instead of trapping at title+{:#x}",
            p.trap.rva + 7
        ),
        Err(e) => tracing::warn!(
            "hook: full pool trap patched at title+{:#x}, but counter detour failed: {e}",
            p.trap.rva + 7
        ),
    }
}
