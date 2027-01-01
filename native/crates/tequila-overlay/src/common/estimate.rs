//! Shared with the launcher. A preset estimate only, not an allocation limit.
pub fn estimate(series_x: bool, output: (u32, u32), fg: u32, rr: bool, neural: bool, warp: bool) -> f64 {
    // RTX 3070 anchors in hundredths of a GiB. The 6.80 Series X
    // measurement already includes the 1.10 cost of 4K output.
    let base = if series_x { 570 } else { 540 };
    let pixels = u64::from(output.0) * u64::from(output.1);
    let resolution = if pixels >= 3840 * 2160 {
        110
    } else if pixels >= 2560 * 1440 {
        50
    } else {
        0
    };
    let fg = match fg {
        0 | 1 => 0,
        2 => 45,
        3 => 60,
        _ => 75,
    };
    let extras = 90 * i32::from(rr) + 80 * i32::from(neural) + 25 * i32::from(warp);
    f64::from(base + resolution + fg + extras) / 100.0
}
