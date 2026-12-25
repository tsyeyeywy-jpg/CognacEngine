//! The process's working set kept resident while the title runs its world:
//! a soft minimum working set (`SetProcessWorkingSetSizeEx` with
//! `QUOTA_LIMITS_HARDWS_MIN_DISABLE`) raised, about every half minute in the
//! world, to what the process holds resident then, up to a cap from the PC's
//! memory ([`cap`]).
//!
//! **Why.** A city run on a 32 GB PC recording video had 540 MB free in its
//! fourth minute: the system took 7 GB of the process's working set (20.5 to
//! 13.5 GB; its private resident memory 11.3 to 5.4 GB) into its page file.
//! Twenty minutes later, riding onto a bridge, the title touched those pages
//! again: frames of 3.8, 2.6 and 0.8 s, each with 30 to 40 thousand page
//! faults of 65 to 130 µs (reads of the page file, there on a SATA SSD), and
//! no wait for the card. The system's working-set manager trims the
//! processes above their minimum first and keeps this much of a process
//! resident while memory allows; with the default minimum (a few hundred
//! KB) the title's cold pages are the first to go, before those of a
//! browser or a recorder in the background.
//!
//! **What it costs.** Nothing is allocated or locked: the minimum is a
//! quota. The minimum is soft, so a system that runs out of memory still
//! trims below it; the maximum is left soft. The quota is charged against
//! what the system can keep resident, so the cap leaves [`LEFT_FOR_THE_REST`]
//! of the PC's memory to everything else.
//!
//! `COGNAC_KEEP_RESIDENT=0` (or `off`, `false`, `no`) leaves the system's
//! default.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Draws a frame from which a second counts as the world.
const WORLD_DRAWS: f64 = 1000.0;
/// Seconds in the world between two looks.
const EVERY_SECS: f64 = 30.0;
/// A raise smaller than this is not made.
const STEP: u64 = 256 << 20;
/// The share of the PC's memory the minimum may reach, in eighths: five. (A half until 1.4.2.9: 16,320 MB of a 32 GB PC,
/// where the city held 17.5 to 18.1 GB and stood 463 and 306 ms at pages taken from what was above the minimum.)
const SHARE: u64 = 5;
/// What the cap leaves to the system and the other processes.
const LEFT_FOR_THE_REST: u64 = 12 << 30;
/// Minimums are set in whole 64 MiB.
const GRAIN: u64 = 64 << 20;

/// The most the minimum is raised to on a PC with `total` bytes of memory:
/// five eighths of it, and no more than leaves [`LEFT_FOR_THE_REST`] (20 GB of a
/// 32 GB PC, 4 GB of a 16 GB PC, nothing of a PC of 12 GB or less).
fn cap(total: u64) -> u64 {
    (total / 8 * SHARE).min(total.saturating_sub(LEFT_FOR_THE_REST)) / GRAIN * GRAIN
}

/// The minimum to ask for with `resident` bytes in the working set now,
/// `set` the minimum asked for so far (0: none) and `total` the PC's
/// memory; `None` when that is not [`STEP`] above `set`.
fn wanted(resident: u64, set: u64, total: u64) -> Option<u64> {
    let want = resident.min(cap(total)) / GRAIN * GRAIN;
    (want >= set.saturating_add(STEP)).then_some(want)
}

/// The switch: on unless `COGNAC_KEEP_RESIDENT` says 0, off, false or no.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    let Some(value) = value else { return true };
    let value = value.to_string_lossy();
    let value = value.trim();
    !(value == "0"
        || value.eq_ignore_ascii_case("off")
        || value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("no"))
}

/// What the looks remember.
struct Keep {
    /// Seconds in the world since the last look.
    world_secs: f64,
    /// The minimum set so far, bytes (0: none).
    set: u64,
    /// The raises said so far.
    said: u32,
}

/// The system refused a raise: no more are tried this run.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Once a second, from the frame line: `secs` of `draws` draws a frame.
pub(crate) fn second(secs: f64, draws: f64) {
    if draws < WORLD_DRAWS || REFUSED.load(Relaxed) {
        return;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| {
        let on = flag_on(std::env::var_os("COGNAC_KEEP_RESIDENT").as_deref()) && !crate::host::on_wine();
        if !on {
            tracing::info!("working set: the system's default minimum (COGNAC_KEEP_RESIDENT)");
        }
        on
    }) {
        return;
    }
    static KEEP: Mutex<Keep> = Mutex::new(Keep { world_secs: EVERY_SECS, set: 0, said: 0 });
    let mut k = KEEP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    k.world_secs += secs;
    if k.world_secs < EVERY_SECS {
        return;
    }
    k.world_secs = 0.0;
    let Some((_, total)) = crate::host::physical_ram() else { return };
    let resident = working_set();
    let Some(want) = wanted(resident, k.set, total) else { return };
    match raise(want) {
        Ok(()) => {
            k.set = want;
            if k.said < 8 {
                k.said += 1;
                tracing::info!(
                    min_mb = want >> 20,
                    resident_mb = resident >> 20,
                    cap_mb = cap(total) >> 20,
                    "working set: the system keeps at least this much of the process resident while memory allows, \
                     trimming the other processes first (a soft minimum; COGNAC_KEEP_RESIDENT=0 for the system's default)"
                );
            }
        }
        Err(e) => {
            REFUSED.store(true, Relaxed);
            tracing::warn!(
                min_mb = want >> 20,
                error = %e,
                "working set: the system refused a minimum of this size; the minimum stays as it was"
            );
        }
    }
}

/// The process's working set now, bytes.
fn working_set() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    c.WorkingSetSize as u64
}

/// Sets the process's minimum working set to `min` bytes (never below the
/// one it has), soft, the maximum soft and at least the minimum.
fn raise(min: u64) -> std::io::Result<()> {
    use windows_sys::Win32::System::Memory::{
        GetProcessWorkingSetSizeEx, QUOTA_LIMITS_HARDWS_MAX_DISABLE, QUOTA_LIMITS_HARDWS_MIN_DISABLE,
        SetProcessWorkingSetSizeEx,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a pseudo handle of our own process.
    let process = unsafe { GetCurrentProcess() };
    let (mut now_min, mut now_max, mut flags) = (0usize, 0usize, 0u32);
    // SAFETY: our own process and three outputs.
    if unsafe { GetProcessWorkingSetSizeEx(process, &mut now_min, &mut now_max, &mut flags) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let min = (min as usize).max(now_min);
    let max = now_max.max(min.saturating_add(GRAIN as usize));
    // SAFETY: our own process; soft limits, the maximum above the minimum.
    let ok = unsafe {
        SetProcessWorkingSetSizeEx(process, min, max, QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE)
    };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;

    #[test]
    fn the_cap_leaves_the_rest_of_the_memory() {
        // A "32 GB" PC reports a little under 32 GiB: what leaves 12 GB,
        // more than the 18.1 GB the city was seen to hold.
        let pc32 = 32 * GB - 300 * MB;
        assert_eq!(cap(pc32), (pc32 - 12 * GB) / GRAIN * GRAIN);
        assert!(cap(pc32) > 19 * GB && cap(pc32) < 20 * GB);
        // 16 GB: what leaves 12 GB, 4 GB.
        assert_eq!(cap(16 * GB), 4 * GB);
        // 64 GB: five eighths.
        assert_eq!(cap(64 * GB), 40 * GB);
        // 12 GB or less: nothing.
        assert_eq!(cap(12 * GB), 0);
        assert_eq!(cap(8 * GB), 0);
        assert_eq!(cap(0), 0);
    }

    #[test]
    fn the_minimum_follows_the_resident_set_up_to_the_cap_in_steps() {
        let pc32 = 32 * GB;
        // The first look: what is resident, in whole grains.
        assert_eq!(wanted(10 * GB + 10 * MB, 0, pc32), Some(10 * GB));
        // A rise under a step is not made; one of a step is.
        assert_eq!(wanted(10 * GB + 200 * MB, 10 * GB, pc32), None);
        assert_eq!(wanted(10 * GB + 256 * MB, 10 * GB, pc32), Some(10 * GB + 256 * MB));
        // Never past the cap, however much is resident.
        assert_eq!(wanted(24 * GB, 0, pc32), Some(20 * GB));
        assert_eq!(wanted(24 * GB, 20 * GB, pc32), None);
        // Never lowered: a working set that shrank asks nothing.
        assert_eq!(wanted(6 * GB, 10 * GB, pc32), None);
        // A PC with no room above what it leaves to the rest: nothing.
        assert_eq!(wanted(6 * GB, 0, 12 * GB), None);
    }

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        use std::ffi::OsStr;
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        for off in ["0", "off", "OFF", " false ", "no"] {
            assert!(!flag_on(Some(OsStr::new(off))), "{off}");
        }
    }

    /// The system takes a soft minimum of a few hundred MB for this process
    /// and keeps the limits soft.
    #[test]
    fn a_soft_minimum_is_taken() {
        use windows_sys::Win32::System::Memory::{
            GetProcessWorkingSetSizeEx, QUOTA_LIMITS_HARDWS_MAX_ENABLE, QUOTA_LIMITS_HARDWS_MIN_ENABLE,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        raise(256 * MB).expect("a 256 MB soft minimum");
        let (mut min, mut max, mut flags) = (0usize, 0usize, 0u32);
        // SAFETY: our own process and three outputs.
        assert!(unsafe { GetProcessWorkingSetSizeEx(GetCurrentProcess(), &mut min, &mut max, &mut flags) } != 0);
        assert!(min as u64 >= 256 * MB);
        assert!(max >= min);
        assert_eq!(flags & (QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_ENABLE), 0);
    }
}
