//! Boot-time expansion of the title's 48-byte render record pool (in GPU slab R3)
//! and 32-byte GPU record pool (`pool[9]` in GPU slab R4) to 40,000 entries.
//!
//! Prevents NULL-deref crashes in dense scenes when all 20,000 stock 48-byte
//! render records or 32-byte GPU records are live simultaneously.
//! Override with `CONGAC_RECORD_POOL=0|off|<20000..=40000>` (default: 40,000).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use larp_game::hooks::{Function, RecordPools};

const R3_EXTRA_BYTES: u64 = 4 * 1024 * 1024;
const R4_EXTRA_BYTES: u64 = 4 * 1024 * 1024;
const SLAB_HEADROOM_BYTES: u64 = 1024 * 1024;

const RECORD48_STRIDE: u64 = 48;
const RECORD32_STRIDE: u64 = 32;

const MIN_RECORD_COUNT: u32 = 20_000;
const DEFAULT_RECORD_COUNT: u32 = 40_000;
const MAX_RECORD_COUNT: u32 = 40_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PoolConfig {
    Default,
    Explicit(u32),
}

struct At {
    rp: RecordPools,
    base: usize,
    cfg: PoolConfig,
}

static AT: OnceLock<At> = OnceLock::new();
static SLABS_GROWN: AtomicBool = AtomicBool::new(false);
static LOGGED_RECORD32: AtomicBool = AtomicBool::new(false);

static ORIG_GPU_SLABS_INIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_FRAMEHEAP_LAYOUT_INIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_GPUPOOL_COUNT_LOOKUP: AtomicUsize = AtomicUsize::new(0);

fn at() -> &'static At {
    AT.get().expect("poolfix hooks installed before title runs")
}

fn parse_config(value: Option<&str>) -> Result<Option<PoolConfig>, String> {
    let Some(raw) = value else {
        return Ok(Some(PoolConfig::Default));
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Some(PoolConfig::Default));
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Ok(None),
        "1" | "on" | "true" | "auto" | "yes" => Ok(Some(PoolConfig::Default)),
        _ => match trimmed.parse::<u32>() {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(PoolConfig::Explicit(n.clamp(MIN_RECORD_COUNT, MAX_RECORD_COUNT)))),
            Err(_) => Err(format!("invalid CONGAC_RECORD_POOL={raw:?}")),
        },
    }
}

fn bounded_target(stock: u32, desired: u32, stride: u64, extra_slab_bytes: u64) -> u32 {
    if stock == 0 {
        return 0;
    }
    let usable = extra_slab_bytes.saturating_sub(SLAB_HEADROOM_BYTES);
    let max_delta = (usable / stride).min(u64::from(u32::MAX)) as u32;
    let budget_cap = stock.saturating_add(max_delta).min(MAX_RECORD_COUNT);
    desired.min(budget_cap).max(stock)
}

fn record48_target_count(stock: u32, cfg: PoolConfig) -> u32 {
    let desired = match cfg {
        PoolConfig::Default => DEFAULT_RECORD_COUNT,
        PoolConfig::Explicit(n) => n,
    };
    bounded_target(stock, desired, RECORD48_STRIDE, R3_EXTRA_BYTES)
}

fn record32_target_count(stock: u32, cfg: PoolConfig) -> u32 {
    let desired = match cfg {
        PoolConfig::Default => DEFAULT_RECORD_COUNT.max(stock.saturating_mul(2)),
        PoolConfig::Explicit(n) => n,
    };
    bounded_target(stock, desired, RECORD32_STRIDE, R4_EXTRA_BYTES)
}

extern "system" fn hook_gpu_slabs_init() -> u64 {
    let t = at();
    let orig: extern "system" fn() -> u64 =
        unsafe { std::mem::transmute(ORIG_GPU_SLABS_INIT.load(Ordering::Acquire)) };
    let r3_ptr = (t.base + t.rp.r3_slab_size) as *mut u64;
    let r4_ptr = (t.base + t.rp.r4_slab_size) as *mut u64;

    let (old_r3, old_r4) = unsafe { (r3_ptr.read_unaligned(), r4_ptr.read_unaligned()) };
    if old_r3 == 0 || old_r4 == 0 {
        return orig();
    }

    let new_r3 = old_r3.saturating_add(R3_EXTRA_BYTES);
    let new_r4 = old_r4.saturating_add(R4_EXTRA_BYTES);
    unsafe {
        r3_ptr.write_unaligned(new_r3);
        r4_ptr.write_unaligned(new_r4);
    }

    let ret = orig();
    if (ret as u8) != 0 {
        SLABS_GROWN.store(true, Ordering::Release);
        tracing::info!(
            "poolfix: grew GPU slabs R3 {} -> {} MiB, R4 {} -> {} MiB",
            old_r3 >> 20,
            new_r3 >> 20,
            old_r4 >> 20,
            new_r4 >> 20
        );
        return ret;
    }

    SLABS_GROWN.store(false, Ordering::Release);
    unsafe {
        r3_ptr.write_unaligned(old_r3);
        r4_ptr.write_unaligned(old_r4);
    }
    tracing::warn!("poolfix: expanded R3/R4 slab allocation failed; retrying with stock slab sizes");
    orig()
}

extern "system" fn hook_frameheap_layout_init(cfg_ptr: usize, r4_bytes: usize, param_3: i32) {
    let t = at();
    let orig: extern "system" fn(usize, usize, i32) =
        unsafe { std::mem::transmute(ORIG_FRAMEHEAP_LAYOUT_INIT.load(Ordering::Acquire)) };

    if SLABS_GROWN.load(Ordering::Acquire) && cfg_ptr != 0 {
        let count_ptr = (cfg_ptr + t.rp.record48_count_offset) as *mut u32;
        let old_n = unsafe { count_ptr.read_unaligned() };
        let new_n = record48_target_count(old_n, t.cfg);
        if new_n > old_n {
            unsafe { count_ptr.write_unaligned(new_n) };
            let extra_kib = (u64::from(new_n - old_n) * RECORD48_STRIDE) >> 10;
            tracing::info!("poolfix: 48-byte render record pool {old_n} -> {new_n} (+{extra_kib} KiB in R3)");
        }
    }

    orig(cfg_ptr, r4_bytes, param_3);
}

extern "system" fn hook_gpupool_count_lookup(pool_idx: u32) -> u32 {
    let t = at();
    let orig: extern "system" fn(u32) -> u32 =
        unsafe { std::mem::transmute(ORIG_GPUPOOL_COUNT_LOOKUP.load(Ordering::Acquire)) };
    let stock = orig(pool_idx);

    if pool_idx == t.rp.record32_pool_index && SLABS_GROWN.load(Ordering::Acquire) {
        let grown = record32_target_count(stock, t.cfg);
        if grown > stock && !LOGGED_RECORD32.swap(true, Ordering::AcqRel) {
            let extra_kib = (u64::from(grown - stock) * RECORD32_STRIDE) >> 10;
            tracing::info!(
                "poolfix: 32-byte GPU record pool[{pool_idx}] {stock} -> {grown} (+{extra_kib} KiB in R4)"
            );
        }
        return grown;
    }

    stock
}

unsafe fn restore_code_bytes(target: usize, orig: &[u8]) {
    let mut current = vec![0u8; orig.len()];
    unsafe { core::ptr::copy_nonoverlapping(target as *const u8, current.as_mut_ptr(), orig.len()) };
    if current != orig {
        if let Err(e) = unsafe { larp_loader::patch(target, &current, orig) } {
            tracing::error!("poolfix: rollback at {target:#x} failed: {e}");
        }
    }
}

pub fn install(blake3_hex: &str, base: usize) {
    let raw = std::env::var("CONGAC_RECORD_POOL")
        .ok()
        .or_else(|| std::env::var("LARP_RECORD_POOL").ok());
    let cfg = match parse_config(raw.as_deref()) {
        Ok(Some(c)) => c,
        Ok(None) => {
            tracing::info!("poolfix: disabled");
            return;
        }
        Err(why) => {
            tracing::warn!("poolfix: {why}; using default expansion");
            PoolConfig::Default
        }
    };

    let Some(rp) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.record_pools) else {
        return;
    };

    let expected: [(&str, usize, &[u8]); 3] = [
        ("gpu_slabs_init", rp.gpu_slabs_init.rva, rp.gpu_slabs_init.entry),
        ("frameheap_layout_init", rp.frameheap_layout_init.rva, rp.frameheap_layout_init.entry),
        ("gpupool_count_lookup", rp.gpupool_count_lookup.rva, rp.gpupool_count_lookup.entry),
    ];
    for (name, rva, want) in expected {
        let got = unsafe { core::slice::from_raw_parts((base + rva) as *const u8, want.len()) };
        if got != want {
            tracing::warn!("poolfix: title+{rva:#x} ({name}) bytes mismatch; skipped");
            return;
        }
    }

    let detours: [(&str, Function, usize, &AtomicUsize); 3] = [
        ("gpu_slabs_init", rp.gpu_slabs_init, hook_gpu_slabs_init as *const () as usize, &ORIG_GPU_SLABS_INIT),
        ("frameheap_layout_init", rp.frameheap_layout_init, hook_frameheap_layout_init as *const () as usize, &ORIG_FRAMEHEAP_LAYOUT_INIT),
        ("gpupool_count_lookup", rp.gpupool_count_lookup, hook_gpupool_count_lookup as *const () as usize, &ORIG_GPUPOOL_COUNT_LOOKUP),
    ];

    let mut placed: Vec<(usize, &'static [u8], &AtomicUsize)> = Vec::with_capacity(3);
    for &(name, f, hook, original) in &detours {
        // SAFETY: all 3 sites verified above before any title thread runs.
        if let Err(e) = unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            for (addr, orig_bytes, orig_tramp) in placed.into_iter().rev() {
                unsafe { restore_code_bytes(addr, orig_bytes) };
                orig_tramp.store(0, Ordering::Release);
            }
            tracing::warn!("poolfix: {name} at title+{:#x} failed ({e}); rolled back", f.rva);
            return;
        }
        placed.push((base + f.rva, f.entry, original));
    }

    let _ = AT.set(At { rp, base, cfg });
    tracing::info!("poolfix: record48 + 32-byte GPU pool expansion installed (3/3 hooks)");
}
