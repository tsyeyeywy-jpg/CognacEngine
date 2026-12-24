//! City settings sheet, after LarpMoreBetter 0.8.0 larp-ingame-ui/paint.rs
//! and larp-ui/theme.rs (GPL-3.0-or-later). Use City's actual view and input.
//! Rasterize only the foreground sheet. The game remains visible behind it.
use super::*;

const INK: Rgb = (255, 249, 237);
const SOFT: Rgb = (212, 209, 199);
const AMBER: Rgb = (255, 155, 46);
const BASE: Rgb = (24, 24, 26);
const HOVER: Rgb = (71, 61, 49);
const SUN: Rgb = (255, 178, 46);
const PINK: Rgb = (247, 126, 24);
const EDGE: Rgb = (117, 108, 94);

pub(super) fn dimensions(w: u32, h: u32) -> Option<(u32, u32)> {
    if w < 600 || h < 360 {
        return None;
    }
    let pw = (w - w / 28).min(h * 19 / 10);
    Some((pw, h - h / 20))
}

fn first(total: usize, cursor: usize, visible: usize) -> usize {
    cursor
        .saturating_sub(visible.saturating_sub(3))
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

fn icon(c: &mut Canvas, x: f32, y: f32, k: f32, id: usize, color: Rgb) {
    let stroke = 2.3 * k;
    let mut line = |x0: f32, y0: f32, x1: f32, y1: f32| {
        c.line(
            (x + x0 * k, y + y0 * k),
            (x + x1 * k, y + y1 * k),
            stroke,
            color,
        )
    };
    match id {
        6 => {
            line(-10., 0., 10., 0.);
            line(0., -10., 0., 10.);
            line(-6., -6., 6., 6.);
            line(-6., 6., 6., -6.);
            c.disc(x, y, 5. * k, color);
        }
        0 => {
            line(-10., 6., -2., -2.);
            line(-2., -2., 2., 2.);
            line(2., 2., 9., -5.);
            c.outline(
                x - 11. * k,
                y - 9. * k,
                x + 11. * k,
                y + 9. * k,
                stroke,
                color,
                1.,
            );
            c.disc(x - 5. * k, y - 4. * k, 2. * k, color);
        }
        1 => {
            line(0., 6., 0., 10.);
            line(-6., 10., 6., 10.);
            c.outline(
                x - 12. * k,
                y - 10. * k,
                x + 12. * k,
                y + 6. * k,
                stroke,
                color,
                1.,
            );
        }
        2 => {
            line(-12., 7., -9., -6.);
            line(-9., -6., 9., -6.);
            line(9., -6., 12., 7.);
            line(-12., 7., -5., 4.);
            line(-5., 4., 5., 4.);
            line(5., 4., 12., 7.);
            line(-7., -1., -3., -1.);
            line(-5., -3., -5., 1.);
            c.disc(x + 5. * k, y - k, 1.8 * k, color);
        }
        3 => {
            line(-10., 7., 10., 7.);
            line(-7., 2., -7., -3.);
            line(0., 2., 0., -9.);
            line(7., 2., 7., -6.);
        }
        4 => {
            for (i, a) in [-4., 5., -1.].into_iter().enumerate() {
                let y = y + (i as f32 - 1.) * 8. * k;
                c.line((x - 10. * k, y), (x + 10. * k, y), stroke, color);
                c.disc(x + a * k, y, 3.5 * k, color);
            }
        }
        _ => {
            c.ring(x, y, 9. * k, stroke, color);
            c.ring(x, y, 3. * k, stroke, color);
            for i in 0..8 {
                let (a, b) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                c.line(
                    (x + 9. * k * a, y + 9. * k * b),
                    (x + 11. * k * a, y + 11. * k * b),
                    stroke * 1.5,
                    color,
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Click {
    Tab(usize),
    Row(usize, u32),
    Segment(usize, usize),
    Option(usize),
    Footer(usize),
    Key(u32),
    Search,
    Close,
}

#[derive(Default)]
struct Pointer {
    regions: Regions,
    pending: Option<Click>,
    /// One more each time the menu changes or closes: a picture painted for what it was before
    /// (painting has a thread of its own) no longer says where a click goes.
    turn: u64,
}

static POINTER: std::sync::Mutex<Pointer> = std::sync::Mutex::new(Pointer {
    regions: Vec::new(),
    pending: None,
    turn: 0,
});

pub(super) fn clear_pointer() {
    let mut p = POINTER.lock().unwrap_or_else(|e| e.into_inner());
    *p = Pointer { turn: p.turn + 1, ..Pointer::default() };
}

/// Clicks go by `regions` from here on, if the menu is still at `turn`.
fn take_clicks(turn: u64, regions: Regions) {
    let mut p = POINTER.lock().unwrap_or_else(|e| e.into_inner());
    if p.turn == turn {
        p.regions = regions;
    }
}

/// Held by the tests that click: there is one menu.
#[cfg(test)]
pub(super) static CLICKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What [`clear_pointer`] counts, for [`sidebar_of`].
pub(super) fn turn() -> u64 {
    POINTER.lock().unwrap_or_else(|e| e.into_inner()).turn
}

// The window thread never calls the settings manager or the game's API.
pub(crate) fn pointer(x: f32, y: f32, wheel: i16, back: bool) -> bool {
    let mut p = POINTER.lock().unwrap_or_else(|e| e.into_inner());
    if p.regions.is_empty() {
        return false;
    }
    let action = if back {
        Some(Click::Key(BACK))
    } else if wheel != 0 {
        Some(Click::Key(if wheel > 0 { UP } else { DOWN }))
    } else {
        p.regions
            .iter()
            .rev()
            .find(|([l, t, r, b], _)| x >= *l && x < *r && y >= *t && y < *b)
            .map(|&(_, action)| action)
    };
    if p.pending.is_none() {
        p.pending = action;
    }
    true
}

pub(in crate::settings) fn poll_pointer(s: &mut State) -> bool {
    let Some(action) = POINTER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending
        .take()
    else {
        return false;
    };
    if wide() || menu::classic(s) {
        return false;
    }
    let place = &mut s.menu.look;
    if place.query.is_some() {
        match action {
            Click::Key(UP | DOWN) => {
                let n = place.matches.len();
                if n > 0 {
                    place.hit = (place.hit + if action == Click::Key(UP) { n - 1 } else { 1 }) % n;
                    let (tab, row) = place.matches[place.hit];
                    place.tab = tab;
                    if place.row.len() <= tab {
                        place.row.resize(tab + 1, 0);
                    }
                    place.row[tab] = row;
                }
                return true;
            }
            Click::Search => return true,
            _ => {
                place.query = None;
                place.matches.clear();
            }
        }
        if matches!(action, Click::Key(CONFIRM | BACK)) {
            return true;
        }
    }
    place.pad = false;
    let tab = place.tab;
    if place.row.len() <= tab {
        place.row.resize(tab + 1, 0);
    }
    match action {
        Click::Key(key) => handle(s, key),
        Click::Close => menu::close(s),
        Click::Search => {
            place.query = Some(String::new());
            place.matches.clear();
            place.hit = 0;
            place.footer = None;
            s.menu.note = None;
        }
        Click::Tab(i) => {
            place.tab = i;
            place.footer = None;
            place.exit_confirm = None;
            s.menu.note = None;
        }
        Click::Option(i) => {
            place.choosing = Some(i);
            handle(s, CONFIRM);
        }
        Click::Footer(i) => {
            place.footer = Some(i);
            handle(s, CONFIRM);
        }
        Click::Row(i, key) => {
            if place.row[tab] != i {
                s.menu.note = None;
            }
            place.footer = None;
            place.exit_confirm = None;
            place.row[tab] = i;
            if key != 0 {
                handle(s, key);
            }
        }
        Click::Segment(i, j) => {
            place.footer = None;
            place.row[tab] = i;
            let pages = tabs(s);
            if let Some(item) = pages.get(tab).and_then(|page| rows(page).get(i).copied())
                && values_of(s, &item).is_some_and(|(n, _)| j < n)
            {
                set_to(s, item, j);
            }
        }
    }
    true
}

#[cfg(test)]
pub(super) fn sidebar(v: &View, width: u32, height: u32) -> Option<Painted> {
    let (picture, regions) = drawn(v, width, height)?;
    take_clicks(turn(), regions);
    Some(picture)
}

/// The menu as `v` has it, painted for an output of this size; clicks go by it if the menu is still at `turn`.
pub(super) fn sidebar_of(turn: u64, v: &View, width: u32, height: u32) -> Option<Painted> {
    let (picture, regions) = drawn(v, width, height)?;
    take_clicks(turn, regions);
    Some(picture)
}

/// Width, height and RGBA pixels.
type Painted = (u32, u32, Vec<[u8; 4]>);
/// Where a click does what.
type Regions = Vec<([f32; 4], Click)>;

fn drawn(v: &View, width: u32, height: u32) -> Option<(Painted, Regions)> {
    let (pw, ph) = dimensions(width, height)?;
    let mut c = Canvas::new(pw, ph, v.chinese)?;
    let (w, h) = (pw as f32, ph as f32);
    let k = (w / 1670.).min(h / 960.);
    let fit = v.text.clamp(1., 1.4);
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
    let mut map = Pointer::default();
    let mut hit = |a: f32, b: f32, right: f32, bottom: f32, click: Click| {
        let u = |n: f32| (n + ((width - pw) / 2) as f32) / width as f32;
        let v = |n: f32| (n + ((height - ph) / 2) as f32) / height as f32;
        map.regions.push(([u(a), v(b), u(right), v(bottom)], click));
    };
    let browsing = !v.ask_reset && v.choosing.is_none();
    let ru = russian();
    let tr = |a: &'static str, b: &'static str| if ru { a } else { b };
    let title = font(36., true);
    let label = font(20. * fit, true);
    let body = font(19. * fit.min(1.25), false);
    let small = font(16. * fit.min(1.15), true);
    let nav = 300. * k;
    let x = nav + 42. * k;
    let help = w - 369. * k;
    let end = help - 40. * k;
    let hx = help + 28. * k;
    let hw = w - hx - 30. * k;
    let alpha = (255. * (1. - f32::from(v.see) / 100.))
        .round()
        .clamp(1., 255.) as u8;
    for (y, row) in c.px().chunks_exact_mut(pw as usize * 4).enumerate() {
        let t = y as f32 / h;
        let (r, g, b) = mix_rgb((47, 46, 43), (31, 29, 28), t);
        let (left, main) = row.split_at_mut(nav.round() as usize * 4);
        for p in left.chunks_exact_mut(4) {
            p.copy_from_slice(&[34, 31, 29, alpha.saturating_add(22)]);
        }
        for p in main.chunks_exact_mut(4) {
            p.copy_from_slice(&[b, g, r, alpha]);
        }
    }
    // Broken ring and the amber drop form the Cognac monogram.
    let (mx, my) = (48. * k, 52. * k);
    for i in 0..28 {
        let point = |j: usize| {
            let (a, b) = (0.72 + j as f32 * 0.17).sin_cos();
            (mx + 16. * k * b, my + 16. * k * a)
        };
        c.line(point(i), point(i + 1), 8. * k, AMBER);
    }
    c.disc(mx + 9. * k, my, 5. * k, INK);
    c.text(83. * k, my, "COGNAC", font(30., true), INK);
    let nav_font = font(20. * fit.min(1.13), true);
    for (i, word) in v.tabs.iter().enumerate() {
        let slot = if v.tabs.len() == 7 { (i + 1) % 7 } else { i };
        let cy = (130. + slot as f32 * 63.) * k;
        if browsing {
            hit(0., cy - 30. * k, nav, cy + 30. * k, Click::Tab(i));
        }
        let active = i == v.tab;
        if active {
            rounded(
                &mut c,
                14. * k,
                cy - 27. * k,
                nav - 28. * k,
                54. * k,
                12. * k,
                (65, 55, 43),
            );
            rounded(
                &mut c,
                14. * k,
                cy - 16. * k,
                5. * k,
                32. * k,
                2.5 * k,
                AMBER,
            );
        }
        icon(&mut c, 49. * k, cy, k, i, if active { AMBER } else { SOFT });
        let text = c.fitted(word, nav_font, nav - 98. * k);
        c.text(
            78. * k,
            cy,
            &text,
            nav_font,
            if active { INK } else { SOFT },
        );
    }
    let btn = [
        tr("Экспорт профиля", "Export preset"),
        tr("Сохранить журнал", "Save logs"),
        tr("Выйти из игры", "Exit game"),
    ];
    for (i, name) in btn.iter().enumerate() {
        let cy = h - (162. - i as f32 * 53.) * k;
        if browsing {
            hit(0., cy - 23. * k, nav, cy + 23. * k, Click::Footer(i));
        }
        if v.footer == Some(i) {
            rounded(
                &mut c,
                14. * k,
                cy - 22. * k,
                nav - 28. * k,
                44. * k,
                10. * k,
                HOVER,
            );
        }
        c.chevron(
            47. * k,
            cy,
            13. * k,
            true,
            if v.footer == Some(i) { AMBER } else { SOFT },
        );
        c.text(
            73. * k,
            cy,
            name,
            font(18., true),
            if v.footer == Some(i) { AMBER } else { INK },
        );
    }
    c.text(
        34. * k,
        h - 229. * k,
        if v.simple {
            tr("ОСНОВНЫЕ", "BASIC")
        } else {
            tr("ВСЕ ПАРАМЕТРЫ", "ADVANCED")
        },
        small,
        AMBER,
    );
    c.rect(
        30. * k,
        h - 203. * k,
        nav - 30. * k,
        h - 202. * k,
        EDGE,
        0.6,
        false,
    );
    let heading = if v.ask_reset {
        &v.words.reset_title
    } else if v.choosing.is_some() {
        &v.help_title
    } else {
        &v.tabs[v.tab]
    };
    let heading = c.fitted(heading, title, end - x - 350. * k);
    c.text(x, 52. * k, &heading, title, INK);
    let output = if let Some(scale) = v.render_scale {
        let side = |n: u32| ((n as f64 * scale / 16.).round() as u32) * 16;
        format!("{} × {}  →  {width} × {height}", side(width), side(height))
    } else {
        format!("{width} × {height}")
    };
    c.text_right(end, 52. * k, &output, font(18., true), SOFT);
    let mut search = tr("Поиск", "Search").to_owned();
    let mut hint = "Ctrl+F".to_owned();
    if let Some((q, hit, total)) = &v.search {
        search = if ru
            && *total != 0
            && ![
                "dlss", "fsr", "fps", "hdr", "rt", "taa", "reflex", "msaa", "vrs",
            ]
            .contains(&q.as_str())
        {
            russian_keys(q)
        } else {
            q.clone()
        };
        search.push('|');
        hint = if *total == 0 {
            "0".into()
        } else {
            format!("{}/{total}", hit + 1)
        };
    }
    if browsing {
        hit(help, 24. * k, w - 82. * k, 78. * k, Click::Search);
    }
    hit(w - 73. * k, 28. * k, w - 25. * k, 76. * k, Click::Close);
    rounded(&mut c, w - 73. * k, 28. * k, 48. * k, 48. * k, 9. * k, BASE);
    for d in [-1., 1.] {
        c.line(
            (w - 49. * k - 7. * k * d, 45. * k),
            (w - 49. * k + 7. * k * d, 59. * k),
            3. * k,
            INK,
        );
    }
    box_fill(
        &mut c,
        help,
        28. * k,
        w - help - 84. * k,
        48. * k,
        10. * k,
        if v.search.is_some() { AMBER } else { EDGE },
        BASE,
        k,
    );
    c.ring(help + 25. * k, 50. * k, 7. * k, 2.6 * k, INK);
    c.line(
        (help + 30. * k, 55. * k),
        (help + 36. * k, 61. * k),
        2.6 * k,
        INK,
    );
    let search = c.fitted(&search, body, 143. * k);
    c.text(help + 50. * k, 52. * k, &search, body, INK);
    c.text_right(w - 98. * k, 52. * k, &hint, small, SOFT);
    let top = 105. * k;
    let bottom = h - 88. * k;
    let row = 60. * k * fit;
    let n = ((bottom - top) / row).floor() as usize;
    let pending = v
        .lines
        .get(v.picked)
        .is_some_and(|l| matches!(l, Line::Row { pending: true, .. }));
    let mut status = match v.timings.get(v.picked).copied().flatten() {
        Some(When::Now) => (
            tr("Применяется сразу", "Applies immediately"),
            (138, 226, 159),
        ),
        Some(When::Reset) => (tr("Перезапуск рендера", "Renderer reset"), AMBER),
        Some(When::Start(_)) => (tr("После перезапуска", "After restart"), AMBER),
        None if matches!(v.lines.get(v.picked), Some(Line::Row { dim: true, .. })) => {
            (tr("Задано при запуске", "Set at launch"), SOFT)
        }
        None => (tr("Действие", "Action"), SOFT),
    };
    if pending {
        status = (tr("Нужен перезапуск", "Restart required"), AMBER);
    }
    if v.ask_reset {
        for (i, line) in c
            .wrap(&v.words.reset_text, label, end - x)
            .iter()
            .take(8)
            .enumerate()
        {
            c.text(x, top + row * (i as f32 + 0.5), line, label, INK);
        }
    } else {
        let (total, pos) = v
            .choosing
            .map_or((v.lines.len(), v.picked), |i| (v.options.len(), i));
        let start = first(total, pos, n);
        let mut ordinal = v
            .lines
            .iter()
            .take(start)
            .filter(|l| matches!(l, Line::Row { .. }))
            .count();
        for i in start..total.min(start + n) {
            let cy = top + (i - start) as f32 * row + row * 0.5;
            let focus = i == pos && v.footer.is_none();
            if focus {
                box_fill(
                    &mut c,
                    x - 20. * k,
                    cy - row * 0.46,
                    end - x + 38. * k,
                    row * 0.92,
                    13. * k,
                    (194, 149, 91),
                    (99, 77, 53),
                    k,
                );
                rounded(
                    &mut c,
                    x - 21. * k,
                    cy - 16. * k,
                    6. * k,
                    32. * k,
                    3. * k,
                    AMBER,
                );
            }
            if v.choosing.is_some() {
                hit(
                    x - 18. * k,
                    cy - row / 2.,
                    end,
                    cy + row / 2.,
                    Click::Option(i),
                );
                let (word, active) = &v.options[i];
                let text = c.fitted(word, label, end - x - 28. * k);
                c.text(x, cy, &text, label, INK);
                if *active {
                    c.disc(end - 12. * k, cy, 6. * k, AMBER);
                }
                continue;
            }
            match &v.lines[i] {
                Line::Heading(s) => {
                    let text = c.fitted(s, small, end - x - 30. * k);
                    c.text(x, cy, &text, small, AMBER);
                    let from = x + c.width(&text, small) + 19. * k;
                    c.rect(from, cy, end, cy + k, EDGE, 0.65, false);
                }
                Line::Row {
                    label: name,
                    value,
                    values,
                    control,
                    dim,
                    pending,
                } => {
                    let available = 312. * k;
                    let left = end - available;
                    let idx = ordinal;
                    ordinal += 1;
                    hit(
                        x - 18. * k,
                        cy - row / 2.,
                        left,
                        cy + row / 2.,
                        Click::Row(idx, 0),
                    );
                    hit(
                        left,
                        cy - row / 2.,
                        end + 16. * k,
                        cy + row / 2.,
                        Click::Row(idx, CONFIRM),
                    );
                    let shade = if *pending {
                        AMBER
                    } else if *dim {
                        SOFT
                    } else {
                        INK
                    };
                    let text = c.fitted(name, label, left - x - 20. * k);
                    c.text(x, cy, &text, label, if *dim && !focus { SOFT } else { INK });
                    let word = value.split(" · ").next().unwrap_or(value);
                    let val = font(19. * fit.min(1.2), true);
                    match control {
                        Control::Switch(on) => {
                            let key = if values.len() == 3 && *on {
                                LEFT
                            } else {
                                RIGHT
                            };
                            hit(
                                left,
                                cy - row / 2.,
                                end + 16. * k,
                                cy + row / 2.,
                                Click::Row(idx, key),
                            );
                            track(&mut c, end, cy, k, *on);
                            c.text_right(end - 70. * k, cy, word, val, shade);
                        }
                        _ if !*dim
                            && (2..=3).contains(&values.len())
                            && values.iter().all(|s| {
                                c.width(s, val) + 16. * k < available / values.len() as f32
                            }) =>
                        {
                            rounded(&mut c, left, cy - 21. * k, available, 42. * k, 9. * k, BASE);
                            let step = available / values.len() as f32;
                            for (j, s) in values.iter().enumerate() {
                                let a = left + j as f32 * step;
                                hit(
                                    a,
                                    cy - 20. * k,
                                    a + step,
                                    cy + 20. * k,
                                    Click::Segment(idx, j),
                                );
                                if s.eq_ignore_ascii_case(value) {
                                    box_fill(
                                        &mut c,
                                        a + 3. * k,
                                        cy - 18. * k,
                                        step - 6. * k,
                                        36. * k,
                                        7. * k,
                                        (232, 212, 184),
                                        HOVER,
                                        k,
                                    );
                                }
                                center(&mut c, a + step * 0.5, cy, s, val, shade);
                            }
                        }
                        _ => {
                            let editable = !*dim && values.len() > 1;
                            if editable {
                                hit(
                                    left,
                                    cy - row / 2.,
                                    left + 54. * k,
                                    cy + row / 2.,
                                    Click::Row(idx, LEFT),
                                );
                                hit(
                                    end - 54. * k,
                                    cy - row / 2.,
                                    end + 16. * k,
                                    cy + row / 2.,
                                    Click::Row(idx, RIGHT),
                                );
                                c.chevron(left + 14. * k, cy, 14. * k, false, shade);
                                c.chevron(end - 14. * k, cy, 14. * k, true, shade);
                            } else {
                                rounded(
                                    &mut c,
                                    left,
                                    cy - 20. * k,
                                    available,
                                    40. * k,
                                    8. * k,
                                    BASE,
                                );
                            }
                            let text = c.fitted(word, val, available - 56. * k);
                            center(&mut c, left + available * 0.5, cy, &text, val, shade);
                            if editable
                                && values.len() <= 16
                                && let Some(at) = values.iter().position(|s| s == value)
                            {
                                let step = (148. * k / values.len() as f32).min(24. * k);
                                for j in 0..values.len() {
                                    let a = left
                                        + (available - step * values.len() as f32) * 0.5
                                        + j as f32 * step;
                                    c.rect(
                                        a,
                                        cy + 18. * k,
                                        a + step - 3. * k,
                                        cy + 21. * k,
                                        if j <= at { AMBER } else { EDGE },
                                        1.,
                                        true,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        if total > n {
            let step = row * n as f32 / total as f32;
            c.rect(
                help - 6. * k,
                top,
                help - 3. * k,
                top + row * n as f32,
                EDGE,
                0.6,
                false,
            );
            rounded(
                &mut c,
                help - 7. * k,
                top + step * start as f32,
                5. * k,
                step * n as f32,
                2. * k,
                INK,
            );
        }
    }
    let mut cy = top + 24. * k;
    let head = v.footer.map_or(v.help_title.as_str(), |i| btn[i]);
    let sub = font(24. * fit.min(1.2), true);
    for line in c.wrap(head, sub, hw).iter().take(3) {
        let text = c.fitted(line, sub, hw);
        c.text(hx, cy, &text, sub, INK);
        cy += 34. * k;
    }
    cy += 15. * k;
    let desc = [
        tr(
            "Сохранить текущий профиль в файл.",
            "Save this profile to a file.",
        ),
        tr(
            "Сохранить локальный архив журналов.",
            "Save a local archive of logs.",
        ),
        tr(
            "Сохраните прогресс. Повторное нажатие подтвердит выход.",
            "Save progress first. Select again to confirm.",
        ),
    ];
    let detail = v
        .foot_note
        .as_deref()
        .unwrap_or_else(|| v.footer.map_or(v.help_text.as_str(), |i| desc[i]));
    for line in c.wrap(detail, body, hw) {
        if cy > bottom - 135. * k {
            break;
        }
        let text = c.fitted(&line, body, hw);
        c.text(
            hx,
            cy,
            &text,
            body,
            if v.foot_note.is_some() { AMBER } else { SOFT },
        );
        cy += 28. * k * fit.min(1.25);
    }
    if v.footer.is_none() && !v.ask_reset {
        cy += 24. * k;
        c.disc(hx + 5. * k, cy, 5. * k, status.1);
        c.text(hx + 20. * k, cy, status.0, small, status.1);
    }
    if v.restarts > 0 {
        let text = format!(
            "{}  ·  {}",
            v.restarts,
            tr("нужен перезапуск", "restart required")
        );
        c.text(hx, bottom - 28. * k, &text, small, AMBER);
    }
    c.rect(x, h - 77. * k, w - 30. * k, h - 76. * k, EDGE, 0.7, false);
    let keys = if v.pad {
        ["A", "B", "X", "L3", "LB / RB"]
    } else {
        ["Enter", "Esc", "Del", "M", "Tab"]
    };
    let labels = if v.search.is_some() {
        [tr("Перейти", "Go"), tr("Назад", "Back"), "", "", ""]
    } else if v.ask_reset {
        [tr("Сбросить", "Reset"), tr("Отмена", "Cancel"), "", "", ""]
    } else if v.choosing.is_some() {
        [tr("Выбрать", "Select"), tr("Назад", "Back"), "", "", ""]
    } else if ru {
        [
            "Выбрать",
            "Закрыть",
            "По умолчанию",
            "Все настройки",
            "Разделы",
        ]
    } else {
        ["Select", "Close", "Default", "All settings", "Tabs"]
    };
    let mut bx = x;
    let cy = h - 38. * k;
    for (idx, (key, name)) in keys.iter().zip(labels).enumerate() {
        if name.is_empty() {
            continue;
        }
        let kw = c.width(key, small) + 22. * k;
        hit(
            bx,
            cy - 20. * k,
            bx + kw + 12. * k + c.width(name, small),
            cy + 20. * k,
            Click::Key([CONFIRM, BACK, RESET, menu::MODE, NEXT_PAGE][idx]),
        );
        box_fill(&mut c, bx, cy - 16. * k, kw, 32. * k, 6. * k, EDGE, BASE, k);
        center(&mut c, bx + kw / 2., cy, key, small, INK);
        bx += kw + 10. * k;
        c.text(bx, cy, name, small, SOFT);
        bx += c.width(name, small) + 32. * k;
    }
    if v.search.is_some() {
        c.text(bx, cy, tr("↑ ↓   Совпадения", "↑ ↓   Matches"), small, SOFT);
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
    Some(((pw, ph, pixels), map.regions))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The menu closed while its last picture was still being painted: no click may go to it.
    #[test]
    fn a_picture_of_before_a_change_takes_no_clicks() {
        let _one = CLICKING.lock().unwrap_or_else(|e| e.into_inner());
        let clicked = |turn: u64| {
            take_clicks(turn, vec![([0., 0., 1., 1.], Click::Close)]);
            pointer(0.5, 0.5, 0, false)
        };
        let before = turn();
        assert!(clicked(before));
        clear_pointer();
        assert!(!clicked(before));
        assert!(clicked(turn()));
        clear_pointer();
    }

    #[test]
    fn panel_fits_and_keeps_the_selection_visible() {
        for (w, h) in [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            let (pw, ph) = dimensions(w, h).unwrap();
            assert!(pw < w && ph < h && pw > w / 2);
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
