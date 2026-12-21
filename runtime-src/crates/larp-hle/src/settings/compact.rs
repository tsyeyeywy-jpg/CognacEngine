//! City settings sheet, after LarpMoreBetter 0.8.0 larp-ingame-ui/paint.rs
//! and larp-ui/theme.rs (GPL-3.0-or-later). Use City's actual view and input.
//! Rasterize only the foreground sheet. The game remains visible behind it.
use super::*;

const INK: Rgb = (247, 242, 238);
const SOFT: Rgb = (189, 180, 200);
const HAIR: Rgb = (46, 40, 64);
const BASE: Rgb = (13, 11, 20);
const RAISED: Rgb = (21, 18, 31);
const HOVER: Rgb = (38, 33, 54);
const CYAN: Rgb = (79, 227, 240);
const RING: Rgb = (94, 234, 244);
const GOLD: Rgb = (255, 186, 105);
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
fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|first| format!("{}{}", first, chars.as_str().to_lowercase()))
        .unwrap_or_default()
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

pub(super) fn sidebar(v: &View, width: u32, height: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let (pw, ph) = dimensions(width, height)?;
    let mut c = Canvas::new(pw, ph, v.chinese)?;
    let (w, h) = (pw as f32, ph as f32);
    let k = (h / 1032.).min(w / 560.).clamp(0.54, 3.);
    let fit = v.text.min(1.4);
    let ru = larp_core::i18n::language().starts_with("ru");
    let (x, right) = (40. * k, w - 40. * k);
    let inner = right - x;
    let font = |size: f32, weight| ("Segoe UI", (size * k).round().max(10.) as u32, weight);
    let small = font(13. * fit.min(1.16), 600);
    let label = font(17. * fit, 600);
    let caption = font(15. * fit.min(1.18), 500);
    let title = font(29. * fit.min(1.12), 650);
    let alpha = (255. * (1. - f32::from(v.see) / 100.)).round() as u8;
    for px in c.px().chunks_exact_mut(4) {
        px.copy_from_slice(&[11, 6, 7, alpha]);
    }
    let header = if ru {
        "COGNAC   /   НАСТРОЙКИ"
    } else {
        "COGNAC   /   SETTINGS"
    };
    c.text(x, 30. * k, header, small, CYAN);
    let (group, modes) = if ru {
        ("Графика", ["Базовые", "Все"])
    } else {
        ("Graphics", ["Simple", "Advanced"])
    };
    let heading = if v.ask_reset {
        v.words.reset_title.clone()
    } else if v.choosing.is_some() {
        v.help_title.clone()
    } else if v.tab == 0 {
        group.to_owned()
    } else {
        sentence(&v.tabs[v.tab])
    };
    let modal = v.choosing.is_some() || v.ask_reset;
    let seg = 104. * k;
    let text = c.fitted(
        &heading,
        title,
        if modal {
            inner
        } else {
            inner - seg * 2. - 18. * k
        },
    );
    c.text(x, 61. * k, &text, title, INK);
    if !modal {
        let left = right - seg * 2.;
        c.capsule(left, 35. * k, seg * 2., 38. * k, HAIR);
        c.capsule(left + k, 36. * k, seg * 2. - 2. * k, 36. * k, BASE);
        let active = usize::from(!v.simple);
        c.capsule(
            left + active as f32 * seg + 3. * k,
            38. * k,
            seg - 6. * k,
            32. * k,
            HOVER,
        );
        for (i, s) in modes.iter().enumerate() {
            let txt = c.fitted(s, caption, seg - 9. * k);
            center(
                &mut c,
                left + seg * (i as f32 + 0.5),
                54. * k,
                &txt,
                caption,
                if i == active { INK } else { SOFT },
            );
        }
    }
    let tabs = if v.pad { "LB / RB" } else { "Q / E" };
    let mode_key = if v.pad { "L3" } else { "G" };
    let switch = if ru { "режим" } else { "mode" };
    let tab_hint = if ru { "вкладки" } else { "tabs" };
    let res = format!("{width} × {height}");
    c.text(x, 89. * k, &res, caption, SOFT);
    let res_width = c.width(&res, caption);
    let info = if modal {
        v.words.options.clone()
    } else {
        format!("{mode_key}  {switch}     ·     {tabs}  {tab_hint}")
    };
    let info = c.fitted(&info, small, inner - res_width - 14. * k);
    c.text_right(right, 89. * k, &info, small, SOFT);

    let (total, pos) = match v.choosing {
        Some(i) => (v.options.len(), i),
        None => (v.lines.len(), v.picked),
    };
    let visible = v.tabs.len().min(if fit > 1.12 || w < 415. { 3 } else { 4 });
    let start = first(v.tabs.len(), v.tab, visible);
    let bar_y = 108. * k;
    c.capsule(x, bar_y, inner, 42. * k, BASE);
    let mut widths: Vec<_> = v
        .tabs
        .iter()
        .skip(start)
        .take(visible)
        .map(|s| {
            let t = sentence(s);
            let size = c.width(&t, caption) + 28. * k;
            (t, size)
        })
        .collect();
    let sum: f32 = widths.iter().map(|(_, a)| *a).sum();
    let mut edge = x;
    for (i, (s, size)) in widths.iter_mut().enumerate() {
        let sw = if sum > inner {
            *size * inner / sum
        } else {
            *size + (inner - sum) / visible as f32
        };
        let current = i + start == v.tab;
        let cx = edge + sw * 0.5;
        if current {
            rounded(
                &mut c,
                edge + 3. * k,
                bar_y + 3. * k,
                sw - 6. * k,
                36. * k,
                18. * k,
                HOVER,
            );
            c.gradient(
                cx - 16. * k,
                bar_y + 35. * k,
                cx + 16. * k,
                bar_y + 38. * k,
                SUN,
                PINK,
            );
        }
        let t = c.fitted(s, caption, sw - 12. * k);
        center(
            &mut c,
            cx,
            bar_y + 20. * k,
            &t,
            caption,
            if current { INK } else { SOFT },
        );
        edge += sw;
    }

    let top = 168. * k;
    let row_h = 64. * k * fit;
    let foot = h - 64. * k;
    let help_h = (119. * k * fit).min(h * 0.22);
    let bottom = foot - help_h - 22. * k;
    let count = (((bottom - top) / row_h).floor() as usize).max(1);
    let start = first(total, pos, count);
    if v.ask_reset {
        let lines = c.wrap(&v.words.reset_text, label, inner);
        for (i, s) in lines.iter().take(count * 2).enumerate() {
            c.text(x, top + row_h * (0.5 + i as f32 * 0.5), s, label, INK);
        }
    } else {
        for i in start..total.min(start + count) {
            let y = top + (i - start) as f32 * row_h;
            let mid = y + row_h * 0.445;
            let focus = i == pos;
            if focus {
                rounded(
                    &mut c,
                    x - 16. * k,
                    y,
                    inner + 32. * k,
                    row_h - 6. * k,
                    14. * k,
                    RING,
                );
                rounded(
                    &mut c,
                    x - 14. * k,
                    y + 2. * k,
                    inner + 28. * k,
                    row_h - 10. * k,
                    12. * k,
                    (19, 37, 47),
                );
            } else if i + 1 < total && i + 1 != pos {
                c.rect(
                    x,
                    y + row_h - 4. * k,
                    right,
                    y + row_h - 3. * k,
                    HAIR,
                    0.65,
                    false,
                );
            }
            if v.choosing.is_some() {
                let (s, current) = &v.options[i];
                let txt = c.fitted(s, label, inner - 32. * k);
                c.text(x, mid, &txt, label, if focus { CYAN } else { INK });
                if *current {
                    c.disc(right - 6. * k, mid, 5. * k, CYAN);
                }
                continue;
            }
            match &v.lines[i] {
                Line::Heading(s) => {
                    let txt = c.fitted(s, small, inner);
                    c.text(x, mid, &txt, small, CYAN);
                }
                Line::Row {
                    label: name,
                    value,
                    values,
                    control,
                    dim,
                    pending,
                } => {
                    let color = if *dim {
                        (158, 147, 173)
                    } else if focus {
                        INK
                    } else {
                        SOFT
                    };
                    let room = match control {
                        Control::Switch(on) => {
                            track(&mut c, right, mid, k, *on);
                            inner - 68. * k
                        }
                        _ => {
                            let arrows = !*dim && values.len() > 1;
                            let apart = if arrows { 23. * k } else { 0. };
                            let txt = c.fitted(value, label, inner * 0.5 - apart * 2.);
                            let tw = c.width(&txt, label);
                            c.text_right(right - apart, mid, &txt, label, color);
                            if arrows {
                                c.chevron(right - 5. * k, mid, 13. * k, true, color);
                                c.chevron(right - tw - 41. * k, mid, 13. * k, false, color);
                            }
                            inner - tw - 2. * apart - 18. * k
                        }
                    };
                    let name = c.fitted(name, label, room);
                    c.text(
                        x,
                        y + row_h * 0.30,
                        &name,
                        label,
                        if *dim { SOFT } else { INK },
                    );
                    let timing = v.timings.get(i).copied().flatten();
                    let (sub, shade) = match timing {
                        _ if *pending => (
                            if ru {
                                "Нужен перезапуск"
                            } else {
                                "Restart required"
                            },
                            GOLD,
                        ),
                        None if *dim => (
                            if ru {
                                "Задано при запуске"
                            } else {
                                "Launch setting"
                            },
                            SOFT,
                        ),
                        _ if *dim => (if ru { "Неактивно" } else { "Inactive" }, SOFT),
                        Some(When::Start(_)) => (
                            if ru {
                                "При запуске"
                            } else {
                                "Restart"
                            },
                            SOFT,
                        ),
                        Some(When::Reset) => (
                            if ru {
                                "На следующем кадре"
                            } else {
                                "Frame reset"
                            },
                            (108, 184, 255),
                        ),
                        Some(When::Now) => (if ru { "Сразу" } else { "Live" }, (61, 220, 151)),
                        None if values.len() <= 1 => (if ru { "Действие" } else { "Action" }, CYAN),
                        _ => (if ru { "Выбор" } else { "Choice" }, SOFT),
                    };
                    let cy = y + row_h * 0.665;
                    c.disc(x + 4. * k, cy, 3. * k, shade);
                    let txt = c.fitted(sub, small, room - 14. * k);
                    c.text(x + 14. * k, cy, &txt, small, shade);
                }
            }
        }
        if total > count {
            let step = (row_h * count as f32 - 5. * k) / total as f32;
            c.rect(
                w - 13. * k,
                top,
                w - 10. * k,
                top + step * total as f32,
                HAIR,
                1.,
                true,
            );
            c.rect(
                w - 13. * k,
                top + step * start as f32,
                w - 10. * k,
                top + step * (start + count) as f32,
                SOFT,
                1.,
                true,
            );
        }
        let cy = foot - help_h - 9. * k;
        rounded(
            &mut c,
            x - 12. * k,
            cy,
            inner + 24. * k,
            help_h,
            15. * k,
            RAISED,
        );
        let note = v
            .foot_note
            .as_deref()
            .or_else(|| v.notes.first().map(String::as_str));
        let title_text = c.fitted(&v.help_title, small, inner - 16. * k);
        c.text(
            x + 8. * k,
            cy + 22. * k,
            &title_text,
            small,
            if note.is_some() { GOLD } else { CYAN },
        );
        let detail = match note {
            Some(s) if !v.help_text.contains(s) => format!("{s}  {}", v.help_text),
            _ => v.help_text.clone(),
        }
        .replace('\t', " ");
        let pitch = (22. * k * fit).max(12.);
        let n = ((help_h - 34. * k) / pitch).floor() as usize;
        let lines = c.wrap(&detail, caption, inner - 16. * k);
        for (i, s) in lines.iter().take(n).enumerate() {
            let txt = if i + 1 == n && lines.len() > n {
                lines[i..].join(" ")
            } else {
                s.clone()
            };
            let txt = c.fitted(&txt, caption, inner - 16. * k);
            c.text(
                x + 8. * k,
                cy + 35. * k + (0.5 + i as f32) * pitch,
                &txt,
                caption,
                SOFT,
            );
        }
    }
    c.rect(x - 12. * k, foot, right + 12. * k, foot + k, HAIR, 1., true);
    let (ok, back) = if v.pad { ("A", "B") } else { ("Enter", "Esc") };
    let (a, b) = if v.ask_reset {
        (&v.words.yes, &v.words.no)
    } else {
        (&v.words.buttons[3].0, &v.words.buttons[4].0)
    };
    let mut fx = right;
    let cy = foot + 31. * k;
    for (key, s) in [(back, b), (ok, a)] {
        let txt = c.fitted(&sentence(s), caption, inner * 0.28);
        c.text_right(fx, cy, &txt, caption, INK);
        fx -= c.width(&txt, caption) + 8. * k;
        let kw = (c.width(key, small) + 18. * k).max(28. * k);
        rounded(&mut c, fx - kw, cy - 13. * k, kw, 26. * k, 7. * k, HOVER);
        center(&mut c, fx - kw * 0.5, cy, key, small, INK);
        fx -= kw + 20. * k;
    }
    if !v.ask_reset {
        let counter = format!("{}  /  {}", v.tab + 1, v.tabs.len());
        if c.width(&counter, caption) <= fx - x {
            c.text(x, cy, &counter, caption, SOFT);
        }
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
