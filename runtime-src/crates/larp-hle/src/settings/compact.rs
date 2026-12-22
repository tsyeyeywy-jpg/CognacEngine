//! City settings sheet, after LarpMoreBetter 0.8.0 larp-ingame-ui/paint.rs
//! and larp-ui/theme.rs (GPL-3.0-or-later). Use City's actual view and input.
//! Rasterize only the foreground sheet. The game remains visible behind it.
use super::*;

const INK: Rgb = (247, 242, 238);
const SOFT: Rgb = (189, 180, 200);
const HAIR: Rgb = (53, 45, 63);
const BASE: Rgb = (13, 11, 20);
const HOVER: Rgb = (38, 33, 54);
const CYAN: Rgb = (79, 227, 240);
const GOLD: Rgb = (255, 201, 92);
const SUN: Rgb = (255, 162, 122);
const PINK: Rgb = (255, 95, 162);

fn dimensions(w: u32, h: u32) -> Option<(u32, u32)> {
    if w < 600 || h < 360 {
        return None;
    }
    // In 1080p coordinates, like the source sheet. Keep even 16:10
    // and small displays inside the right-side compositor limit.
    let unit = |n: u32| n * h / 1080;
    let width = (w * 30 / 100)
        .clamp(unit(560), unit(760))
        .max(340)
        .min(w * 2 / 5);
    Some((width, h - 2 * (h / 45).clamp(8, 48)))
}
fn first(total: usize, cursor: usize, visible: usize) -> usize {
    cursor
        .saturating_sub(visible / 2)
        .min(total.saturating_sub(visible))
}

fn rounded(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32, col: Rgb) {
    let r = r.min(w * 0.5).min(h * 0.5);
    if r <= 0. {
        return;
    }
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    c.shape((x, y, x + w, y + h), col, 1., true, |px, py| {
        let dx = ((px - cx).abs() - w * 0.5 + r).max(0.);
        let dy = ((py - cy).abs() - h * 0.5 + r).max(0.);
        dx.hypot(dy) - r
    });
}
fn center(c: &mut Canvas, x: f32, y: f32, s: &str, f: Font, color: Rgb) {
    let left = x - c.width(s, f) * 0.5;
    c.text(left, y, s, f, color);
}
fn track(c: &mut Canvas, right: f32, cy: f32, k: f32, on: bool) {
    let x = right - 52. * k;
    let y = cy - 14. * k;
    if on {
        // Gradient clipped to both semicircles.
        for i in 0..(28. * k).round() as i32 {
            let t = (i as f32 + 0.5) / k - 14.;
            let dx = 14. * k - (196. - t * t).max(0.).sqrt() * k;
            c.gradient(
                x + dx,
                y + i as f32,
                right - dx,
                y + i as f32 + 1.,
                SUN,
                PINK,
            );
        }
    } else {
        c.capsule(x, y, 52. * k, 28. * k, (117, 107, 140));
        c.capsule(x + k, y + k, 50. * k, 26. * k, HOVER);
    }
    c.disc(
        right - if on { 14. } else { 38. } * k,
        cy,
        10. * k,
        if on { INK } else { SOFT },
    );
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn AddFontMemResourceEx(
        data: *const u8,
        size: u32,
        reserved: *mut c_void,
        count: *mut u32,
    ) -> *mut c_void;
    fn GetDeviceCaps(dc: *mut c_void, index: i32) -> i32;
}

// Private for the lifetime of the process. No font installation on the user's machine.
fn inter() -> bool {
    static LOADED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOADED.get_or_init(|| {
        let fonts: [&[u8]; 2] = [
            include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
        ];
        fonts.iter().all(|font| {
            let mut count = 0;
            // SAFETY: each slice references a complete bundled font for the life of the process.
            unsafe {
                !AddFontMemResourceEx(
                    font.as_ptr(),
                    font.len() as u32,
                    std::ptr::null_mut(),
                    &mut count,
                )
                .is_null()
            }
        })
    })
}

fn arrow(c: &mut Canvas, x: f32, y: f32, k: f32, right: bool, col: Rgb) {
    c.shape(
        (x - 6. * k, y - 9. * k, x + 6. * k, y + 9. * k),
        col,
        1.,
        true,
        |px, py| {
            let v = (px - x) * if right { 1. } else { -1. };
            (-6. * k - v).max((py - y).abs() * 0.8 + (v - 6. * k) * 0.6)
        },
    );
}

fn box_fill(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    stroke: Rgb,
    fill: Rgb,
    k: f32,
) {
    rounded(c, x, y, w, h, r, stroke);
    let d = k.max(1.);
    rounded(c, x + d, y + d, w - 2. * d, h - 2. * d, r - d, fill);
}

pub(super) fn sidebar(v: &View, width: u32, height: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let (pw, ph) = dimensions(width, height)?;
    let mut c = Canvas::new(pw, ph, false)?;
    let (w, h) = (pw as f32, ph as f32);
    let k = (h / 1261.).min(w / 685.);
    let fit = v.text.clamp(1., 1.4);
    let x = 48. * k;
    let right = w - x;
    let inner = right - x;
    let outer = x - 15. * k;
    let span = inner + 30. * k;
    let loaded = inter();
    let font = |size: f32, bold: bool| {
        let face = match (loaded, bold) {
            (true, true) => "Inter SemiBold",
            (true, false) => "Inter",
            _ => "Segoe UI",
        };
        (
            face,
            (size * k).round().max(7.) as u32,
            if bold { 600 } else { 400 },
        )
    };
    let label = font(22. * fit, true);
    let small = font(16. * fit.min(1.15), true);
    let body = font(19. * fit.min(1.1), false);
    let ui = font(19., false);
    let title = font(34., true);
    let alpha = (255. * (1. - f32::from(v.see) / 100.))
        .round()
        .clamp(1., 255.) as u8;
    for (y, line) in c.px().chunks_exact_mut(pw as usize * 4).enumerate() {
        let t = ((195. - y as f32 / k) / 140.).clamp(0., 1.);
        let (r, g, b) = mix_rgb((10, 7, 14), (42, 39, 43), t);
        for px in line.chunks_exact_mut(4) {
            px.copy_from_slice(&[b, g, r, alpha]);
        }
    }
    let modal = v.ask_reset || v.choosing.is_some();
    c.text(x, 21. * k, "COGNAC SETTINGS", font(16., true), CYAN);
    let heading = if v.ask_reset {
        "Reset Settings"
    } else if modal {
        &v.help_title
    } else {
        &v.tabs[v.tab]
    };
    let seg = 129. * k;
    let heading = c.fitted(
        heading,
        title,
        if modal {
            inner
        } else {
            inner - seg * 2. - 10. * k
        },
    );
    c.text(x, 57. * k, &heading, title, INK);
    if !modal {
        let left = right - seg * 2.;
        let active = usize::from(!v.simple);
        c.capsule(left, 33. * k, 2. * seg, 46. * k, BASE);
        box_fill(
            &mut c,
            left + active as f32 * seg + 3. * k,
            36. * k,
            seg - 6. * k,
            40. * k,
            20. * k,
            (86, 74, 107),
            HOVER,
            k,
        );
        for (i, word) in ["Simple", "Advanced"].iter().enumerate() {
            center(
                &mut c,
                left + seg * (i as f32 + 0.5),
                56. * k,
                word,
                ui,
                if i == active { INK } else { SOFT },
            );
        }
    }
    // GDI reports 0 or 1 when the refresh rate is not known.
    let hz = unsafe { GetDeviceCaps(c.dc, 116) };
    let hz = if hz > 1 {
        format!(" · {hz} Hz")
    } else {
        String::new()
    };
    let range = if larp_gpu::hdr::hdr_active() {
        "HDR"
    } else {
        "SDR"
    };
    let mut edge = right;
    if let Some((_, delta)) = v.performance {
        let diff = format!("{delta:+} FPS");
        let dw = c.width(&diff, ui) + 24. * k;
        let (fg, bg) = match delta.cmp(&0) {
            std::cmp::Ordering::Less => ((255, 126, 147), (70, 30, 42)),
            std::cmp::Ordering::Greater => ((96, 233, 180), (21, 54, 46)),
            _ => (SOFT, HOVER),
        };
        c.capsule(edge - dw, 81. * k, dw, 30. * k, bg);
        center(&mut c, edge - dw / 2., 95. * k, &diff, ui, fg);
        edge -= dw + 11. * k;
    }
    let info = v
        .performance
        .map(|(fps, _)| format!("{fps:.0} FPS · {:.1} ms", 1000. / fps))
        .unwrap_or_else(|| "— FPS · — ms".into());
    c.text_right(edge, 95. * k, &info, ui, INK);
    let room = edge - x - c.width(&info, ui) - 10. * k;
    let res = c.fitted(&format!("{width} × {height}{hz} · {range}"), ui, room);
    c.text(x, 95. * k, &res, ui, SOFT);
    let tab_font = font(19., false);
    c.capsule(x, 124. * k, inner, 50. * k, BASE);
    let widths: Vec<f32> = v.tabs.iter().map(|s| c.width(s, tab_font)).collect();
    let spacing = (inner - widths.iter().sum::<f32>()) / widths.len().max(1) as f32;
    let mut start = x;
    for (i, (word, tw)) in v.tabs.iter().zip(widths).enumerate() {
        let sw = tw + spacing;
        let mid = start + sw * 0.5;
        if i == v.tab {
            rounded(
                &mut c,
                start + 2. * k,
                127. * k,
                sw - 4. * k,
                46. * k,
                23. * k,
                HOVER,
            );
            c.gradient(mid - 20. * k, 168. * k, mid + 20. * k, 172. * k, SUN, PINK);
        }
        let t = c.fitted(word, tab_font, sw - 3. * k);
        center(
            &mut c,
            mid,
            150. * k,
            &t,
            tab_font,
            if i == v.tab { INK } else { SOFT },
        );
        start += sw;
    }
    let top = 194. * k;
    let row_h = 79.5 * k * fit;
    let actions = h - 124. * k;
    let warn = if v.restarts > 0 && !modal {
        110. * k
    } else {
        0.
    };
    let help_h = (114. + (fit - 1.) * 105.) * k;
    let help_y = actions - 15. * k - warn - help_h;
    let count = (((help_y - 6. * k - top) / row_h).floor() as usize).max(1);
    let rows: Vec<usize> = v
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| matches!(l, Line::Row { .. }).then_some(i))
        .collect();
    let (total, pos) = match v.choosing {
        Some(i) => (v.options.len(), i),
        None => (
            rows.len(),
            rows.iter().position(|&i| i == v.picked).unwrap_or(0),
        ),
    };
    let first_row = first(total, pos, count);
    if v.ask_reset {
        for (i, s) in c
            .wrap(&v.words.reset_text, label, inner)
            .iter()
            .take(8)
            .enumerate()
        {
            c.text(x, top + (32. + i as f32 * 43.) * k, s, label, INK);
        }
    } else {
        for i in first_row..total.min(first_row + count) {
            let y = top + (i - first_row) as f32 * row_h;
            let mid = y + row_h * 0.49;
            let focus = i == pos && v.footer.is_none();
            if focus {
                c.rect(
                    x - 10. * k,
                    y + 2. * k,
                    right + 10. * k,
                    y + row_h - 2. * k,
                    HOVER,
                    0.33,
                    false,
                );
                rounded(
                    &mut c,
                    x - 16. * k,
                    mid - 15. * k,
                    4. * k,
                    30. * k,
                    2. * k,
                    PINK,
                );
            }
            if i + 1 < total {
                c.rect(x, y + row_h - k, right, y + row_h, HAIR, 1., true);
            }
            if v.choosing.is_some() {
                let (word, active) = &v.options[i];
                let txt = c.fitted(word, label, inner - 26. * k);
                c.text(x, mid, &txt, label, if focus { CYAN } else { INK });
                if *active {
                    c.disc(right - 7. * k, mid, 5. * k, CYAN);
                }
                continue;
            }
            let line = rows[i];
            let Line::Row {
                label: name,
                value,
                values,
                control,
                dim,
                pending,
            } = &v.lines[line]
            else {
                continue;
            };
            let color = if *dim { (155, 147, 169) } else { SOFT };
            let room = match control {
                Control::Switch(on) => {
                    track(&mut c, right, mid, k * 1.25, *on);
                    inner - 85. * k
                }
                _ => {
                    let arrows = !*dim && values.len() > 1;
                    let pad = if arrows { 28. * k } else { 0. };
                    let value = value.split(" · ").next().unwrap_or(value);
                    let txt = c.fitted(value, label, inner * 0.51 - 2. * pad);
                    let tw = c.width(&txt, label);
                    c.text_right(right - pad, mid, &txt, label, color);
                    if arrows {
                        arrow(&mut c, right - 6. * k, mid, k, true, color);
                        arrow(&mut c, right - tw - 50. * k, mid, k, false, color);
                    }
                    inner - 2. * pad - tw - 18. * k
                }
            };
            let caption = c.fitted(name, label, room);
            c.text(x, y + row_h * 0.37, &caption, label, INK);
            let (sub, shade) = match v.timings.get(line).copied().flatten() {
                _ if *pending => ("Restart required", GOLD),
                None if *dim => ("Set at launch", SOFT),
                _ if *dim => ("Inactive", SOFT),
                Some(When::Start(_)) => ("Restart", SOFT),
                Some(When::Reset) => ("Resets frame", (108, 184, 255)),
                Some(When::Now) => ("Live", (61, 220, 151)),
                None if values.len() <= 1 => ("Action", CYAN),
                _ => ("Choice", SOFT),
            };
            let cy = y + row_h * 0.71;
            c.disc(x + 5. * k, cy, 3.65 * k, shade);
            c.text(x + 16. * k, cy, sub, small, shade);
        }
        if total > count {
            let step = (row_h * count as f32) / total as f32;
            rounded(
                &mut c,
                w - 12. * k,
                top + step * first_row as f32,
                3. * k,
                step * count as f32,
                1.5 * k,
                (81, 72, 96),
            );
        }
        box_fill(
            &mut c,
            outer,
            help_y,
            span,
            help_h,
            17. * k,
            (64, 57, 77),
            (15, 12, 23),
            k,
        );
        let btn = ["Export Preset", "Bug Bundle (Ctrl+F12)", "Exit Game"];
        let descriptions = [
            "Save your current settings to a preset you can import later.",
            "Save a local ZIP of logs and settings. Review it before sharing.",
            "Close the game. Save your progress first. A second press confirms.",
        ];
        let head = v.footer.map_or(v.help_title.as_str(), |i| btn[i]);
        let detail = v
            .foot_note
            .as_deref()
            .unwrap_or_else(|| v.footer.map_or(v.help_text.as_str(), |i| descriptions[i]));
        let ht = font(21., true);
        let txt = c.fitted(head, ht, inner - 8. * k);
        c.text(
            x + 4. * k,
            help_y + 27. * k,
            &txt,
            ht,
            if v.foot_note.is_some() { GOLD } else { INK },
        );
        let pitch = 27. * k * fit.min(1.1);
        let lines = c.wrap(detail, body, inner - 8. * k);
        let n = ((help_h - 48. * k) / pitch).floor() as usize;
        for (i, s) in lines.iter().take(n).enumerate() {
            let text = if i + 1 == n && lines.len() > n {
                lines[i..].join(" ")
            } else {
                s.clone()
            };
            let text = c.fitted(&text, body, inner - 8. * k);
            c.text(
                x + 4. * k,
                help_y + 44. * k + pitch * (i as f32 + 0.5),
                &text,
                body,
                SOFT,
            );
        }
        if warn > 0. {
            let y = actions - warn;
            box_fill(
                &mut c,
                outer,
                y,
                span,
                94. * k,
                17. * k,
                (218, 167, 70),
                (86, 61, 24),
                k,
            );
            let (cx, cy) = (x + 22. * k, y + 36. * k);
            c.ring(cx, cy, 14. * k, 3. * k, GOLD);
            c.rect(
                cx,
                cy - 18. * k,
                cx + 18. * k,
                cy - 6. * k,
                (86, 61, 24),
                1.,
                true,
            );
            arrow(&mut c, cx + 13. * k, cy - 7. * k, k * 0.8, true, GOLD);
            let msg = if v.restarts == 1 {
                "1 setting needs a game restart to apply".into()
            } else {
                format!("{} settings need a game restart to apply", v.restarts)
            };
            c.text(x + 54. * k, y + 32. * k, &msg, font(20., true), INK);
            c.text(x + 54. * k, y + 64. * k, "Keep playing or", ui, SOFT);
            let xx = x + 54. * k + c.width("Keep playing or ", ui);
            c.text(xx, y + 64. * k, "restart from System", ui, CYAN);
        }
        let bw = (span - 32. * k) / 3.;
        for (i, word) in btn.iter().enumerate() {
            let bx = outer + i as f32 * (bw + 16. * k);
            let selected = v.footer == Some(i);
            box_fill(
                &mut c,
                bx,
                actions,
                bw,
                42. * k,
                21. * k,
                if selected { PINK } else { (97, 84, 116) },
                if selected { HOVER } else { BASE },
                k,
            );
            let mut f = font(19., true);
            while c.width(word, f) > bw - 12. * k && f.1 > 7 {
                f.1 -= 1;
            }
            center(&mut c, bx + bw / 2., actions + 21. * k, word, f, INK);
        }
    }
    c.rect(x, h - 66. * k, right, h - 65. * k, HAIR, 1., true);
    let keys = if v.pad {
        ["A", "B", "L3", "LB/RB"]
    } else {
        ["Enter", "Esc", "M", "Tab"]
    };
    let labels = if v.ask_reset {
        ["Reset", "Cancel", "", ""]
    } else if modal {
        ["Select", "Back", "", ""]
    } else {
        ["Change", "Close", "Simple / Advanced", "Tabs"]
    };
    let cy = h - 27. * k;
    let mut foot = ui;
    let keyfont = font(16., true);
    let n = if modal { 2 } else { 4 };
    let gap = 10. * k;
    let step = loop {
        let mut used = 0.;
        for i in 0..n {
            used +=
                (c.width(keys[i], keyfont) + 16. * k).max(31. * k) + gap + c.width(labels[i], foot);
        }
        if used + 24. * k <= span || foot.1 <= 7 {
            break (span - used) / (n - 1) as f32;
        }
        foot.1 -= 1;
    };
    let mut bx = x;
    for i in 0..n {
        let kw = (c.width(keys[i], keyfont) + 16. * k).max(31. * k);
        box_fill(
            &mut c,
            bx,
            cy - 16. * k,
            kw,
            32. * k,
            7. * k,
            (135, 121, 154),
            HOVER,
            k,
        );
        center(&mut c, bx + kw * 0.5, cy, keys[i], keyfont, INK);
        bx += kw + gap;
        c.text(bx, cy, labels[i], foot, SOFT);
        bx += c.width(labels[i], foot) + step;
    }
    // GDI uses alpha 0 for opaque glyphs. Apply the sheet mask after that conversion.
    let mut pixels = c.finish();
    let radius = 28. * k;
    for y in 0..radius.ceil() as u32 {
        for x in 0..radius.ceil() as u32 {
            let d = (radius - x as f32 - 0.5).hypot(radius - y as f32 - 0.5);
            let edge = (radius + 0.5 - d).clamp(0., 1.);
            for j in [y, ph - 1 - y] {
                for i in [x, pw - 1 - x] {
                    let p = &mut pixels[(j * pw + i) as usize];
                    p[3] = (f32::from(p[3]) * edge).round() as u8;
                }
            }
        }
    }
    Some((pw, ph, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_keeps_the_scene_visible() {
        for (w, h) in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            let (pw, ph) = dimensions(w, h).unwrap();
            assert!(pw <= w * 2 / 5 && ph < h && pw * ph < w * h / 3);
        }
        assert_eq!(dimensions(0, 0), None);
        for n in 1..60 {
            for i in 0..n {
                let start = first(n, i, 8);
                assert!(start <= i && i < start + 8);
            }
        }
    }
}
