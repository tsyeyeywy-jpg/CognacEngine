//! Loads the mod and then the title's image, as a launcher does, and binds the one import the mod
//! takes; no title code is run. `load <native_input.dll> <larp-image-b99f….dll>`: the second is a
//! launcher's prepared copy (its `cache\images`). The mod's log says what was placed.
//! With `late` as a third argument the image is loaded and bound first, the mod after it. `taken` is `late` with the
//! launcher's own camera hook in: the mod shows its message and ends the process. With `PhoneOnly = 1` in the
//! options beside the mod it checks that nothing but the phone's places is changed.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::ffi::c_void;
    use std::time::Duration;
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LoadLibraryW};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let mut args = std::env::args().skip(1);
    let (dll, image) = (args.next().expect("the mod"), args.next().expect("the image"));
    let how = args.next().unwrap_or_default();
    let (late, taken) = (how == "late" || how == "taken", how == "taken");
    let launchers = larp_hle::standalone::game_input_create as *const () as usize;
    // SAFETY: the image without entry point; the import slot is that build's.
    let bind = |base: usize| unsafe {
        let slot = (base + 0x679_3f10) as *mut usize;
        println!("slot before binding: {:#x}, controls made: {}", *slot, *((base + 0xab7_7bd4) as *const u32));
        let mut old = 0;
        assert!(VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) != 0);
        slot.write_volatile(launchers);
        VirtualProtect(slot.cast(), 8, old, &mut old);
        slot
    };
    // SAFETY: the mod, then an image without entry point.
    unsafe {
        if late {
            let base = LoadLibraryExW(wide(&image).as_ptr(), std::ptr::null_mut(), 0) as usize;
            assert!(base != 0, "the image: {}", std::io::Error::last_os_error());
            bind(base);
            if taken {
                let look = (base + 0xe4e3d0) as *mut u8;
                let mut old = 0;
                assert!(VirtualProtect(look.cast(), 1, PAGE_READWRITE, &mut old) != 0);
                look.write_volatile(0xe9);
                VirtualProtect(look.cast(), 1, old, &mut old);
            }
        }
        let module = LoadLibraryW(wide(&dll).as_ptr()) as usize;
        assert!(module != 0, "the mod: {}", std::io::Error::last_os_error());
        for name in ["LARP_MNK", "LARP_NATIVE_INPUT", "LARP_CONTROLS", "LARP_MAP_MOUSE", "LARP_PROMPTS"] {
            println!("{name}={:?}", std::env::var(name));
        }
        let started = std::time::Instant::now();
        let base = LoadLibraryExW(wide(&image).as_ptr(), std::ptr::null_mut(), 0) as usize;
        assert!(base != 0, "the image: {}", std::io::Error::last_os_error());
        println!("image at {base:#x}, mapped and hooked in {:?}", started.elapsed());
        for site in [0xe4e3d0usize, 0x2232ff0, 0x1b4e4a0, 0x7c5ee1, 0x62f3388] {
            println!("{site:#x}: {:02x?}", std::slice::from_raw_parts((base + site) as *const u8, 8));
        }
        let phone_only = std::path::Path::new(&dll).with_file_name("native-input").join("native-input.ini");
        if std::fs::read_to_string(phone_only).is_ok_and(|t| t.lines().any(|l| l.trim() == "PhoneOnly = 1")) {
            let slot = if late { (base + 0x679_3f10) as *mut usize } else { bind(base) };
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(slot.read_volatile(), launchers, "the launcher's input is left alone");
            let hooked = |site: usize| ((base + site) as *const u8).read() == 0xe9;
            assert!([0x4db8640usize, 0x501bd10, 0x7ccb90, 0x232f308].into_iter().all(hooked), "the phone is in");
            assert!(![0xe4e3d0usize, 0x2232ff0, 0x1b4e4a0, 0x7c5ee1, 0x62f3388, 0x232f300, 0x2322ea0].into_iter().any(hooked), "and nothing else");
            println!("the phone alone: done");
            return;
        }
        let slot = if late { (base + 0x679_3f10) as *mut usize } else { bind(base) };
        let mut now = launchers;
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(10));
            now = slot.read_volatile();
            if now != launchers {
                break;
            }
        }
        assert!(now != launchers, "the slot was not taken");
        println!("slot taken: {now:#x} (the mod is at {module:#x})");
        let create: unsafe extern "system" fn(*mut *mut c_void) -> i32 = std::mem::transmute(now);
        let mut input = std::ptr::null_mut();
        println!("GameInputCreate: {:#x}, {input:?}", create(&mut input));
        type Read = unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut *mut c_void) -> i32;
        let read: Read = std::mem::transmute(*((*(input as *const usize) + 0x20) as *const usize));
        for (kind, name) in [(0x4_0000, "gamepad"), (0x10, "keyboard"), (0x20, "mouse")] {
            for _ in 0..20 {
                let mut reading = std::ptr::null_mut();
                let result = read(input, kind, std::ptr::null_mut(), &mut reading);
                if result == 0 || kind == 0x20 {
                    println!("{name} reading: {result:#x} {}", if reading.is_null() { "none" } else { "ok" });
                    break;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    println!("done");
}
