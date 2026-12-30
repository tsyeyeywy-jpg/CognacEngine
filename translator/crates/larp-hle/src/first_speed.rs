//! Fixes dotted/noisy ray-traced sun shadows on stationary objects when a
//! drawable is first created (e.g. after an LOD change).
//!
//! When the title copies an entity's state into a fresh drawable, its old
//! matrix position is (0, 0, 0), so the computed single-frame delta equals
//! its full world position and stays in `drawable+0xF4` for stationary
//! props, causing RT sun shadow temporal accumulation to drop history.
//!
//! Stores 0 when the old position is (0, 0, 0) or when the move is >= 64 m
//! in one frame. Disable with `CONGAC_FIRST_SPEED=0` or `LARP_FIRST_SPEED=0`.

/// The first 16 hex digits of the supported build's BLAKE3 hash.
const KNOWN_BUILD: &str = "b99f876b74d4a77f";

/// `mov [rdi+0xF4], eax`
const STORE: usize = 0x0008_fbd8;
const STORE_OLD: [u8; 6] = [0x89, 0x87, 0xf4, 0x00, 0x00, 0x00];

/// ```text
/// mov ecx, [rsi+0x30]; or ecx, [rsi+0x34]; or ecx, [rsi+0x38]; jz none
/// cmp eax, 22 << 27; jb keep
/// none: xor eax, eax
/// keep: mov [rdi+0xf4], eax; ret
/// ```
const STORE_STUB: [u8; 27] = [
    0x8b, 0x4e, 0x30, 0x0b, 0x4e, 0x34, 0x0b, 0x4e, 0x38, 0x74, 0x07, 0x3d, 0x00, 0x00, 0x00, 0xb0,
    0x72, 0x02, 0x31, 0xc0, 0x89, 0x87, 0xf4, 0x00, 0x00, 0x00, 0xc3,
];

fn enabled(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| v.trim() == "0")
}

/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let raw = std::env::var("CONGAC_FIRST_SPEED")
        .ok()
        .or_else(|| std::env::var("LARP_FIRST_SPEED").ok());
    if !enabled(raw.as_deref()) {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(KNOWN_BUILD) {
        return;
    }
    // SAFETY: caller guarantees mapped title image and no title thread running yet;
    // `call_stub` verifies original bytes before patching.
    match unsafe { larp_loader::call_stub(base + STORE, &STORE_OLD, &STORE_STUB) } {
        Ok(()) => tracing::info!(
            "first speed: stationary drawables keep clean RT sun shadows (CONGAC_FIRST_SPEED=0 disables)"
        ),
        Err(e) => tracing::warn!(error = ?e, "first speed: not installed"),
    }
}
