//! Scales the frame task graph's parallel-for batch context pool at boot
//! (`larp_game::hooks::JobPool`) so heavy frames do not exhaust contexts and trap.
//!
//! - `CONGAC_JOBPOOL_SCALE=<n>` (2..=64; unset defaults to 4; `0`/`1`/`off` keeps stock).
//! - `CONGAC_JOBPOOL_LOG=1` (opt-in; off by default so zero background thread cost).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const ELEMENT_BYTES: u64 = 0x9660;
const MAX_COUNT: u32 = 4096;
const MAX_SCALE: u32 = 64;
const DEFAULT_SCALE: u32 = 4;
const SAMPLE_EVERY: Duration = Duration::from_millis(2);
const LINE_EVERY: Duration = Duration::from_secs(5);

static LOOKUP: AtomicUsize = AtomicUsize::new(0);
static HASH: AtomicU32 = AtomicU32::new(0);
static SCALE: AtomicU32 = AtomicU32::new(1);

fn env_either(a: &str, b: &str) -> Option<String> {
    std::env::var(a).ok().or_else(|| std::env::var(b).ok())
}

fn log_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn parse_scale(value: Option<&str>) -> Result<Option<u32>, String> {
    let Some(v) = value.map(str::trim) else {
        return Ok(Some(DEFAULT_SCALE));
    };
    if matches!(v.to_ascii_lowercase().as_str(), "" | "off" | "false" | "no") {
        return Ok(None);
    }
    match v.parse::<u32>() {
        Err(_) => Err(format!("CONGAC_JOBPOOL_SCALE={v} is not a whole number from 0 to {MAX_SCALE}")),
        Ok(0 | 1) => Ok(None),
        Ok(n) => Ok(Some(n.min(MAX_SCALE))),
    }
}

fn scaled(count: u32, scale: u32) -> u32 {
    count.saturating_mul(scale).min(MAX_COUNT).max(count)
}

fn mib(count: u32) -> f64 {
    (u64::from(count) * ELEMENT_BYTES) as f64 / f64::from(1u32 << 20)
}

extern "system" fn size_looked_up(table: usize, buckets: u32, hash: u32, default: u32) -> u32 {
    // SAFETY: the title's lookup, with its own arguments.
    let lookup: extern "system" fn(usize, u32, u32, u32) -> u32 =
        unsafe { std::mem::transmute(LOOKUP.load(Ordering::Acquire)) };
    let count = lookup(table, buckets, hash, default);
    if hash != HASH.load(Ordering::Relaxed) {
        return count;
    }
    let scale = SCALE.load(Ordering::Relaxed);
    let made = if scale > 1 { scaled(count, scale) } else { count };
    tracing::info!(
        "job pool: batch contexts {count} ({:.1} MiB) -> {made} ({:.1} MiB, scale={scale})",
        mib(count),
        mib(made),
    );
    made
}

#[derive(Debug, Clone, Copy)]
struct Places {
    global: usize,
    element_size_at: usize,
    count_at: usize,
    in_use_at: usize,
}

fn read_pool(at: Places) -> Option<[u32; 3]> {
    // SAFETY: the title's global pointer.
    let pool = unsafe { (at.global as *const usize).read_volatile() };
    if pool == 0 {
        return None;
    }
    let read = |offset: usize| unsafe { ((pool + offset) as *const u32).read_volatile() };
    Some([read(at.element_size_at), read(at.count_at), read(at.in_use_at)])
}

fn sample(at: Places, element_size: u32) {
    let mut peak = 0u32;
    let mut count = 0u32;
    let mut now = 0u32;
    let mut seen = false;
    let mut last = Instant::now();
    loop {
        match read_pool(at) {
            Some([size, ..]) if size != element_size => return,
            Some([_, c, in_use]) => {
                seen = true;
                count = c;
                now = in_use;
                peak = peak.max(in_use);
            }
            None if !seen => std::thread::sleep(Duration::from_millis(50)),
            None => {}
        }
        if last.elapsed() >= LINE_EVERY {
            if seen {
                tracing::info!("job pool: {now}/{count} batch contexts in use (5s peak {peak})");
            }
            peak = 0;
            last = Instant::now();
        }
        std::thread::sleep(SAMPLE_EVERY);
    }
}

pub fn install(blake3_hex: &str, base: usize) {
    let log = log_on(env_either("CONGAC_JOBPOOL_LOG", "LARP_JOBPOOL_LOG").as_deref());
    let scale = match parse_scale(env_either("CONGAC_JOBPOOL_SCALE", "LARP_JOBPOOL_SCALE").as_deref()) {
        Ok(scale) => scale,
        Err(e) => {
            tracing::warn!("job pool: {e}; keeping stock count");
            None
        }
    };
    if !log && scale.is_none() {
        return;
    }
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.job_pool) else {
        return;
    };
    LOOKUP.store(base + p.lookup, Ordering::Release);
    HASH.store(p.hash, Ordering::Relaxed);
    SCALE.store(scale.unwrap_or(1), Ordering::Relaxed);
    // SAFETY: mapped image before title execution; call bytes verified by `call_site`.
    match unsafe {
        larp_loader::call_site(
            base + p.size_lookup.rva,
            &p.size_lookup.bytes,
            size_looked_up as *const () as usize,
        )
    } {
        Ok(()) => tracing::info!(
            "hook: job pool size lookup at title+{:#x} (scale={})",
            p.size_lookup.rva,
            scale.unwrap_or(1)
        ),
        Err(e) => tracing::warn!(
            "hook: job pool size lookup at title+{:#x} not placed: {e}",
            p.size_lookup.rva
        ),
    }
    if log {
        let at = Places {
            global: base + p.pool,
            element_size_at: p.element_size_at,
            count_at: p.count_at,
            in_use_at: p.in_use_at,
        };
        let element_size = p.element_size;
        let _ = std::thread::Builder::new()
            .name("congac-jobpool".into())
            .spawn(move || sample(at, element_size));
    }
}
