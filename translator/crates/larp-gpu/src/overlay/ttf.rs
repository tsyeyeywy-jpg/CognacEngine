//! Native Windows TrueType (`Segoe UI`) anti-aliased glyph rasterizer via GDI
//! `GetGlyphOutlineW(GGO_GRAY8_BITMAP)`. Zero extra crate dependencies; produces
//! crisp proportional text identical to the NVIDIA GeForce Experience overlay.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

pub(crate) struct Glyph {
    pub width: u32,
    pub height: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub advance: i32,
    /// Alpha coverage 0..=255, row-major (`width * height`).
    pub alpha: Vec<u8>,
}

struct FontCache {
    hdc: usize,
    fonts: HashMap<(u32, bool), usize>,
    glyphs: HashMap<(char, u32, bool), Glyph>,
}

fn cache() -> &'static Mutex<FontCache> {
    static CACHE: OnceLock<Mutex<FontCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let hdc = unsafe { CreateCompatibleDC(None) };
        Mutex::new(FontCache {
            hdc: hdc.0 as usize,
            fonts: HashMap::new(),
            glyphs: HashMap::new(),
        })
    })
}

fn ensure_font(c: &mut FontCache, px_height: u32, semibold: bool) -> HFONT {
    let key = (px_height, semibold);
    if let Some(&raw) = c.fonts.get(&key) {
        return HFONT(raw as *mut _);
    }
    let weight = if semibold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 };
    let hfont = unsafe {
        CreateFontW(
            -(px_height as i32),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            FF_SWISS.0 as u32 | VARIABLE_PITCH.0 as u32,
            w!("Segoe UI"),
        )
    };
    c.fonts.insert(key, hfont.0 as usize);
    hfont
}

fn raster_glyph(hdc: HDC, ch: char) -> Glyph {
    let mat = MAT2 {
        eM11: FIXED { fract: 0, value: 1 },
        eM12: FIXED { fract: 0, value: 0 },
        eM21: FIXED { fract: 0, value: 0 },
        eM22: FIXED { fract: 0, value: 1 },
    };
    let mut gm = GLYPHMETRICS::default();
    let code = ch as u32;
    let size = unsafe {
        GetGlyphOutlineW(hdc, code, GGO_GRAY8_BITMAP, &mut gm, 0, None, &mat)
    };
    if size == GDI_ERROR as u32 {
        return Glyph {
            width: 0,
            height: 0,
            bearing_x: 0,
            bearing_y: 0,
            advance: 6,
            alpha: Vec::new(),
        };
    }
    let w = gm.gmBlackBoxX;
    let h = gm.gmBlackBoxY;
    let advance = i32::from(gm.gmCellIncX);
    if size == 0 || w == 0 || h == 0 {
        return Glyph {
            width: 0,
            height: 0,
            bearing_x: gm.gmptGlyphOrigin.x,
            bearing_y: gm.gmptGlyphOrigin.y,
            advance,
            alpha: Vec::new(),
        };
    }
    let mut raw = vec![0u8; size as usize];
    let got = unsafe {
        GetGlyphOutlineW(
            hdc,
            code,
            GGO_GRAY8_BITMAP,
            &mut gm,
            size,
            Some(raw.as_mut_ptr().cast()),
            &mat,
        )
    };
    if got == GDI_ERROR as u32 {
        return Glyph {
            width: 0,
            height: 0,
            bearing_x: 0,
            bearing_y: 0,
            advance,
            alpha: Vec::new(),
        };
    }
    // GDI pads each scanline to a 4-byte (DWORD) boundary; values are 0..=64.
    let stride = ((w as usize) + 3) & !3;
    let mut alpha = vec![0u8; (w * h) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let v = raw.get(y * stride + x).copied().unwrap_or(0).min(64);
            alpha[y * w as usize + x] = ((u16::from(v) * 255 + 32) / 64).min(255) as u8;
        }
    }
    Glyph {
        width: w,
        height: h,
        bearing_x: gm.gmptGlyphOrigin.x,
        bearing_y: gm.gmptGlyphOrigin.y,
        advance,
        alpha,
    }
}

/// Measures the horizontal advance (in pixels) of `text` at `px_height`.
pub(crate) fn measure(text: &str, px_height: u32, semibold: bool) -> i32 {
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    let hdc = HDC(c.hdc as *mut _);
    let hfont = ensure_font(&mut c, px_height, semibold);
    let mut selected = false;
    let mut total = 0i32;
    for ch in text.chars() {
        let key = (ch, px_height, semibold);
        if !c.glyphs.contains_key(&key) {
            if !selected {
                unsafe { SelectObject(hdc, HGDIOBJ(hfont.0)) };
                selected = true;
            }
            let g = raster_glyph(hdc, ch);
            c.glyphs.insert(key, g);
        }
        if let Some(g) = c.glyphs.get(&key) {
            total += g.advance;
        }
    }
    total
}

/// Draws `text` with baseline at `(x, baseline_y)` into `pixels` (`width x height` RGBA8).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    pixels: &mut [[u8; 4]],
    width: u32,
    height: u32,
    mut x: i32,
    baseline_y: i32,
    px_height: u32,
    semibold: bool,
    text: &str,
    colour: [u8; 3],
    blend: impl Fn([u8; 4], [u8; 4]) -> [u8; 4],
) {
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    let hdc = HDC(c.hdc as *mut _);
    let hfont = ensure_font(&mut c, px_height, semibold);
    let mut selected = false;
    for ch in text.chars() {
        let key = (ch, px_height, semibold);
        if !c.glyphs.contains_key(&key) {
            if !selected {
                unsafe { SelectObject(hdc, HGDIOBJ(hfont.0)) };
                selected = true;
            }
            let g = raster_glyph(hdc, ch);
            c.glyphs.insert(key, g);
        }
        if let Some(g) = c.glyphs.get(&key) {
            let gx0 = x + g.bearing_x;
            let gy0 = baseline_y - g.bearing_y;
            for gy in 0..g.height as i32 {
                let py = gy0 + gy;
                if py < 0 || py >= height as i32 {
                    continue;
                }
                for gx in 0..g.width as i32 {
                    let px = gx0 + gx;
                    if px < 0 || px >= width as i32 {
                        continue;
                    }
                    let a = g.alpha[(gy as u32 * g.width + gx as u32) as usize];
                    if a > 0 {
                        let idx = (py as u32 * width + px as u32) as usize;
                        pixels[idx] = blend(pixels[idx], [colour[0], colour[1], colour[2], a]);
                    }
                }
            }
            x += g.advance;
        }
    }
}
