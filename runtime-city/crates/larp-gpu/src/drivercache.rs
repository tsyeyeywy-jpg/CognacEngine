//! The host driver's own shader cache files, mapped into this process.
//!
//! NVIDIA's D3D12 driver keeps a shader disk cache per application
//! (`%LOCALAPPDATA%\NVIDIA\DXCache\*.nvph`) and maps each of its files into
//! the process whole: a probe on an RTX 3060 (driver 610.88) saw two views
//! the size of the two files, grown with them (16 MB each after 300
//! pipelines). On the PC whose run this was written for, the files of the
//! game's `Cognac.exe` had grown to 8 and 4 GiB, and the process held about
//! 8 GB more in its working set than its private memory (18.5 against
//! 10.6 GB) with 2 GB free on a 32 GB PC. Under such pressure the system
//! drops the views' pages first (clean, file backed) and the driver reads
//! them back from the disk when it next looks a pipeline up: one frame of
//! that run stood 6.6 s while a draw waited for a pipeline a worker made
//! from its blob, with 806,642 page faults (3.1 GB) in the frame, the
//! working set up 2.5 GB and the private commit not up at all.
//!
//! On native Windows larp keeps every pipeline's blob itself
//! (`crate::pipeline` blobs), and the driver does not need its own cache to
//! load one: the same probe made 200 graphics pipelines from their blobs in
//! 4.4 ms each with that cache deleted (0.4 ms with it warm, 118 ms each
//! compiled with neither), so nothing was compiled again. Each load from a
//! blob is written into the driver's cache all the same, which is how it
//! grows to hold the layer's whole blob store a second time.
//!
//! That probe had vertex and pixel shaders only. NVIDIA's blob does not carry
//! a compiled mesh stage: with the cache off each load of a mesh pipeline
//! compiles it again (22 to 136 ms, against 1.2 to 3.6 ms with the cache on),
//! on the draw thread in play. So on NVIDIA the cache is worth its memory,
//! with a limit (`larp nv-profile --driver-cache on --disk-cache-mb 4096`).
//!
//! This module only looks: a thread of its own, at the lowest priority,
//! walks the process's address space about once a minute for mapped views
//! of such files ([`is_driver_cache`]), counts their size and, from a
//! sample of their pages ([`SAMPLE_EVERY`]), what of them is resident. The
//! session watch's line carries both figures; a line says the first time
//! they reach [`SAY_FROM`] (and again at each further [`SAY_STEP`]), with
//! what bounds the driver's cache for larp (`larp nv-profile
//! --disk-cache-mb 4096`, as administrator). Under Wine, or with larp's own
//! blobs off or kept only in process, it says nothing of a limit.
//! `COGNAC_DRIVER_CACHE_WATCH=0` (or `off`, `false`, `no`) stops the thread.
//!
//! And it gives the views' pages back ([`give_back`]) while the PC is short
//! of memory: in the runs of 22 December 3.3 to 4.3 GB of the 15 GB working
//! set were these files' pages, read once as the pipelines were made, with
//! 1 to 2 GB free on a 32 GB PC. They leave the working set only: clean
//! pages of a file stay in memory as the system's standby pages, a touch
//! brings one back without the disk, and the system takes them for others
//! first, before pages of the title's that it would have to write out.
//! `COGNAC_DRIVER_CACHE_TRIM=0` keeps them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// Bytes of the driver's cache files mapped into the process, and the
/// resident part of them (estimated from a sample), at the last look.
static MAPPED: AtomicU64 = AtomicU64::new(0);
static RESIDENT: AtomicU64 = AtomicU64::new(0);
static FILES: AtomicU64 = AtomicU64::new(0);

/// One page in this many of each view is asked about (64 KiB apart): a view
/// of 12 GiB is 196,608 questions, a few MB of answers, on a thread of its
/// own once a minute.
const SAMPLE_EVERY: usize = 16;
const PAGE: usize = 4096;

/// The first line is said once the views reach this much.
const SAY_FROM: u64 = 512 << 20;
/// Then again whenever they have grown this much more.
const SAY_STEP: u64 = 1 << 30;
/// Between two looks.
const EVERY: Duration = Duration::from_secs(60);

/// Whether the file at `path` (an NT path, as `GetMappedFileNameW` gives it)
/// is a file of a host driver's own shader cache: NVIDIA's `DXCache` (its
/// `*.nvph` files) or AMD's `DxCache`.
pub(crate) fn is_driver_cache(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".nvph") || lower.contains("\\nvidia\\dxcache\\") || lower.contains("\\amd\\dxcache\\")
}

/// The resident bytes of a view of `pages` pages, from `resident` of
/// `sampled` sampled pages.
fn estimate(resident: u64, sampled: u64, pages: u64) -> u64 {
    if sampled == 0 {
        return 0;
    }
    ((resident as u128 * pages as u128 / sampled as u128) as u64).min(pages) * PAGE as u64
}

/// Whether the look that found `mapped` bytes is said, the last said
/// having been `said` bytes (0: none yet).
fn says(mapped: u64, said: u64) -> bool {
    if said == 0 { mapped >= SAY_FROM } else { mapped >= said.saturating_add(SAY_STEP) }
}

/// The switch: on unless `COGNAC_DRIVER_CACHE_WATCH` says 0, off, false or no.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.and_then(|v| v.to_str()).map(str::trim).is_none_or(|v| {
        v != "0" && !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("false") && !v.eq_ignore_ascii_case("no")
    })
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) mapped: u64,
    pub(crate) resident: u64,
    pub(crate) files: u64,
    /// The files' names (the last part of their path) with the bytes mapped
    /// of each, largest first.
    pub(crate) names: Vec<(String, u64)>,
    /// The views: address and bytes.
    pub(crate) views: Vec<(usize, usize)>,
}

/// "name 8192 MB, name 4096 MB" for the line, the largest [`NAMED`] files.
fn named(names: &[(String, u64)]) -> String {
    names.iter().take(NAMED).map(|(n, b)| format!("{n} {} MB", b >> 20)).collect::<Vec<_>>().join(", ")
}

/// Files named in the line at most.
const NAMED: usize = 4;

/// The last look's figures: bytes mapped and resident, `None` before the
/// first look or with the watch off.
pub(crate) fn figures() -> Option<(u64, u64)> {
    LOOKED.get().map(|()| (MAPPED.load(Relaxed), RESIDENT.load(Relaxed)))
}

static LOOKED: OnceLock<()> = OnceLock::new();

/// Starts the watch's thread, once; later calls do nothing.
pub(crate) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        if !flag_on(std::env::var_os("COGNAC_DRIVER_CACHE_WATCH").as_deref()) {
            return;
        }
        let _ = std::thread::Builder::new().name("larp driver cache watch".into()).spawn(run);
    });
}

fn run() {
    lowest_priority();
    let mut said = 0u64;
    let trims = flag_on(std::env::var_os("COGNAC_DRIVER_CACHE_TRIM").as_deref());
    loop {
        let seen = scan(is_driver_cache);
        MAPPED.store(seen.mapped, Relaxed);
        RESIDENT.store(seen.resident, Relaxed);
        FILES.store(seen.files, Relaxed);
        let _ = LOOKED.set(());
        if says(seen.mapped, said) {
            said = seen.mapped;
            tell(&seen);
        }
        if trims && short(crate::host::available_physical_ram(), seen.resident) {
            let began = std::time::Instant::now();
            give_back(&seen.views);
            let left = scan(is_driver_cache).resident;
            RESIDENT.store(left, Relaxed);
            tracing::info!(
                before_mb = seen.resident >> 20,
                after_mb = left >> 20,
                ms = began.elapsed().as_millis() as u64,
                free_mb = crate::host::available_physical_ram().unwrap_or(0) >> 20,
                "driver shader cache: its pages given back to the PC (COGNAC_DRIVER_CACHE_TRIM=0 keeps them)"
            );
        }
        std::thread::sleep(EVERY);
    }
}

/// Whether the views' pages are given back: with less than [`FREE_WANTED`]
/// free, while at least [`WORTH`] of them are resident.
fn short(free: Option<u64>, resident: u64) -> bool {
    resident >= WORTH && free.is_some_and(|f| f < FREE_WANTED)
}

const FREE_WANTED: u64 = 6 << 30;
const WORTH: u64 = 512 << 20;

/// Takes the pages of `views` (address, bytes) out of the working set, a
/// part at a time so that no other thread's page fault waits long for it.
#[cfg(windows)]
fn give_back(views: &[(usize, usize)]) {
    use windows_sys::Win32::System::Memory::VirtualUnlock;
    const PART: usize = 2 << 20;
    for &(base, size) in views {
        for at in (0..size).step_by(PART) {
            // SAFETY: a range of a view mapped at the look; should it be gone,
            // the call fails. On pages that are not locked it only takes them
            // out of the working set (and says so by failing).
            unsafe { VirtualUnlock((base + at) as *const _, PART.min(size - at)) };
            if at % (32 << 20) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[cfg(not(windows))]
fn give_back(_views: &[(usize, usize)]) {}

fn tell(seen: &Seen) {
    let mb = |b: u64| b >> 20;
    let blobs_kept = crate::pipeline::blobs_kept_on_disk();
    if crate::host::on_wine() || !blobs_kept {
        tracing::info!(
            mapped_mb = mb(seen.mapped),
            resident_mb = mb(seen.resident),
            files = seen.files,
            names = %named(&seen.names),
            "driver shader cache: the host driver maps its own shader cache files into the process"
        );
        return;
    }
    tracing::warn!(
        mapped_mb = mb(seen.mapped),
        resident_mb = mb(seen.resident),
        files = seen.files,
        names = %named(&seen.names),
        "driver shader cache: the host driver maps its own shader cache files into the process (resident_mb from a \
         sample of their pages). Under memory pressure its pages are read back from the disk while a pipeline is \
         made. `larp nv-profile --disk-cache-mb 4096` (from an administrator prompt) bounds it for Cognac.exe; its \
         files in %LOCALAPPDATA%\\NVIDIA\\DXCache can be deleted with the game closed. Do not turn it off on an \
         NVIDIA card: only this cache keeps compiled mesh shaders, and without it each is compiled again in play \
         (COGNAC_DRIVER_CACHE_WATCH=0 for no watch)"
    );
}

#[cfg(windows)]
pub(crate) fn lowest_priority() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
    // SAFETY: the pseudo handle of this thread.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

#[cfg(not(windows))]
pub(crate) fn lowest_priority() {}

/// Walks the process's address space for committed mapped views whose file
/// `wanted` says yes to: their size, files (views, counted by file name
/// once), and resident bytes estimated from one page in [`SAMPLE_EVERY`].
#[cfg(windows)]
pub(crate) fn scan(wanted: impl Fn(&str) -> bool) -> Seen {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, VirtualQuery};
    use windows_sys::Win32::System::ProcessStatus::{
        GetMappedFileNameW, PSAPI_WORKING_SET_EX_INFORMATION, QueryWorkingSetEx,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut seen = Seen::default();
    let mut names: HashMap<String, u64> = HashMap::new();
    let mut at: usize = 0x10000;
    let mut name = vec![0u16; 1024];
    let mut batch: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = Vec::with_capacity(8192);
    loop {
        // SAFETY: zeroed is a valid MEMORY_BASIC_INFORMATION; VirtualQuery fills it.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: any address may be asked about; a zero return ends the walk.
        let got = unsafe { VirtualQuery(at as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) };
        if got == 0 {
            break;
        }
        let base = mbi.BaseAddress as usize;
        let size = mbi.RegionSize;
        if mbi.Type == MEM_MAPPED && mbi.State == MEM_COMMIT {
            // SAFETY: the buffer's length is passed; the call writes at most that.
            let len = unsafe {
                GetMappedFileNameW(GetCurrentProcess(), mbi.BaseAddress, name.as_mut_ptr(), name.len() as u32)
            } as usize;
            let file = String::from_utf16_lossy(&name[..len.min(name.len())]);
            if len > 0 && wanted(&file) {
                seen.mapped += size as u64;
                seen.views.push((base, size));
                let short = file.rsplit('\\').next().unwrap_or(&file).to_owned();
                *names.entry(short).or_default() += size as u64;
                let pages = size / PAGE;
                let (mut sampled, mut resident) = (0u64, 0u64);
                let mut page = 0usize;
                while page < pages {
                    batch.clear();
                    while page < pages && batch.len() < batch.capacity() {
                        // SAFETY: zeroed is a valid entry; only its address is set before the call.
                        let mut entry: PSAPI_WORKING_SET_EX_INFORMATION = unsafe { std::mem::zeroed() };
                        entry.VirtualAddress = (base + page * PAGE) as *mut c_void;
                        batch.push(entry);
                        page += SAMPLE_EVERY;
                    }
                    // SAFETY: the entries are ours, their byte count is passed.
                    let ok = unsafe {
                        QueryWorkingSetEx(
                            GetCurrentProcess(),
                            batch.as_mut_ptr().cast(),
                            (batch.len() * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32,
                        )
                    };
                    if ok != 0 {
                        sampled += batch.len() as u64;
                        // SAFETY: Flags is the whole of the union; bit 0 is Valid (resident).
                        resident += batch.iter().filter(|e| unsafe { e.VirtualAttributes.Flags } & 1 == 1).count() as u64;
                    }
                }
                seen.resident += estimate(resident, sampled, pages as u64);
            }
        }
        match base.checked_add(size) {
            Some(next) if next > at => at = next,
            _ => break,
        }
    }
    seen.files = names.len() as u64;
    seen.names = names.into_iter().collect();
    seen.names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    seen
}

#[cfg(not(windows))]
pub(crate) fn scan(_wanted: impl Fn(&str) -> bool) -> Seen {
    Seen::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_driver_cache_files_are_told_by_their_place_or_name() {
        for yes in [
            r"\Device\HarddiskVolume6\Users\Example\AppData\Local\NVIDIA\DXCache\fc52a9d999a368bd.nvph",
            r"\Device\HarddiskVolume3\Users\a\AppData\Local\AMD\DxCache\0123.parc",
            r"\Device\HarddiskVolume2\x\Y.NVPH",
        ] {
            assert!(is_driver_cache(yes), "{yes}");
        }
        for no in [
            r"\Device\HarddiskVolume6\Windows\Globalization\Sorting\SortDefault.nls",
            r"\Device\HarddiskVolume6\Larp\cache\pipelines\blobs-windows-v1-x\ab.bin",
            r"\Device\HarddiskVolume6\Users\Example\AppData\Local\NVIDIA\GLCache\x.bin",
            "",
        ] {
            assert!(!is_driver_cache(no), "{no}");
        }
    }

    #[test]
    fn the_resident_part_is_scaled_from_the_sample_and_never_past_the_view() {
        assert_eq!(estimate(0, 0, 100), 0);
        assert_eq!(estimate(8, 16, 256), 128 * PAGE as u64);
        assert_eq!(estimate(16, 16, 256), 256 * PAGE as u64);
        assert_eq!(estimate(17, 16, 256), 256 * PAGE as u64);
        // 12 GiB of views, a quarter resident.
        let pages = (12u64 << 30) / PAGE as u64;
        assert_eq!(estimate(pages / 64, pages / 16, pages), 3 << 30);
    }

    #[test]
    fn a_line_is_said_from_half_a_gib_and_at_each_gib_more() {
        assert!(!says(0, 0));
        assert!(!says(SAY_FROM - 1, 0));
        assert!(says(SAY_FROM, 0));
        assert!(!says(SAY_FROM + SAY_STEP - 1, SAY_FROM));
        assert!(says(SAY_FROM + SAY_STEP, SAY_FROM));
        assert!(says(12 << 30, 1 << 30));
    }

    #[test]
    fn the_line_names_the_largest_files_first() {
        let names = vec![
            ("fc52a9d999a368bd.nvph".to_owned(), 8u64 << 30),
            ("0002a9d999a368bd.nvph".to_owned(), 4 << 30),
        ];
        assert_eq!(named(&names), "fc52a9d999a368bd.nvph 8192 MB, 0002a9d999a368bd.nvph 4096 MB");
        let many: Vec<_> = (0..6).map(|i| (format!("f{i}"), 1u64 << 20)).collect();
        assert_eq!(named(&many).matches(" MB").count(), NAMED);
    }

    #[test]
    fn the_switch_is_on_unless_turned_off() {
        use std::ffi::OsStr;
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!flag_on(Some(OsStr::new(off))));
        }
    }

    #[test]
    fn pages_go_back_only_while_memory_is_short_and_there_are_enough() {
        assert!(short(Some(1 << 30), 3 << 30));
        assert!(!short(Some(FREE_WANTED), 3 << 30));
        assert!(!short(Some(1 << 30), WORTH - 1));
        assert!(!short(None, 3 << 30));
    }

    /// A real mapped view of a file named like the driver's: found whole, and
    /// the pages touched counted resident (by the sample), the others not.
    #[cfg(windows)]
    #[test]
    fn a_real_mapped_view_is_found_with_its_resident_part() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
        };
        let dir = std::env::temp_dir().join(format!("larp-drivercache-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("probe.nvph");
        let len: usize = 64 << 20;
        std::fs::write(&path, vec![1u8; len]).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        // SAFETY: a read-only mapping of the whole file, unmapped below.
        let (mapping, view) = unsafe {
            let mapping = CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            assert!(!mapping.is_null());
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
            assert!(!view.Value.is_null());
            (mapping, view)
        };
        // Touch the first quarter of the view.
        let bytes = view.Value as *const u8;
        let mut sum = 0u64;
        for page in 0..(len / 4) / PAGE {
            // SAFETY: inside the view.
            sum += unsafe { std::ptr::read_volatile(bytes.add(page * PAGE)) } as u64;
        }
        assert_eq!(sum, ((len / 4) / PAGE) as u64);
        let only_ours = |p: &str| p.to_ascii_lowercase().contains("larp-drivercache-test") && is_driver_cache(p);
        let seen = scan(only_ours);
        // Given back, they are no longer resident, and read as before.
        give_back(&seen.views);
        let after = scan(only_ours);
        // SAFETY: inside the view.
        assert_eq!(unsafe { std::ptr::read_volatile(bytes.add(5 * PAGE)) }, 1);
        assert!(after.resident <= seen.resident / 20, "{after:?}");
        // SAFETY: the view and mapping made above.
        unsafe {
            UnmapViewOfFile(view);
            windows_sys::Win32::Foundation::CloseHandle(mapping);
        }
        drop(file);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(seen.files, 1, "{seen:?}");
        assert_eq!(seen.mapped, len as u64, "{seen:?}");
        assert_eq!(seen.names, vec![("probe.nvph".to_owned(), len as u64)]);
        assert_eq!(named(&seen.names), "probe.nvph 64 MB");
        // The touched quarter is resident; the rest was never touched (the
        // system may have read some of it ahead, so a margin above).
        assert!(seen.resident >= (len / 4) as u64 * 9 / 10, "{seen:?}");
        assert!(seen.resident <= len as u64, "{seen:?}");
    }
}
