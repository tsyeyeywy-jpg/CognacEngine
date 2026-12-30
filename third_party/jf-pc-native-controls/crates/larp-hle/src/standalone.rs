//! Native input as a mod of its own (`apps/native-mod`): this crate inside a DLL that a launcher
//! loads from its mods folder, beside that launcher's own copy of the same code.
//!
//! The launcher keeps the console's system API; the DLL only takes the input. What that changes
//! here, all of it off unless [`start`] was called:
//! - the settings are files in the mod's own folder ([`dir`]), and the launcher's environment
//!   variables (which the DLL sets to turn the launcher's keyboard path off) are not read;
//! - the title's pad and keyboard come from the launcher's `GameInputCreate`
//!   (`modules::gameinput::launcher`), not from SDL or XInput;
//! - the menu is a panel of its own (`settings::panel`), on a key of its own ([`menu_key`]).
//!
//! With [`phone_only`] the DLL takes no input at all but the mouse while the phone is out: no pad or keyboard is made
//! here, and the panel shows the phone's settings alone.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Mod {
    dir: PathBuf,
    menu_key: u8,
    phone_only: bool,
}

static MOD: OnceLock<Mod> = OnceLock::new();

/// This copy of the crate serves the mod whose files are in `dir`; its menu opens on the
/// virtual key `menu_key`. `phone_only`: for the phone by touch and nothing else. Call before anything else here.
pub fn start(dir: PathBuf, menu_key: u8, phone_only: bool) {
    let _ = MOD.set(Mod { dir, menu_key, phone_only });
}

pub fn on() -> bool {
    MOD.get().is_some()
}

/// The phone by touch is all the mod does.
pub fn phone_only() -> bool {
    MOD.get().is_some_and(|m| m.phone_only)
}

/// The mod's folder.
pub fn dir() -> Option<&'static Path> {
    MOD.get().map(|m| m.dir.as_path())
}

/// The menu's key: F10, or the mod's.
pub fn menu_key() -> u8 {
    MOD.get().map_or(0x79, |m| m.menu_key)
}

/// The launcher's `GameInputCreate`, whose devices ours are made from.
pub use crate::modules::gameinput::launcher::set_create as set_launcher_input;
/// Copies the launcher's input methods (after the title's import is ours; never under the loader's lock).
pub use crate::modules::gameinput::launcher::copy_methods as copy_launcher_methods;
/// The title's pad in Darner's native version, which has no `GameInputCreate`.
pub use crate::modules::gameinput::enginepad;
/// The title's `GameInputCreate` while the mod is in.
pub use crate::modules::gameinput::GameInputCreate as game_input_create;
/// A message of the title's window, before its own procedure.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    crate::settings::panel::triggers::window_message(hwnd, message, wparam, lparam)
        .or_else(|| crate::settings::panel::window_message(hwnd, message, wparam, lparam))
        .or_else(|| crate::modules::gameinput::mnk::window_message(hwnd, message, wparam, lparam))
}
/// The menu's panel, for the DLL to show.
pub use crate::settings::panel::{Picture, Shown, shown as panel};
/// The trigger box's window (Shift + the menu's key), for the DLL to show.
pub use crate::settings::panel::triggers::shown as trigger_box;
/// The speed bar while driving ([`crate::throttle`]), for the DLL to show.
pub use crate::settings::panel::throttle::shown as gas_bar;
/// The same panel worked without the window's messages or the input poll ([`phone_only`]).
pub use crate::settings::panel::{Act as MenuAct, is_open as menu_open, mouse as menu_mouse, turn as turn_menu};
