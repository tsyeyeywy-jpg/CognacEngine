//! Native keyboard and mouse (`apps/larp` `native_input`) as a mod: `native_input.dll` in a
//! launcher's `mods` folder, for any launcher that loads mods before the title runs.
//!
//! What happens, in order:
//! 1. `DllMain` ([`attach`]): the launcher's own keyboard path is turned off through its
//!    environment variables, which it has not read yet, and the loader is asked to say when a
//!    module is mapped.
//! 2. The launcher maps the title ([`image::mapped`]): the hooks go in there and then, before the
//!    launcher goes on and long before any title code runs, so no thread can be in what is patched.
//!    A launcher that maps the title first and loads its mods just before starting it gets the same
//!    at once ([`image::watch`]), but has read its variables by then: its keyboard path has to be
//!    off in its own settings.
//! 3. The launcher binds the title's imports: `GameInputCreate` is replaced with ours, which
//!    makes the title's pad and keyboard from the launcher's (`larp_hle::standalone`).
//! 4. The title's window gets our procedure in front of its own ([`window`]), and the menu and
//!    the gym's meter a see-through window above it ([`overlay`]).
//!
//! With `PhoneOnly = 1` in the options none of that but the hooks' time: the launcher's input is left as it is and the
//! phone by touch goes in alone ([`phone_only`]).
//!
//! The input itself (`native_*.rs`, `prompt_rebind.rs`) is the same source as the launcher build's
//! (`apps/larp/src` in VODKA).

#![cfg(windows)]

mod analog_sdk;
mod item_use;
mod migrate;
mod middle_finger;
mod native_dial;
mod native_glide;
mod native_grind;
mod native_gym;
mod native_input;
mod native_live;
mod nitrous;
mod native_pool;
mod native_rev;
mod native_steer;
mod native_throttle;
mod native_meditation;
mod presets;
mod prompt_rebind;
mod vehicle_menu;

mod image;
mod launcher_click;
mod launcher_view;
mod overlay;
mod pass_pages;
mod phone_mouse;
mod phone_only;
mod phone_overlay;
mod photo;
mod prompts;
mod setup;
mod wardrobe;
mod wheel_keys;
mod blinkers;
mod chords;
mod window;

use std::ffi::c_void;

use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: *mut c_void, reason: u32, _: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        // Nothing of ours may stop the launcher: a failure leaves it as it would be without us.
        let _ = std::panic::catch_unwind(|| attach(module as usize));
    }
    1
}

fn attach(module: usize) {
    if std::env::var("NATIVE_INPUT").is_ok_and(|v| matches!(v.trim(), "0" | "off")) {
        return;
    }
    let mut pinned = std::ptr::null_mut();
    // SAFETY: an address of this module; pinned, as the title's code will point into it.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            attach as *const () as *const u16,
            &mut pinned,
        )
    };
    let Some(()) = setup::start(module) else { return };
    image::watch();
}
