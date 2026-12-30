//! The title's image: known as the launcher maps it, or found if it did so before it loaded its
//! mods; hooked before anything runs in it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use larp_loader::LoadedImage;
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};

/// The build every address here is for: Series X|S 1.0.2.1.
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// That build's link time, which the launchers' copies of the image keep.
const TIMESTAMP: u32 = 0x6af7_83d4;
/// A module at least this large is a title, if not the build we know.
const LARGE: u32 = 0x800_0000;
/// The import slot of `GameInput.dll` ordinal 1, `GameInputCreate`.
const GAME_INPUT_SLOT: usize = 0x679_3f10;
/// How many controls the title has made: none until it runs and sets its input up.
const CONTROLS_COUNT: usize = 0xab7_7bd4;
/// The title's functions the launchers' own mouse hooks too: the look, the map's update.
const SHARED: [(usize, &str); 2] = [(0xe4_e3d0, "camera"), (0x232_2ea0, "map")];

const TITLE: &str = "Congac PC Controls: the game was not started";

/// What the player is told when the launcher's own mouse is on (issue #33): two of them do not share one mouse, and the
/// launcher read its settings before the mod was loaded. The settings themselves are in the README.
const MESSAGE: &str = "Another keyboard and mouse input is on, and it can't run together with Congac PC Controls.\n\n\
Close the game, open the Congac launcher and pick one input under Controls. Close the launcher before you change its settings by hand.\n\n\
To play without Congac PC Controls, choose another input under Controls in the Congac launcher.";

static FOUND: AtomicBool = AtomicBool::new(false);

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
struct Loaded {
    flags: u32,
    full_name: *const c_void,
    base_name: *const c_void,
    base: *mut c_void,
    size: u32,
}

type Notify = unsafe extern "system" fn(u32, *const Loaded, *mut c_void);
type Register = unsafe extern "system" fn(u32, Notify, *mut c_void, *mut *mut c_void) -> i32;

/// Waits for the launcher to map the title, or takes it as it is if it is mapped already.
pub fn watch() {
    let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    // SAFETY: ntdll is in every process; the name is NUL-terminated.
    let register = unsafe { GetProcAddress(GetModuleHandleW(ntdll.as_ptr()), c"LdrRegisterDllNotification".as_ptr().cast()) };
    let Some(register) = register else {
        tracing::error!("no LdrRegisterDllNotification: the mod does nothing");
        return;
    };
    let mut cookie = std::ptr::null_mut();
    // SAFETY: the documented signature; the callback lives as long as the process (we are pinned).
    let status = unsafe { std::mem::transmute::<_, Register>(register)(0, notified, std::ptr::null_mut(), &mut cookie) };
    if status != 0 {
        tracing::error!("LdrRegisterDllNotification failed: {status:#x}; the mod does nothing");
        return;
    }
    let Some(base) = loaded_title() else {
        tracing::info!("waiting for the launcher to map the title");
        return;
    };
    if FOUND.swap(true, Ordering::AcqRel) {
        return;
    }
    // This launcher maps the title first. Its code may be patched as long as none of it has run.
    // SAFETY: the mapped title's data.
    let controls = unsafe { ((base + CONTROLS_COUNT) as *const u32).read_volatile() };
    if controls != 0 {
        tracing::error!("the title was already running when the mod was loaded: this launcher loads its mods too late; the mod does nothing");
        return;
    }
    tracing::info!("the launcher mapped the title before it loaded the mod; the title does not run yet");
    let taken: Vec<&str> = SHARED
        .iter()
        // The phone alone does without them.
        .filter(|_| !larp_hle::standalone::phone_only())
        // SAFETY: the mapped title's code.
        .filter(|(at, _)| unsafe { ((base + at) as *const u8).read_volatile() } == 0xe9)
        .map(|(_, what)| *what)
        .collect();
    // SAFETY: only looked up.
    let program = unsafe { GetModuleHandleW(std::ptr::null()) } as usize == base;
    if !taken.is_empty() && idle(program, crate::setup::launcher_keeps_its_own()) {
        // SAFETY: the mapped title of this build; none of it has run.
        let back = unsafe { larp_hle::builtin::take_back(base) };
        tracing::info!("the launcher's own hooks are built into its program and idle: {back} places are the title's again");
    } else if !taken.is_empty() {
        tracing::error!("the launcher's own keyboard and mouse is on and has the title's {}: the game is not started. {MESSAGE}", taken.join(" and "));
        stop();
    }
    mapped(base);
}

/// Whether the launcher's hooks found in the title do nothing, so that ours can take their places: they are part of the
/// title's file where the title is the process's own `program` (larp-more-better 0.9's PC version), there whatever the
/// settings. Anywhere else the launcher puts them in only when its own mouse is on (0.8: also with its default settings).
fn idle(program: bool, keeps_its_own: bool) -> bool {
    program && !keeps_its_own
}

/// Shows [`MESSAGE`] and ends the process. The launcher waits for the mod to load meanwhile, so the title has no window yet
/// that could cover the message, and none of its code has run.
fn stop() -> ! {
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    // SAFETY: two NUL-terminated strings and no owner window; ended without the other modules' exit code, as this is in the
    // loader's lock.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), wide(MESSAGE).as_ptr(), wide(TITLE).as_ptr(), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST);
        TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::abort()
}

/// The title among the modules already loaded.
fn loaded_title() -> Option<usize> {
    let mut modules = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0;
    // SAFETY: room for that many handles; our own process.
    let got = unsafe {
        K32EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), size_of_val(modules.as_slice()) as u32, &mut needed)
    };
    if got == 0 {
        tracing::warn!("the loaded modules could not be listed: {}", std::io::Error::last_os_error());
        return None;
    }
    modules.truncate(needed as usize / size_of::<usize>());
    modules.into_iter().map(|m| m as usize).find(|&base| timestamp(base) == Some(TIMESTAMP))
}

unsafe extern "system" fn notified(reason: u32, data: *const Loaded, _: *mut c_void) {
    const LOADED: u32 = 1;
    if reason != LOADED || data.is_null() {
        return;
    }
    // SAFETY: the loader's data for this reason.
    let (base, size) = unsafe { ((*data).base as usize, (*data).size) };
    if size < LARGE {
        return;
    }
    let _ = std::panic::catch_unwind(|| match timestamp(base) {
        Some(TIMESTAMP) if !FOUND.swap(true, Ordering::AcqRel) => mapped(base),
        Some(TIMESTAMP) | None => {}
        Some(other) => tracing::warn!("a module of {size:#x} bytes is not the build the mod knows (1.0.2.1): link time {other:#x}"),
    });
}

/// The link time in the headers at `base`, if there are any.
fn timestamp(base: usize) -> Option<u32> {
    // SAFETY: the loader's module: its headers are mapped.
    unsafe {
        if (base as *const u16).read_unaligned() != 0x5a4d {
            return None;
        }
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt as *const u32).read_unaligned() == 0x4550).then(|| ((nt + 8) as *const u32).read_unaligned())
    }
}

/// The title is mapped at `base` and nothing of it has run; its imports may not be bound yet. On the
/// launcher's thread, under the loader's lock: no module is loaded and no thread waited for here.
fn mapped(base: usize) {
    tracing::info!("the title is mapped at {base:#x}");
    larp_hle::runtime::set_main_image(base);
    if larp_hle::standalone::phone_only() {
        return crate::phone_only::install(base);
    }
    // SAFETY: the title's image; nothing of it runs yet.
    unsafe { larp_hle::standalone::enginepad::install(base) };
    // The order of `apps/larp` `run.rs`: the look hook, native input (which asks for it), the rest.
    larp_hle::mouselook::install_for(BUILD, base);
    crate::native_input::install(BUILD, base);
    if !larp_hle::native::enabled() {
        tracing::error!("native input was not placed (see above): the launcher has controllers only now; take the mod out to have its own keyboard path back");
        return;
    }
    larp_hle::vehicle::install_for(BUILD, base);
    if let Some(view) = larp_game::hooks::hooks(BUILD).and_then(|h| h.first_person.as_ref()) {
        // SAFETY: that build's accessor; the key is read on the title's input update.
        unsafe { larp_hle::firstperson::change_directly(base + view.view_state, view.view_mode_at) };
    }
    // SAFETY: the title's image, mapped for good; no title code runs yet.
    unsafe {
        if let Some(image) = LoadedImage::attached(base) {
            crate::prompts::install(&image, BUILD);
        }
    }
    let slot = base + GAME_INPUT_SLOT;
    // SAFETY: the import slot, in the mapped image.
    let unbound = unsafe { (slot as *const usize).read_volatile() };
    // An unbound slot has an ordinal (the top bit) or an offset in the image. An address: bound
    // already, and taken now, as the title may start any moment. The launcher's input is not made here
    // but when the title asks ours for its own: see [`larp_hle::standalone::copy_launcher_methods`].
    if unbound >> 63 == 0 && unbound > u32::MAX as usize {
        put_input(slot, unbound);
        return;
    }
    let started = std::thread::Builder::new().name("native input: import".into()).spawn(move || take_input(slot, unbound));
    if let Err(e) = started {
        tracing::error!("no thread to take the input with: {e}");
    }
}

/// Puts our `GameInputCreate` in the title's import slot once the launcher has put its own there
/// (the slot held `unbound` before). A launcher that takes long is told of in the log and looked at
/// less often, not given up on: it may only be slow.
///
/// The slot is watched without sleeping for the first [`LATE`](take_input) and taken at once: another
/// mod that waits for the same import (PandaMart polls it every 2 ms) must find ours there, not the
/// launcher's. Had it the launcher's, its wrappers would see only the launcher's pad (no mouse
/// presses) and run on the hub's thread (PandaMart #20). The launcher binds in well under a second.
fn take_input(slot: usize, unbound: usize) {
    const LATE: Duration = Duration::from_secs(30);
    let began = Instant::now();
    let read = || {
        // SAFETY: as in [`mapped`].
        unsafe { (slot as *const usize).read_volatile() }
    };
    let mut said = false;
    let launchers = loop {
        let now = read();
        if now != unbound && now != 0 {
            break now;
        }
        if began.elapsed() < LATE {
            std::thread::yield_now();
            continue;
        }
        if !said {
            said = true;
            tracing::warn!("the launcher has not bound the title's GameInputCreate after {} s; still waiting: until it does, the menu pointer and the mod's menu do not work", LATE.as_secs());
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    if put_input(slot, launchers) {
        // This is a thread of ours, outside the loader's lock.
        larp_hle::standalone::copy_launcher_methods();
    }
}

/// Puts ours in the slot in place of `launchers`; whether the title's input is now made from the launcher's. May run under
/// the loader's lock, so nothing of the launcher's is called here.
fn put_input(slot: usize, launchers: usize) -> bool {
    const SETTLE: Duration = Duration::from_millis(5);
    if larp_hle::standalone::enginepad::on() {
        // Nothing calls that import in Darner's and Tequila's native versions, and their own functions went in before it was bound.
        // SAFETY: the title does not run yet.
        unsafe { larp_hle::standalone::enginepad::start() };
        tracing::info!("the title's input goes through the mod (a native version's own pad)");
        crate::window::start();
        return false;
    }
    let read = || {
        // SAFETY: as in [`mapped`].
        unsafe { (slot as *const usize).read_volatile() }
    };
    // SAFETY: what the launcher bound that import to.
    unsafe { larp_hle::standalone::set_launcher_input(launchers) };
    let ours = larp_hle::standalone::game_input_create as *const () as usize;
    for _ in 0..200 {
        // SAFETY: eight bytes in our own process. The launcher may be at its own write to the page:
        // ours fails instead of faulting if it takes the access back first, and the page is left
        // writable so that we never take it from under the launcher.
        unsafe {
            let mut was = 0;
            VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut was);
            WriteProcessMemory(GetCurrentProcess(), slot as *const _, (&raw const ours).cast(), 8, std::ptr::null_mut());
        }
        if read() == ours {
            tracing::info!("the title's input goes through the mod (the launcher's GameInputCreate is at {launchers:#x})");
            crate::window::start();
            return true;
        }
        std::thread::sleep(SETTLE);
    }
    tracing::error!("the title's import slot could not be written: {}; keys work, the menu pointer and the mod's menu do not", std::io::Error::last_os_error());
    false
}

#[cfg(test)]
mod tests {
    use super::idle;

    #[test]
    fn two_mice_never_run_together() {
        assert!(idle(true, false), "larp-more-better 0.9's PC version");
        assert!(!idle(false, false), "0.8, or 0.9's other version: a hook there is in use (issue #33)");
        assert!(!idle(true, true), "0.9 told to keep its own");
    }
}
