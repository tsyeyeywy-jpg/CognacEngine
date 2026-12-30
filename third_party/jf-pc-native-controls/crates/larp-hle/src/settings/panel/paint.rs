//! The panel's picture, in the official Congac look: FigCraft Graphite with the Calibrated Signal Emerald
//! accent (`#4CC38A`), the same tokens as the F10 overlay (`tequila-overlay` `OverlayPalette::SUNSET`), painted on
//! the processor with GDI. The background lets a little of the game through, the text and the controls do not.

use std::collections::HashMap;
use std::ffi::c_void;

use super::{
    ANALOG, ANSWERS, WARN_OK, WARN_PAGE, CARD_ROW, CARD_TOP, CARD_WHY, CHANGES_ANSWERS, CHANGES_LIST, CHANGES_PAGE, CHANGES_WIDTH, Card, CHIPS, CLEAR, DIALOG, DOT, DOTS, GROUPS, HEAD_OF_GROUP, LANG, HEIGHT, height, LIST, Line, ROWS_RIGHT, Rect, Removal, SEARCH, SECTIONS, PHONE, PHONE_PAGE, SETTINGS, settings_end, SLOTS, is_slider, settings_of, Scene, Spot, WIDTH, binds, chip_rect, choice_rect,
    card_choices, card_height, choices, close_rect, key_picture::{self, Drawn}, keyboard, language_arrows, language_rect, row_buttons, setting_top, slider_at, slider_rect, slider_reset_rect, slider_text, slot_rect, slots, tab_rect, top_on, width,
    i18n::{self, Script, text},
    tr,
};

pub(super) type Rgb = (u8, u8, u8);

// Congac Graphite + Calibrated Signal Emerald (FigCraft tokens). The older names stay, by what they are for.
/// Ground: the window's own colour, top and bottom (a faint lift at the top, as the F10 overlay's header).
const GROUND_TOP: Rgb = (0x15, 0x15, 0x18);
const GROUND: Rgb = (0x11, 0x11, 0x13);
/// Elevated: the header, the footer, cards and the selected setting.
pub(super) const ELEVATED: Rgb = (0x18, 0x18, 0x1B);
/// Surface: keycaps, pills, fields and buttons at rest.
pub(super) const SURFACE: Rgb = (0x1F, 0x1F, 0x23);
/// Surface under the pointer.
pub(super) const HOVER: Rgb = (0x27, 0x27, 0x2B);
/// Hairline borders.
pub(super) const BORDER: Rgb = (0x2A, 0x2A, 0x2F);
/// Strong borders: the window's edge, scroll thumbs, the slider's track.
pub(super) const LILAC: Rgb = (0x3A, 0x3A, 0x40);
/// Primary text.
pub(super) const WHITE: Rgb = (0xED, 0xED, 0xEF);
/// Body text.
pub(super) const IVORY: Rgb = (0xED, 0xED, 0xEF);
/// Muted text.
pub(super) const DIM: Rgb = (0xA1, 0xA1, 0xA8);
/// Subtle text: keys nothing is bound to.
pub(super) const SUBTLE: Rgb = (0x6B, 0x6B, 0x73);
/// Crisp dark text on the solid accent.
pub(super) const INK: Rgb = (0x11, 0x11, 0x13);
/// The one accent: Calibrated Signal Emerald.
pub(super) const PINK: Rgb = (0x4C, 0xC3, 0x8A);
/// The accent, soft: text on its dark tint.
pub(super) const ACCENT_SOFT: Rgb = (0x76, 0xD7, 0xA8);
/// The accent's dark tint: the picked row, bound keys.
pub(super) const ACCENT_TINT: Rgb = (0x16, 0x2B, 0x21);
/// A key that is not its default (Warn).
pub(super) const GOLD: Rgb = (0xE2, 0xA3, 0x36);
/// Danger: the lab's and the warning's band, the close button under the pointer.
pub(super) const DANGER: Rgb = (0xE5, 0x48, 0x4D);
/// The accent rail at the left of the header and of picked rows.
pub(super) const RAIL: f32 = 2.0;

pub(super) const HEAD_FACE: &str = "Bahnschrift SemiBold Condensed";
pub(super) const BODY_FACE: &str = "Bahnschrift SemiCondensed";
pub(super) const MARK_FACE: &str = "Segoe UI Symbol";

/// The letters of a language that [`HEAD_FACE`] and [`BODY_FACE`] have none for: they have those of every alphabet
/// with capitals (Segoe UI, which has more, is wider: names no longer fit).
#[derive(Clone, Copy)]
struct Faces {
    face: &'static str,
    /// Where the middle of a letter is below the top of its line, in sizes. Each font has its own.
    middle: f32,
}

const SIMPLIFIED: Faces = Faces { face: "Microsoft YaHei UI", middle: 0.69 };
const TRADITIONAL: Faces = Faces { face: "Microsoft JhengHei UI", middle: 0.60 };
const JAPANESE: Faces = Faces { face: "Yu Gothic UI", middle: 0.69 };
const KOREAN: Faces = Faces { face: "Malgun Gothic", middle: 0.69 };

fn faces(language: Script) -> Option<Faces> {
    match language {
        Script::Alphabet => None,
        Script::Simplified => Some(SIMPLIFIED),
        Script::Traditional => Some(TRADITIONAL),
        Script::Japanese => Some(JAPANESE),
        Script::Korean => Some(KOREAN),
    }
}

/// The middle of a line of `face` below its top, in sizes.
fn middle_of(face: &str) -> f32 {
    let other = [SIMPLIFIED, TRADITIONAL, JAPANESE, KOREAN].into_iter().find(|f| f.face == face);
    other.map_or(if face == MARK_FACE { 0.70 } else { 0.62 }, |f| f.middle)
}

/// How solid the background is: a clean, subtle see-through, as the F10 overlay.
const SOLID: f32 = 0.94;

/// Pixels row by row: blue, green, red and alpha, the colours already times the alpha, as a
/// layered window takes them.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}

/// The buttons of the categories, by the ids of their names.
pub(super) const CHIP_NAMES: [&str; CHIPS] =
    ["chip-all", "chip-general", "chip-foot", "chip-combat", "chip-vehicle", "chip-car", "chip-air", "chip-parachute", "chip-phone", "chip-lab"];

/// How high a key cap is in the list, and how round (as the pictures of keys are).
const CAP: f32 = 28.0;
const CAP_ROUND: f32 = CAP / 6.0;

/// How high the cell of a picture is for its key cap to be [`CAP`].
const PICTURE: f32 = CAP * 1280.0 / 1180.0;

/// What is shown of a binding's keys, one after the other.
enum Piece {
    Picture(Drawn),
    /// A cap for a key without a picture.
    Named(String),
    /// Between keys pressed together, or for what is left out.
    Sign(&'static str),
    /// Between keys that each do.
    Gap,
}

/// A canvas and how many of its pixels one of the panel's measures is.
pub(super) struct Brush {
    pub(super) c: Canvas,
    pub(super) k: f32,
    /// In place of the menu's own letters.
    faces: Option<Faces>,
}

impl Brush {
    /// For words in the menu's language, outside the menu.
    pub(super) fn words(c: Canvas, k: f32) -> Self {
        Brush { c, k, faces: faces(i18n::script()) }
    }

    /// With the menu's own letters, for a text that is English in every language.
    pub(super) fn english(c: Canvas, k: f32) -> Self {
        Brush { c, k, faces: None }
    }

    /// For words, in the menu's language.
    pub(super) fn font(&self, face: &'static str, size: f32) -> Font {
        let (_, px, weight) = self.key_font(face, size);
        match self.faces.filter(|_| face != MARK_FACE) {
            Some(f) => (f.face, px, if face == HEAD_FACE { 700 } else { 400 }),
            None => (face, px, weight),
        }
    }

    /// For the names of keys, which are the same in every language.
    fn key_font(&self, face: &'static str, size: f32) -> Font {
        (face, (size * self.k).round().max(8.0) as u32, 400)
    }

    /// One font for words that stand beside each other: as large as `size`, or as all of them have room for.
    fn shared_font<'a>(&mut self, face: &'static str, size: f32, words: impl Iterator<Item = (&'a str, f32)> + Clone) -> Font {
        let (full, least) = (self.font(face, size), self.font(face, size * 0.75));
        let fits = |b: &mut Self, font| words.clone().all(|(text, room)| b.width(text, font) <= room);
        (least.1..=full.1).rev().map(|px| (full.0, px, full.2)).find(|&font| fits(self, font)).unwrap_or(least)
    }

    pub(super) fn rect(&mut self, (x0, y0, x1, y1): Rect, rgb: Rgb, a: f32) {
        let k = self.k;
        self.c.rect((x0 * k).round(), (y0 * k).round(), (x1 * k).round(), (y1 * k).round(), rgb, a, true);
    }

    /// What of `r` is inside the mouse's round outline.
    fn mouse_part(&mut self, r: Rect, rgb: Rgb, a: f32) {
        let k = self.k;
        let scaled = |r: Rect| ((r.0 * k).round(), (r.1 * k).round(), (r.2 * k).round(), (r.3 * k).round());
        // How far outside a box with corners this round; negative inside.
        let outside = |r: Rect, round: f32, x: f32, y: f32| {
            let (dx, dy) = ((r.0 - x).max(x - r.2) + round, (r.1 - y).max(y - r.3) + round);
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
        };
        let (part, all, round) = (scaled(r), scaled(keyboard::MOUSE_SHAPE), keyboard::MOUSE_ROUND * k);
        self.c.shape(part, rgb, a, true, |x, y| outside(part, 0.0, x, y).max(outside(all, round, x, y)));
    }

    pub(super) fn outline(&mut self, (x0, y0, x1, y1): Rect, rgb: Rgb) {
        let k = self.k;
        self.c.outline((x0 * k).round(), (y0 * k).round(), (x1 * k).round(), (y1 * k).round(), k.round().max(1.0), rgb, 1.0);
    }

    pub(super) fn line(&mut self, a: (f32, f32), b: (f32, f32), thick: f32, rgb: Rgb) {
        let k = self.k;
        self.c.line((a.0 * k, a.1 * k), (b.0 * k, b.1 * k), thick * k, rgb);
    }

    /// `text` from `x`, cut to end before `end`, its middle at `mid`.
    pub(super) fn text(&mut self, x: f32, end: f32, mid: f32, text: &str, font: Font, rgb: Rgb) {
        let shown = self.c.fitted(text, font, (end - x) * self.k);
        #[cfg(test)]
        if shown != text {
            cuts::note(x, mid, text);
        }
        self.c.text(x * self.k, mid * self.k, &shown, font, rgb);
    }

    /// `text` in the middle of `r`.
    pub(super) fn centred(&mut self, r: Rect, text: &str, font: Font, rgb: Rgb) {
        let wide = self.width(text, font);
        #[cfg(test)]
        if wide > r.2 - r.0 || text.ends_with('…') {
            cuts::note(r.0, r.1, text);
        }
        let x = (r.0 + r.2 - wide) / 2.0;
        self.c.text(x * self.k, (r.1 + r.3) / 2.0 * self.k, text, font, rgb);
    }

    pub(super) fn width(&mut self, text: &str, font: Font) -> f32 {
        self.c.width(text, font) / self.k
    }

    /// `keys` in the middle of `r`, each as the prompts' picture of it, or its name on a cap: the caps in `fill`, what is
    /// on them in `ink`. Smaller when there are many, and cut with "…" when that is not enough.
    fn key_caps(&mut self, r: Rect, keys: &[String], fill: Rgb, ink: Rgb) {
        /// The smallest they get.
        const LEAST: f32 = 0.65;
        let all: Vec<(&str, Option<&str>)> = keys
            .iter()
            .enumerate()
            .flat_map(|(n, key)| {
                let parts = key.split('+').map(str::trim).enumerate();
                parts.map(move |(m, part)| (part, if m > 0 { Some("+") } else if n > 0 { Some("") } else { None }))
            })
            .collect();
        let pieces = |k: f32| -> Vec<Piece> {
            all.iter()
                .flat_map(|&(key, before)| {
                    let before = before.map(|sign| if sign.is_empty() { Piece::Gap } else { Piece::Sign("+") });
                    let shown = binds::cap_text(key);
                    let picture = key_picture::drawn(binds::picture_label(&shown), PICTURE * k);
                    before.into_iter().chain([picture.map_or(Piece::Named(shown), Piece::Picture)])
                })
                .collect()
        };
        let room = (r.2 - r.0) * self.k;
        let mut k = self.k;
        let mut shown = pieces(k);
        let mut wide = self.wide(&shown, k);
        // More than once: letters come in whole sizes, so they do not shrink quite as asked.
        for _ in 0..3 {
            if wide <= room {
                break;
            }
            k = (k * room / wide).max(self.k * LEAST);
            shown = pieces(k);
            wide = self.wide(&shown, k);
        }
        if wide > room + 1.0 {
            while shown.len() > 1 && wide > room {
                shown.pop();
                if matches!(shown.last(), Some(Piece::Sign(_) | Piece::Gap)) {
                    shown.pop();
                }
                wide = self.wide(&shown, k) + self.wide(&[Piece::Sign("…")], k);
            }
            shown.push(Piece::Sign("…"));
            #[cfg(test)]
            cuts::note(r.0, r.1, &keys.join(", "));
        }
        let (mut x, mid) = ((r.0 + r.2) / 2.0 * self.k - wide / 2.0, ((r.1 + r.3) / 2.0 * self.k).round());
        for piece in &shown {
            let this = self.wide(std::slice::from_ref(piece), k);
            match piece {
                Piece::Picture(picture) => self.picture(picture, (x.round(), mid), Some(fill), ink),
                Piece::Named(name) => {
                    let (font, half) = (cap_font(k), CAP / 2.0 * k);
                    self.c.round((x.round(), mid - half, (x + this).round(), mid + half), CAP_ROUND * k, fill, 1.0);
                    let text = self.c.width(name, font);
                    self.c.text(x + (this - text) / 2.0, mid, name, font, ink);
                }
                Piece::Sign(sign) => self.c.text(x + k, mid, sign, cap_font(k), fill),
                Piece::Gap => {}
            }
            x += this;
        }
    }

    /// How many pixels `pieces` take, `k` of them to one of the panel's measures.
    fn wide(&mut self, pieces: &[Piece], k: f32) -> f32 {
        let one = |c: &mut Canvas, piece: &Piece| match piece {
            Piece::Picture(picture) => picture.wide,
            Piece::Named(name) => (c.width(name, cap_font(k)) + 12.0 * k).max(CAP * k),
            Piece::Sign(sign) => c.width(sign, cap_font(k)) + 2.0 * k,
            Piece::Gap => 5.0 * k,
        };
        pieces.iter().map(|piece| one(&mut self.c, piece)).sum()
    }

    /// A picture with its left edge and its middle at `at`; without a `cap`, only what is on it.
    fn picture(&mut self, picture: &Drawn, at: (f32, f32), cap: Option<Rgb>, ink: Rgb) {
        if let Some(cap) = cap {
            self.c.fill(&picture.cap, at, cap);
        }
        self.c.fill(&picture.mark, at, picture.colour.map_or(ink, |c| (c[0], c[1], c[2])));
    }

    /// An x in the middle of `r`, `half` to each side.
    pub(super) fn cross(&mut self, r: Rect, half: f32, rgb: Rgb) {
        let (x, y) = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
        self.line((x - half, y - half), (x + half, y + half), 2.2, rgb);
        self.line((x - half, y + half), (x + half, y - half), 2.2, rgb);
    }

    /// The arrow around to the left, for "back to the default", in the middle of `r`: its ring `half` to each side.
    /// Drawn, as a font's arrow is not in the middle of its letter.
    pub(super) fn turn_back(&mut self, r: Rect, half: f32, rgb: Rgb) {
        let k = self.k;
        let (thick, head) = (half * 0.32 * k, half * 0.62 * k);
        let ring = half * k - thick / 2.0;
        // The head stands out above the ring: the middle is that of both together.
        let above = (head - thick / 2.0) / 2.0;
        let (x, y) = ((r.0 + r.2) / 2.0 * k, (r.1 + r.3) / 2.0 * k + above);
        let out = half * k;
        self.c.shape((x - out, y - out, x + out, y + out), rgb, 1.0, true, |px, py| {
            // Open from the left to the top, where the head is.
            (((px - x).hypot(py - y) - ring).abs() - thick / 2.0).max((x - px).min(y - py))
        });
        self.c.fill(&[vec![(0.0, -ring - head), (0.0, -ring + head), (-head * 1.35, -ring)]], (x, y), rgb);
    }

    pub(super) fn button(&mut self, r: Rect, text: &str, size: f32, chosen: bool, under: bool) {
        let font = self.font(BODY_FACE, size);
        self.button_in(r, text, font, chosen, under);
    }

    fn button_in(&mut self, r: Rect, text: &str, font: Font, chosen: bool, under: bool) {
        let (fill, a, ink) = if chosen { (PINK, 1.0, INK) } else if under { (HOVER, 1.0, WHITE) } else { (SURFACE, 1.0, IVORY) };
        self.rect(r, fill, a);
        if !chosen {
            self.outline(r, if under { LILAC } else { BORDER });
        }
        self.centred(r, text, font, ink);
    }
}

/// For a key's name on a cap, and the signs between caps.
fn cap_font(k: f32) -> Font {
    (HEAD_FACE, (19.0 * k).round().max(8.0) as u32, 400)
}

pub(super) fn paint(s: &Scene, k: f32) -> Option<Picture> {
    let (w, h) = ((width(s.tab) * k).round() as u32, (height(s.tab) * k).round() as u32);
    let mut b = Brush { c: Canvas::new(w, h)?, k, faces: faces(i18n::script()) };
    b.c.background();
    if s.tab == 0 {
        // The lines at the list's edges are cut by painting what is around it afterwards.
        let around = b.c.px().to_vec();
        list(&mut b, s);
        let row = w as usize * 4;
        let (top, bottom) = ((LIST.1 * k).round() as usize * row, (LIST.3 * k).round() as usize * row);
        let px = b.c.px();
        px[..top].copy_from_slice(&around[..top]);
        px[bottom..].copy_from_slice(&around[bottom..]);
        around_list(&mut b, s);
        keys(&mut b, s);
    } else {
        // Cut at the edges as the list is.
        let around = b.c.px().to_vec();
        if s.tab == CHANGES_PAGE {
            cards(&mut b, s);
        } else if s.tab != WARN_PAGE {
            settings(&mut b, s);
        }
        bar(&mut b, s);
        let row = w as usize * 4;
        let view = s.view();
        let (top, bottom) = ((view.1 * k).round() as usize * row, (view.3 * k).round() as usize * row);
        let px = b.c.px();
        px[..top].copy_from_slice(&around[..top]);
        px[bottom..].copy_from_slice(&around[bottom..]);
    }
    header(&mut b, s);
    if s.tab == CHANGES_PAGE {
        around_cards(&mut b, s);
    } else if s.tab == WARN_PAGE {
        warning(&mut b, s);
    } else {
        footer(&mut b, s);
    }
    if let Some(r) = &s.removal {
        dialog(&mut b, r, width(s.tab));
    }
    b.outline((0.0, 0.0, width(s.tab), height(s.tab)), LILAC);
    // The accent rail down the header's left edge, over the window's border.
    b.rect((0.0, 0.0, RAIL, 58.0), PINK, 1.0);
    Some(Picture { width: w, height: h, pixels: b.c.finish() })
}

fn header(b: &mut Brush, s: &Scene) {
    let close = close_rect(s.tab);
    b.rect((0.0, 0.0, width(s.tab), 58.0), if s.under == Some(Spot::Title) { SURFACE } else { ELEVATED }, 1.0);
    b.rect((0.0, 57.0, width(s.tab), 58.0), BORDER, 1.0);
    let title = b.font(HEAD_FACE, 30.0);
    let name = match s.tab {
        PHONE_PAGE => tr!("title-phone"),
        CHANGES_PAGE => tr!("title-changes"),
        WARN_PAGE => tr!("title-warning"),
        _ => tr!("title-menu"),
    };
    b.text(24.0, close.0 - 12.0, 30.0, &name, title, WHITE);
    let over = s.under == Some(Spot::Close);
    if over {
        b.rect(close, DANGER, 1.0);
    }
    b.cross(close, 8.0, if over { WHITE } else { DIM });
    if s.tab == PHONE_PAGE || s.tab == CHANGES_PAGE || s.tab == WARN_PAGE {
        return;
    }
    stuck(b, s);
    let names = [tr!("tab-keys"), tr!("tab-mouse"), tr!("tab-steering"), tr!("tab-settings"), tr!("tab-lab")];
    let room = |i: usize| tab_rect(i).2 - tab_rect(i).0 - 8.0;
    let font = b.shared_font(HEAD_FACE, 21.0, names.iter().enumerate().map(|(i, name)| (name.as_str(), room(i))));
    for (i, name) in names.iter().enumerate() {
        let r = tab_rect(i);
        let on = s.tab == i;
        b.centred((r.0, r.1, r.2, r.3 - 4.0), name, font, if on || s.under == Some(Spot::Tab(i)) { WHITE } else { DIM });
        // A crisp accent underline for the open tab, a hairline for the others.
        b.rect((r.0, r.3 - if on { 2.0 } else { 1.0 }, r.2, r.3), if on { PINK } else { BORDER }, 1.0);
    }
}

/// The trigger box's prompt: small, an outline, the shortcut on a cap.
fn stuck(b: &mut Brush, s: &Scene) {
    let r = super::stuck_rect(s.tab);
    let over = s.under == Some(Spot::Stuck);
    b.rect(r, if over { ACCENT_TINT } else { SURFACE }, 1.0);
    b.outline(r, if over { PINK } else { BORDER });
    let mid = (r.1 + r.3) / 2.0;
    // In English whatever the menu's language, so in its own letters.
    let (small, head) = (b.key_font(BODY_FACE, 13.0), b.key_font(HEAD_FACE, 14.0));
    let key = format!("Shift+{}", binds::shown_name(crate::standalone::menu_key()));
    let key_w = b.width(&key, small) + 10.0;
    let cap = (r.2 - 4.0 - key_w, r.1 + 3.0, r.2 - 4.0, r.3 - 3.0);
    b.rect(cap, HOVER, 1.0);
    b.outline(cap, LILAC);
    b.centred(cap, &key, small, WHITE);
    b.text(r.0 + 7.0, cap.0, mid, "Stuck?", small, DIM);
    let stuck_w = b.width("Stuck?", small);
    b.text(r.0 + 12.0 + stuck_w, cap.0 - 4.0, mid, "TRIGGER SIMULATOR", head, if over { WHITE } else { PINK });
}

fn around_list(b: &mut Brush, s: &Scene) {
    b.rect(SEARCH, SURFACE, 1.0);
    let font = b.font(BODY_FACE, 18.0);
    let mid = (SEARCH.1 + SEARCH.3) / 2.0;
    let over = s.under == Some(Spot::Search);
    b.outline(SEARCH, if s.typing { PINK } else if over || !s.search.is_empty() { LILAC } else { BORDER });
    if s.search.is_empty() {
        let text = if s.typing { tr!("search-typing") } else { tr!("search-click") };
        b.text(SEARCH.0 + if s.typing { 20.0 } else { 14.0 }, CLEAR.0, mid, &text, font, if over && !s.typing { WHITE } else { DIM });
    } else {
        b.text(SEARCH.0 + 14.0, CLEAR.0, mid, &s.search, font, WHITE);
    }
    if s.typing {
        // A space at the end is not measured with the text.
        let x = SEARCH.0 + if s.search.is_empty() { 14.0 } else { 16.0 } + b.width(&s.search, font);
        b.rect((x, mid - 10.0, x + 2.0, mid + 10.0), PINK, 1.0);
    }
    if !s.search.is_empty() {
        b.cross(CLEAR, 6.0, if s.under == Some(Spot::ClearSearch) { PINK } else { IVORY });
    }
    let names = CHIP_NAMES.map(text);
    let room = |i: usize| chip_rect(i).2 - chip_rect(i).0 - 4.0;
    let font = b.shared_font(BODY_FACE, 16.0, names.iter().enumerate().map(|(i, name)| (name.as_str(), room(i))));
    for (i, name) in names.iter().enumerate() {
        let chosen = s.search.is_empty() && s.section == i.checked_sub(1);
        b.button_in(chip_rect(i), name, font, chosen, s.under == Some(Spot::Chip(i)));
    }
}

fn list(b: &mut Brush, s: &Scene) {
    let placed = s.placed();
    if placed.is_empty() {
        let font = b.font(BODY_FACE, 19.0);
        let text = if s.binds.is_empty() { tr!("list-no-file") } else { tr!("list-nothing-found") };
        b.centred((LIST.0, LIST.1, LIST.2, LIST.1 + 120.0), &text, font, DIM);
    }
    for (line, y) in placed {
        let y = LIST.1 + y - s.scroll;
        if y + line.height() <= LIST.1 || y >= LIST.3 {
            continue;
        }
        match line {
            Line::Head(section) => {
                let font = b.font(HEAD_FACE, 20.0);
                let name = text(SECTIONS[section]).to_uppercase();
                let wide = b.width(&name, font);
                b.text(LIST.0 + 4.0, ROWS_RIGHT, y + 20.0, &name, font, PINK);
                b.rect((LIST.0 + 16.0 + wide, y + 20.0, ROWS_RIGHT, y + 21.0), BORDER, 1.0);
            }
            Line::Bind(i) => bind(b, s, i, y),
            Line::ResetAll => {
                let on = s.under == Some(Spot::ResetAll) || s.picked == s.binds.len();
                let r = (LIST.0, y + 14.0, ROWS_RIGHT, y + 50.0);
                b.button(r, &if s.asking { tr!("reset-all-again") } else { tr!("reset-all") }, 18.0, s.asking, on);
            }
        }
    }
    bar(b, s);
}

/// The scroll bar of what does not fit.
fn bar(b: &mut Brush, s: &Scene) {
    if let Some(thumb) = s.thumb() {
        let view = s.view();
        b.rect((thumb.0, view.1, thumb.2, view.3), SURFACE, 1.0);
        b.rect(thumb, if s.under == Some(Spot::Bar) { PINK } else { LILAC }, 1.0);
    }
}

fn bind(b: &mut Brush, s: &Scene, i: usize, y: f32) {
    let row = &s.binds[i];
    let awaited = s.waiting.filter(|w| w.0 == i).map(|w| w.1);
    let picked = s.picked == i || awaited.is_some();
    let mid = y + 19.0;
    if picked {
        // The picked row: the accent's dark tint, with the accent rail at its left.
        b.rect((LIST.0, y + 1.0, ROWS_RIGHT, y + 37.0), ACCENT_TINT, 1.0);
        b.rect((LIST.0, y + 1.0, LIST.0 + RAIL, y + 37.0), PINK, 1.0);
    }
    let label = b.font(BODY_FACE, 19.0);
    b.text(LIST.0 + 12.0, slot_rect(y, 0).0 - 8.0, mid, &row.label, label, WHITE);
    for n in 0..slots(row) {
        let r = slot_rect(y, n);
        let on = picked && (awaited == Some(n) || (awaited.is_none() && s.slot == Some(n)));
        if awaited == Some(n) {
            b.rect(r, PINK, 1.0);
            let font = b.font(BODY_FACE, 16.0);
            b.centred(r, &tr!("key-waiting"), font, INK);
            continue;
        }
        if n >= row.keys.len() {
            // A default's key was here.
            let gone = row.default.as_ref().is_some_and(|d| n < d.len());
            let ink = match (picked, on) {
                (_, true) => {
                    b.rect(r, PINK, 1.0);
                    INK
                }
                (true, _) if gone => INK,
                (true, _) => DIM,
                _ if gone => GOLD,
                _ => SUBTLE,
            };
            if !on {
                b.rect(r, if gone { GOLD } else { ink }, if gone && picked { 1.0 } else { 0.14 });
            }
            let (x, half) = ((r.0 + r.2) / 2.0, 6.0);
            b.line((x - half, mid), (x + half, mid), 2.0, ink);
            b.line((x, mid - half), (x, mid + half), 2.0, ink);
            continue;
        }
        // The last place has what is left of them.
        let last = if n + 1 == SLOTS { row.keys.len() } else { n + 1 };
        let new = (n..last).any(|k| row.is_new(k));
        let (fill, ink) = match (on, new) {
            (true, _) => (PINK, INK),
            (_, true) => (GOLD, INK),
            _ if picked => (INK, WHITE),
            _ => (SURFACE, WHITE),
        };
        b.key_caps(r, &row.keys[n..last], fill, ink);
    }
    if !picked || awaited.is_some() {
        return;
    }
    let [default, unbind] = row_buttons(y);
    for (spot, r) in [(Spot::Default(i), default), (Spot::Unbind(i), unbind)] {
        let over = s.under == Some(spot);
        if over {
            b.rect(r, PINK, 1.0);
        }
        let ink = if over { INK } else { WHITE };
        if matches!(spot, Spot::Unbind(_)) {
            b.cross(r, 5.5, ink);
        } else {
            b.turn_back(r, 6.5, ink);
        }
    }
}

/// The keyboard and the mouse, with the keys of the bindings listed, and what is on the one under the mouse.
fn keys(b: &mut Brush, s: &Scene) {
    let right = width(s.tab) - 20.0;
    b.rect((WIDTH, 58.0, WIDTH + 1.0, LIST.3 + 8.0), BORDER, 1.0);
    let title = if !s.search.is_empty() {
        tr!("keyboard-found", search = s.search.trim().to_uppercase())
    } else {
        s.section.map_or_else(|| tr!("keyboard-all"), |i| text(SECTIONS[i]).to_uppercase())
    };
    let head = b.font(HEAD_FACE, 21.0);
    b.text(WIDTH + 20.0, right, 79.0, &title, head, WHITE);
    b.rect((WIDTH + 20.0, 97.0, right, 98.0), BORDER, 1.0);

    b.mouse_part(keyboard::BODY, ELEVATED, 1.0);
    let uses = keyboard::uses(s);
    let mut shown = None;
    for (i, cap) in keyboard::caps().iter().enumerate() {
        let on = keyboard::on(cap, &uses);
        let chosen = s.key == Some(i);
        let under = chosen || s.key.is_none() && s.under == Some(Spot::Cap(i));
        let (fill, a, ink) = match (on.is_empty(), under) {
            (true, true) => (HOVER, 1.0, WHITE),
            (true, false) => (SURFACE, 1.0, SUBTLE),
            (false, true) => (PINK, 1.0, INK),
            (false, false) if on.iter().any(|u| u.new) => (GOLD, 1.0, INK),
            (false, false) => (ACCENT_TINT, 1.0, ACCENT_SOFT),
        };
        if cap.round {
            b.mouse_part(cap.at, fill, a);
        } else {
            let (r, k) = (cap.at, b.k);
            b.c.round(((r.0 * k).round(), (r.1 * k).round(), (r.2 * k).round(), (r.3 * k).round()), CAP_ROUND * k, fill, a);
        }
        // The numpad's signs stand on it without the name that tells them from the others.
        let mark = cap.mark.strip_prefix("Num ").unwrap_or(&cap.mark);
        // The drawn mouse's own buttons are where they are on it: no picture of a mouse on them.
        let picture = if cap.is_mouse() { None } else {
            // There is room for larger words and signs than on a cap in the list.
            let larger = if mark.chars().count() > 1 && !mark.ends_with(|c: char| c.is_ascii_digit()) { 1.4 } else { 1.0 };
            key_picture::drawn(binds::picture_label(mark), PICTURE * larger * b.k)
        };
        if let Some(picture) = picture {
            let at = ((cap.at.0 + cap.at.2) / 2.0 * b.k - picture.mark_middle(), (cap.at.1 + cap.at.3) / 2.0 * b.k);
            b.picture(&picture, (at.0.round(), at.1.round()), None, ink);
            if under {
                shown = Some((cap, on));
            }
            continue;
        }
        let font = if mark.chars().count() > 1 { b.key_font(BODY_FACE, 14.0) } else { b.key_font(HEAD_FACE, 18.0) };
        let mark = b.c.fitted(mark, font, (cap.at.2 - cap.at.0 - 2.0) * b.k);
        b.centred(cap.at, &mark, font, ink);
        if under {
            shown = Some((cap, on));
        }
    }
    details(b, s, shown);
}

fn details(b: &mut Brush, s: &Scene, shown: Option<(&keyboard::Cap, Vec<&keyboard::Use>)>) {
    let r = keyboard::DETAILS;
    b.rect(r, ELEVATED, 1.0);
    b.outline(r, BORDER);
    let body = b.font(BODY_FACE, 18.0);
    let Some((cap, on)) = shown else {
        return b.centred(r, &tr!("details-point"), body, DIM);
    };
    let name = b.font(HEAD_FACE, 26.0);
    b.text(r.0 + 16.0, r.2 - 16.0, r.1 + 24.0, &cap.name(), name, WHITE);
    let top = r.1 + 46.0;
    if on.is_empty() {
        let text = if cap.is_escape() {
            tr!("details-escape")
        } else if !s.search.is_empty() {
            tr!("details-not-found")
        } else if s.section.is_some() {
            tr!("details-not-in-category")
        } else {
            tr!("details-unused")
        };
        return b.text(r.0 + 16.0, r.2 - 16.0, top + 14.0, &text, body, DIM);
    }
    let half = (r.2 - r.0) / 2.0;
    let small = b.font(HEAD_FACE, 16.0);
    for (n, line) in keyboard::entries(s, &on).into_iter().enumerate() {
        let at = keyboard::entry_rect(n);
        let mid = (at.1 + at.3) / 2.0;
        let x = at.0 + 8.0;
        if let Some(bind) = line.bind {
            if s.flagged == Some(bind) && s.picked == bind {
                b.rect(at, ACCENT_TINT, 1.0);
                b.rect((at.0, at.1, at.0 + RAIL, at.3), PINK, 1.0);
            } else if s.under == Some(Spot::Detail(bind)) {
                b.rect(at, HOVER, 1.0);
            }
        }
        if line.head {
            b.text(x, x + half - 24.0, mid + 1.0, &line.text.to_uppercase(), small, PINK);
        } else {
            b.text(x, x + half - 24.0, mid, &line.text, body, if line.new { GOLD } else { IVORY });
        }
    }
}

/// The name of each setting and what it says under it, by their ids.
pub(super) const ABOUT: [(&str, &str); SETTINGS] = [
    ("set-mouse", "set-mouse-about"),
    ("set-scope", "set-scope-about"),
    ("set-steady-aim", "set-steady-aim-about"),
    ("set-phone-step", "set-phone-step-about"),
    ("set-dot-opacity", "set-dot-opacity-about"),
    ("set-dot-color", "set-dot-color-about"),
    ("set-phone-mouse", "set-phone-mouse-about"),
    ("set-invert", "set-invert-about"),
    ("set-toggle-aim", "set-toggle-aim-about"),
    ("set-toggle-interact", "set-toggle-interact-about"),
    ("set-car-mouse", "set-car-mouse-about"),
    ("set-car-speed", "set-vehicle-speed-about"),
    ("set-car-returns", "set-vehicle-returns-about"),
    ("set-boat-mouse", "set-vehicle-mouse-about"),
    ("set-boat-speed", "set-vehicle-speed-about"),
    ("set-boat-returns", "set-vehicle-returns-about"),
    ("set-bike-mouse", "set-vehicle-mouse-about"),
    ("set-bike-speed", "set-vehicle-speed-about"),
    ("set-bike-lean", "set-bike-lean-about"),
    ("set-bike-returns", "set-vehicle-returns-about"),
    ("set-plane-mouse", "set-vehicle-mouse-about"),
    ("set-plane-speed", "set-vehicle-speed-about"),
    ("set-plane-axes", "set-plane-axes-about"),
    ("set-plane-invert", "set-aircraft-invert-about"),
    ("set-plane-returns", "set-vehicle-returns-about"),
    ("set-helicopter-mouse", "set-vehicle-mouse-about"),
    ("set-helicopter-speed", "set-vehicle-speed-about"),
    ("set-helicopter-axes", "set-helicopter-axes-about"),
    ("set-helicopter-invert", "set-aircraft-invert-about"),
    ("set-helicopter-returns", "set-vehicle-returns-about"),
    ("set-gas-wheel", "set-gas-wheel-about"),
    ("set-gas-remember", "set-gas-remember-about"),
    ("set-gas-start", "set-gas-start-about"),
    ("set-gas-brake", "set-gas-brake-about"),
    ("set-gas-place", "set-gas-place-about"),
    ("set-gas-height", "set-gas-height-about"),
    ("set-gas-size", "set-gas-size-about"),
    ("set-gas-opacity", "set-gas-opacity-about"),
    ("set-analog", "set-analog-about"),
    ("set-language", "set-language-about"),
];

fn settings(b: &mut Brush, s: &Scene) {
    let down = |r: Rect| (r.0, r.1 - s.scroll, r.2, r.3 - s.scroll);
    if s.tab == super::LAB_TAB {
        let top = super::SETTINGS_TOP + 10.0 - s.scroll;
        let (huge, small) = (b.font(HEAD_FACE, 28.0), b.font(BODY_FACE, 16.0));
        b.rect((12.0, top, WIDTH - 12.0, top + super::LAB_BANNER - 14.0), DANGER, 0.85);
        b.centred((12.0, top + 4.0, WIDTH - 12.0, top + 38.0), &tr!("lab-experimental"), huge, WHITE);
        let text = tr!("lab-warning");
        let k = b.k;
        let mut y = top + 50.0;
        for line in b.c.wrap_to(&text, small, (WIDTH - 48.0) * k, 3) {
            b.text(24.0, WIDTH - 24.0, y, &line, small, WHITE);
            y += 19.0;
        }
    }
    for (first, name) in GROUPS.into_iter().filter(|g| settings_of(s.tab).any(|i| i == g.0)) {
        let mid = setting_top(first) - HEAD_OF_GROUP / 2.0 - 2.0 - s.scroll;
        let font = b.font(HEAD_FACE, 20.0);
        let name = text(name);
        let wide = b.width(&name, font);
        b.text(24.0, WIDTH - 24.0, mid, &name, font, PINK);
        b.rect((36.0 + wide, mid, WIDTH - 24.0, mid + 1.0), BORDER, 1.0);
    }
    for i in settings_of(s.tab) {
        let (name, about) = match i {
            PHONE if s.tab == PHONE_PAGE => ("set-phone-speed", "set-phone-speed-about"),
            ANALOG if s.chosen[ANALOG] == 1 => (
                ABOUT[i].0,
                match s.lab_state {
                    1 => "set-analog-no-plugin",
                    2 => "set-analog-no-keyboard",
                    3 => "set-analog-reading",
                    _ => "set-analog-waiting",
                },
            ),
            _ => ABOUT[i],
        };
        let top = top_on(s.tab, i) - s.scroll;
        if s.setting == i {
            b.rect((12.0, top - 2.0, WIDTH - 12.0, top + 68.0), ELEVATED, 1.0);
            b.rect((12.0, top - 2.0, 12.0 + RAIL, top + 68.0), PINK, 1.0);
        }
        // Letters as high as they are wide reach the line below at that size.
        let (head, small) = (b.font(HEAD_FACE, if b.faces.is_some() { 18.0 } else { 22.0 }), b.font(BODY_FACE, 16.0));
        b.text(24.0, WIDTH - 24.0, top + 9.0, &text(name), head, WHITE);
        b.text(24.0, WIDTH - 20.0, top + 28.0, &text(about), small, DIM);
        if i == LANG {
            language(b, s);
            continue;
        }
        let names: Vec<String> = choices(i).iter().filter(|_| i != DOT).map(|id| text(id)).collect();
        let n = choices(i).len();
        let font = b.shared_font(BODY_FACE, 17.0, names.iter().map(|name| (name.as_str(), 552.0 / n as f32 - 14.0)));
        for c in 0..n {
            let (r, under) = (down(choice_rect(i, c, n)), s.under == Some(Spot::Choice(i, c)));
            if i != DOT {
                b.button_in(r, &names[c], font, s.chosen[i] == c, under);
                continue;
            }
            let ([_, red, green, blue], k) = (DOTS[c].to_be_bytes(), b.k);
            let (x, y) = ((r.0 + r.2) / 2.0 * k, (r.1 + r.3) / 2.0 * k);
            if s.chosen[i] == c || under {
                b.c.disc(x, y, 13.5 * k, if s.chosen[i] == c { WHITE } else { DIM });
                b.c.disc(x, y, 11.5 * k, INK);
            }
            b.c.disc(x, y, 10.0 * k, (red, green, blue));
        }
    }
    for i in settings_of(s.tab).filter(|&i| is_slider(i)) {
        let (r, reset) = (down(slider_rect(i)), down(slider_reset_rect(i)));
        let mid = (r.1 + r.3) / 2.0;
        let x = r.0 + slider_at(i, s.values[i]) * (r.2 - r.0);
        b.rect((r.0, mid - 3.0, r.2, mid + 3.0), LILAC, 1.0);
        b.rect((r.0, mid - 3.0, x, mid + 3.0), PINK, 1.0);
        let k = b.k;
        b.c.disc(x * k, mid * k, 11.0 * k, IVORY);
        let (place, value) = ((r.2 + 12.0, r.1, reset.0 - 8.0, r.3), slider_text(i, s.values[i]));
        let number = b.shared_font(HEAD_FACE, 22.0, [(value.as_str(), place.2 - place.0)].into_iter());
        b.centred(place, &value, number, WHITE);
        b.button(reset, &tr!("slider-reset"), 17.0, false, s.under == Some(Spot::SliderReset(i)));
    }
}

/// The menu's language between its arrows, and which of them all it is.
fn language(b: &mut Brush, s: &Scene) {
    let Some(language) = s.languages.get(s.language) else { return };
    let down = |r: Rect| (r.0, r.1 - s.scroll, r.2, r.3 - s.scroll);
    let (r, arrows) = (down(language_rect(s.tab)), language_arrows(s.tab).map(down));
    b.rect(r, SURFACE, 1.0);
    b.outline(r, BORDER);
    for (n, a) in arrows.into_iter().enumerate() {
        let over = s.under == Some(Spot::Language(n == 0));
        if over {
            b.rect(a, HOVER, 1.0);
        }
        let (x, y, out) = ((a.0 + a.2) / 2.0, (a.1 + a.3) / 2.0, if n == 0 { -4.0 } else { 4.0 });
        b.line((x - out, y - 7.0), (x + out, y), 2.2, WHITE);
        b.line((x + out, y), (x - out, y + 7.0), 2.2, WHITE);
    }
    // Its name is in its own letters, which are the menu's once it is chosen.
    let place = (arrows[0].2, r.1, arrows[1].0, r.3);
    let font = b.shared_font(BODY_FACE, 18.0, [(language.name.as_str(), place.2 - place.0)].into_iter());
    b.centred(place, &language.name, font, WHITE);
    let font = b.font(BODY_FACE, 17.0);
    b.text(r.2 + 14.0, WIDTH - 24.0, (r.1 + r.3) / 2.0, &format!("{} / {}", s.language + 1, s.languages.len()), font, DIM);
}

fn footer(b: &mut Brush, s: &Scene) {
    let top = if s.tab == 0 { LIST.3 + 8.0 } else { settings_end(s.tab) };
    b.rect((0.0, top, width(s.tab), height(s.tab)), ELEVATED, 1.0);
    b.rect((0.0, top, width(s.tab), top + 1.0), BORDER, 1.0);
    let bottom = if s.tab == 0 { legend(b, width(s.tab)) } else { height(s.tab) };
    let changed = match s.under {
        Some(Spot::Bind(i) | Spot::Slot(i, _)) => s.binds.get(i).filter(|row| row.is_changed()),
        _ => None,
    };
    let default = changed.and_then(|row| Some((row, row.default.as_ref()?))).map(|(row, keys)| {
        let keys = if keys.is_empty() { tr!("key-none") } else { i18n::list(&keys.iter().map(|k| binds::key_text(k)).collect::<Vec<_>>()) };
        tr!("help-default", action = row.label.as_str(), keys = keys)
    });
    let help = match (s.waiting, s.under) {
        (Some(_), _) => tr!("help-waiting"),
        (_, Some(Spot::Default(_))) => tr!("help-to-default"),
        (_, Some(Spot::Unbind(_))) => tr!("help-unbind"),
        _ if s.tab == 0 => default.unwrap_or_else(|| tr!("help-keys")),
        _ if s.tab == super::LAB_TAB => tr!("help-lab"),
        _ => tr!("help-saved-at-once"),
    };
    let font = b.font(BODY_FACE, 17.0);
    let (text, also, ink) = match s.note.as_ref().filter(|_| s.waiting.is_none()) {
        Some(note) => (note.text.as_str(), note.also.as_deref(), IVORY),
        None => (help.as_str(), None, DIM),
    };
    // What else is on a new key stands out: the letters before that, spaces aside.
    let letters = |text: &str| text.chars().filter(|c| *c != ' ').count();
    let mut plain = also.map_or(usize::MAX, |_| letters(text));
    let text = [text].into_iter().chain(also).collect::<Vec<_>>().join(" ");
    let k = b.k;
    let lines = b.c.wrap_to(&text, font, (WIDTH - 48.0) * k, 2);
    let middle = (top + bottom) / 2.0;
    let first = middle - 11.0 * (lines.len() as f32 - 1.0);
    for (n, line) in lines.iter().enumerate() {
        let mid = first + 22.0 * n as f32;
        let at = line.char_indices().filter(|(_, c)| *c != ' ').nth(plain).map_or(line.len(), |(at, _)| at);
        let (start, rest) = line.split_at(at);
        plain -= letters(start).min(plain);
        b.text(24.0, WIDTH - 20.0, mid, start.trim_end(), font, ink);
        let x = 24.0 + b.width(start, font);
        b.text(x, WIDTH - 20.0, mid, rest, font, PINK);
    }
}

/// `text` from `x` on the line whose middle is `mid`; where it ends.
fn run(b: &mut Brush, x: f32, mid: f32, text: &str, font: Font, rgb: Rgb) -> f32 {
    b.text(x, CHANGES_WIDTH - 36.0, mid, text, font, rgb);
    x + b.width(text, font)
}

/// The key changes' cards.
fn cards(b: &mut Brush, s: &Scene) {
    let mut top = CHANGES_LIST.1 - s.scroll;
    for (i, card) in s.cards.iter().enumerate() {
        let high = card_height(card);
        if top + high > CHANGES_LIST.1 && top < CHANGES_LIST.3 {
            change_card(b, s, i, card, top);
        }
        top += high;
    }
}

fn change_card(b: &mut Brush, s: &Scene, i: usize, card: &Card, top: f32) {
    let (left, right) = (CHANGES_LIST.0, CHANGES_LIST.2 - 18.0);
    let (picked, custom) = (s.card == i, card.change.custom);
    let r = (left, top + 4.0, right, top + card_height(card) - 4.0);
    b.rect(r, if picked { SURFACE } else { ELEVATED }, 1.0);
    b.outline(r, BORDER);
    if picked {
        b.rect((left, r.1, left + RAIL, r.3), PINK, 1.0);
    }
    // What it is, and whose keys these are: a default that moved, or keys the player set.
    let (badge, fill) = if custom { (tr!("changes-badge-yours"), GOLD) } else { (tr!("changes-badge-default"), DIM) };
    let small_head = b.font(HEAD_FACE, 16.0);
    let wide = b.width(&badge, small_head) + 22.0;
    let badge_rect = (right - 14.0 - wide, top + 16.0, right - 14.0, top + 40.0);
    b.rect(badge_rect, fill, 1.0);
    b.centred(badge_rect, &badge, small_head, INK);
    let head = b.font(HEAD_FACE, 23.0);
    b.text(left + 18.0, badge_rect.0 - 12.0, top + 28.0, &card.change.title, head, WHITE);
    let (body, key, mark) = (b.font(BODY_FACE, 18.0), b.key_font(HEAD_FACE, 19.0), b.font(MARK_FACE, 18.0));
    for (n, row) in card.rows.iter().enumerate() {
        let mid = top + CARD_TOP + CARD_ROW * n as f32 + 13.0;
        let mut x = run(b, left + 18.0, mid, &tr!("changes-action", action = row.label.as_str()), body, DIM) + 10.0;
        if custom {
            x = run(b, x, mid, &tr!("changes-yours"), body, DIM) + 6.0;
            x = run(b, x, mid, &row.yours, key, GOLD) + 8.0;
            x = run(b, x, mid, &tr!("changes-old-default", key = row.old.as_str()), body, DIM) + 10.0;
        } else {
            x = run(b, x, mid, &row.old, key, IVORY) + 10.0;
        }
        x = run(b, x, mid, "\u{2192}", mark, PINK) + 10.0;
        run(b, x, mid, &row.new, key, WHITE);
    }
    let small = b.font(BODY_FACE, 17.0);
    let why_top = top + CARD_TOP + CARD_ROW * card.rows.len() as f32 + 8.0;
    let k = b.k;
    let lines = b.c.wrap_to(&card.change.why, small, (right - left - 36.0) * k, 3);
    for (n, line) in lines.iter().enumerate() {
        b.text(left + 18.0, right - 18.0, why_top + 10.5 + 21.0 * n as f32, line, small, IVORY);
    }
    if let Some(also) = &card.also {
        b.text(left + 18.0, right - 18.0, why_top + CARD_WHY + 11.0, also, small, PINK);
    }
    let one = card.rows.first().filter(|_| card.rows.len() == 1);
    let (new, keep) = match one {
        Some(row) => (tr!("changes-use-new", key = row.new.as_str()), tr!("changes-keep", key = if custom { row.yours.as_str() } else { row.old.as_str() })),
        None => (tr!("changes-use-new-all"), if custom { tr!("changes-keep-yours") } else { tr!("changes-keep-old") }),
    };
    let [new_rect, keep_rect] = card_choices(card, top);
    for (r, text, yes) in [(new_rect, new, true), (keep_rect, keep, false)] {
        let font = b.font(BODY_FACE, 17.0);
        let text = b.c.fitted(&text, font, (r.2 - r.0 - 12.0) * k);
        b.button(r, &text, 17.0, card.new == yes, s.under == Some(Spot::Pick(i, yes)));
    }
}

/// The key changes page around its cards: what it is about above them, the answers below.
fn around_cards(b: &mut Brush, s: &Scene) {
    let n = s.cards.len();
    let (head, small) = (b.font(HEAD_FACE, 24.0), b.font(BODY_FACE, 17.0));
    let title = tr!("changes-title", count = n);
    b.text(24.0, CHANGES_WIDTH - 24.0, 84.0, &title, head, WHITE);
    let intro = tr!("changes-intro");
    let k = b.k;
    for (i, line) in b.c.wrap_to(&intro, small, (CHANGES_WIDTH - 48.0) * k, 2).iter().enumerate() {
        b.text(24.0, CHANGES_WIDTH - 24.0, 112.0 + 21.0 * i as f32, line, small, DIM);
    }
    let top = CHANGES_LIST.3 + 6.0;
    b.rect((0.0, top, CHANGES_WIDTH, HEIGHT), ELEVATED, 1.0);
    b.rect((0.0, top, CHANGES_WIDTH, top + 1.0), BORDER, 1.0);
    let end = CHANGES_ANSWERS[1].0 - 16.0;
    let (text, ink) = match (&s.note, s.under) {
        (Some(note), _) => (note.text.clone(), IVORY),
        (None, Some(Spot::Apply)) => (tr!("changes-apply-help"), DIM),
        _ => (tr!("changes-later-help"), DIM),
    };
    let lines = b.c.wrap_to(&text, small, (end - 24.0) * k, 3);
    let middle = (top + HEIGHT) / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let mid = middle - 10.5 * (lines.len() as f32 - 1.0) + 21.0 * i as f32;
        b.text(24.0, end, mid, line, small, ink);
    }
    let (apply, later) = (s.card == n || s.under == Some(Spot::Apply), s.card == n + 1 || s.under == Some(Spot::Later));
    b.button(CHANGES_ANSWERS[1], &tr!("changes-later"), 19.0, false, later);
    b.button(CHANGES_ANSWERS[0], &tr!("changes-apply"), 19.0, true, apply);
    if apply {
        b.outline(CHANGES_ANSWERS[0], WHITE);
    }
}

/// The warning about the game's own input options: a red band, what is off its default, where to change it, OK.
fn warning(b: &mut Brush, s: &Scene) {
    let k = b.k;
    let (huge, head, body, small) = (b.font(HEAD_FACE, 34.0), b.font(HEAD_FACE, 21.0), b.font(BODY_FACE, 18.0), b.font(BODY_FACE, 17.0));
    b.rect((0.0, 58.0, CHANGES_WIDTH, 150.0), DANGER, 0.85);
    b.centred((0.0, 62.0, CHANGES_WIDTH, 104.0), &tr!("warning-head"), huge, WHITE);
    let n = s.warned.len();
    let sub = if s.warned.iter().any(|u| u.ours) {
        tr!("warning-ours", count = n)
    } else {
        tr!("warning-game", count = n)
    };
    b.centred((0.0, 106.0, CHANGES_WIDTH, 146.0), &sub, body, WHITE);
    let mut y = 182.0;
    let bottom = CHANGES_LIST.3 - 10.0;
    for (i, u) in s.warned.iter().enumerate() {
        let lines = b.c.wrap(&text(u.help), small, (CHANGES_WIDTH - 80.0) * k);
        if y + 32.0 + 21.0 * lines.len() as f32 > bottom {
            #[cfg(test)]
            cuts::note(40.0, 0.0, u.name);
            let more = n - i;
            b.text(40.0, CHANGES_WIDTH - 24.0, y, &tr!("and-more", count = more), small, DIM);
            break;
        }
        b.text(40.0, 430.0, y, &text(u.name), head, WHITE);
        let was = run(b, 440.0, y, &u.value.text(), head, PINK);
        run(b, was + 12.0, y, &tr!("warning-default", value = u.default.text()), small, DIM);
        y += 26.0;
        for line in &lines {
            b.text(40.0, CHANGES_WIDTH - 40.0, y, line, small, IVORY);
            y += 21.0;
        }
        y += 18.0;
    }
    let top = CHANGES_LIST.3 + 6.0;
    b.rect((0.0, top, CHANGES_WIDTH, HEIGHT), ELEVATED, 1.0);
    b.rect((0.0, top, CHANGES_WIDTH, top + 1.0), BORDER, 1.0);
    b.text(24.0, WARN_OK.0 - 16.0, (top + HEIGHT) / 2.0, &tr!("warning-comes-back"), small, DIM);
    let on = s.under == Some(Spot::Later);
    b.button(WARN_OK, &tr!("warning-ok"), 19.0, true, on);
    if on {
        b.outline(WARN_OK, WHITE);
    }
}

/// The line under the help that is always there: the buttons and the colour. Where it begins.
fn legend(b: &mut Brush, wide: f32) -> f32 {
    let top = HEIGHT - 30.0;
    let mid = top + 15.0;
    b.rect((0.0, top, wide, top + 1.0), BORDER, 1.0);
    let font = b.font(BODY_FACE, 17.0);
    let mut x = 24.0;
    for (what, does) in [(tr!("legend-left"), tr!("legend-left-does")), (tr!("legend-right"), tr!("legend-right-does"))] {
        b.text(x, WIDTH, mid, &what, font, PINK);
        x += b.width(&what, font) + 7.0;
        b.text(x, WIDTH, mid, &does, font, IVORY);
        x += b.width(&does, font) + 26.0;
    }
    let text = tr!("legend-not-default");
    #[cfg(test)]
    let used = x;
    let x = WIDTH - 24.0 - b.width(&text, font);
    #[cfg(test)]
    if used - 26.0 > x - 30.0 {
        cuts::note(x, mid, &text);
    }
    b.rect((x - 24.0, mid - 8.0, x - 8.0, mid + 8.0), GOLD, 1.0);
    b.text(x, WIDTH, mid, &text, font, IVORY);
    top
}

fn dialog(b: &mut Brush, r: &Removal, wide: f32) {
    b.rect((0.0, 58.0, wide, HEIGHT), INK, 0.6);
    b.rect(DIALOG, ELEVATED, 1.0);
    b.outline(DIALOG, LILAC);
    b.rect((DIALOG.0, DIALOG.1, DIALOG.0 + RAIL, DIALOG.3), PINK, 1.0);
    let keys = match r.key {
        Some(n) => &r.row.keys[n..=n],
        None => r.row.loses(),
    };
    let keys = i18n::list(&keys.iter().map(|k| binds::cap_text(k)).collect::<Vec<_>>());
    let middle = |b: &mut Brush, y: f32, text: &str, font: Font, rgb: Rgb| {
        let text = b.c.fitted(text, font, (DIALOG.2 - DIALOG.0 - 32.0) * b.k);
        b.centred((DIALOG.0, y - 16.0, DIALOG.2, y + 16.0), &text, font, rgb);
    };
    let (head, body) = (b.font(HEAD_FACE, 26.0), b.font(BODY_FACE, 19.0));
    middle(b, 372.0, &tr!("remove-question", keys = keys), head, WHITE);
    middle(b, 412.0, &r.row.label, body, IVORY);
    for (rect, text, yes) in [(ANSWERS[0], tr!("remove-yes"), true), (ANSWERS[1], tr!("remove-no"), false)] {
        b.button(rect, &text, 19.0, r.yes == yes, false);
        b.outline(rect, LILAC);
    }
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct GdiSize {
    cx: i32,
    cy: i32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(
        hdc: *mut c_void,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
    fn GdiFlush() -> i32;
}

const TRANSPARENT: i32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const DEFAULT_CHARSET: u32 = 1;

pub(super) type Font = (&'static str, u32, i32);

/// A DIB section to paint on: shapes into its pixels, text with GDI as it
/// comes (GDI leaves the alpha byte of the pixels it touched at 0, which
/// [`Canvas::finish`] makes solid).
pub(super) struct Canvas {
    dc: *mut c_void,
    bitmap: *mut c_void,
    old: *mut c_void,
    bits: *mut u8,
    w: i32,
    h: i32,
    fonts: HashMap<Font, *mut c_void>,
}

impl Canvas {
    pub(super) fn new(w: u32, h: u32) -> Option<Canvas> {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: size_of::<BitmapInfoHeader>() as u32,
                width: w as i32,
                height: -(h as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        // SAFETY: a DC and a DIB section of our own, released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas { dc, bitmap, old, bits: bits.cast(), w: w as i32, h: h as i32, fonts: HashMap::new() })
        }
    }

    pub(super) fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section's pixels, 4 bytes each, ours while the canvas lives; GDI's
        // drawing so far is finished first.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    fn font(&mut self, (face, px, weight): Font) -> *mut c_void {
        *self.fonts.entry((face, px, weight)).or_insert_with(|| {
            let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
            // SAFETY: a font of our own, deleted in `drop`.
            unsafe { CreateFontW(-(px as i32), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, name.as_ptr()) }
        })
    }

    pub(super) fn width(&mut self, text: &str, font: Font) -> f32 {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut size = GdiSize { cx: 0, cy: 0 };
        // SAFETY: our DC and font; the text and size are ours.
        unsafe {
            SelectObject(self.dc, f);
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
        }
        size.cx as f32
    }

    /// Text at `x` with its middle at `mid`.
    pub(super) fn text(&mut self, x: f32, mid: f32, text: &str, font: Font, (r, g, b): Rgb) {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let top = mid - font.1 as f32 * middle_of(font.0);
        // SAFETY: our DC and font; the text is ours.
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
            TextOutW(self.dc, x.round() as i32, top.round() as i32, wide.as_ptr(), wide.len() as i32);
        }
    }

    /// `text` cut with "…" to fit `room`.
    fn fitted(&mut self, text: &str, font: Font, room: f32) -> String {
        if self.width(text, font) <= room {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
            if self.width(&cut, font) <= room {
                return cut;
            }
        }
        String::new()
    }

    /// `text` broken into lines no wider than `room`.
    pub(super) fn wrap(&mut self, text: &str, font: Font, room: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for (piece, space) in pieces(text) {
            if let Some(last) = lines.last_mut() {
                let next = format!("{last}{}{piece}", if space { " " } else { "" });
                if self.width(&next, font) <= room {
                    *last = next;
                    continue;
                }
            }
            lines.push(piece.to_owned());
        }
        lines
    }

    /// The same in `most` lines: what is left of a longer text is on the last one, too long for it, to be cut there.
    fn wrap_to(&mut self, text: &str, font: Font, room: f32, most: usize) -> Vec<String> {
        let mut lines = self.wrap(text, font, room);
        if lines.len() > most {
            let rest = lines.split_off(most - 1).join(" ");
            lines.push(rest);
        }
        lines
    }

    /// The whole canvas in Congac Graphite, a faint lift at the top to the ground below.
    pub(super) fn background(&mut self) {
        let (w, h) = (self.w as usize, self.h as usize);
        for (y, row) in self.px().chunks_exact_mut(w * 4).enumerate() {
            let (r, g, b) = mix_rgb(GROUND_TOP, GROUND, y as f32 / h as f32);
            for p in row.chunks_exact_mut(4) {
                p.copy_from_slice(&[b, g, r, (SOLID * 255.0) as u8]);
            }
        }
    }

    /// `rgb` over pixel `(x, y)` by `a`; `solid`: the pixel becomes as solid as that much of it.
    fn put(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, (r, g, b): Rgb, a: f32, solid: bool) {
        if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = (y * w + x) as usize * 4;
        let p = &mut px[i..i + 4];
        p[0] = mix(p[0], b, a);
        p[1] = mix(p[1], g, a);
        p[2] = mix(p[2], r, a);
        if solid {
            let old = if p[3] == 0 { 255.0 } else { f32::from(p[3]) };
            p[3] = (old + (255.0 - old) * a).round().clamp(1.0, 255.0) as u8;
        }
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgb: Rgb, a: f32, solid: bool) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, rgb, a * cx * cy, solid);
            }
        }
    }

    fn outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, rgb: Rgb, a: f32) {
        self.rect(x0, y0, x1, y0 + t, rgb, a, true);
        self.rect(x0, y1 - t, x1, y1, rgb, a, true);
        self.rect(x0, y0 + t, x0 + t, y1 - t, rgb, a, true);
        self.rect(x1 - t, y0 + t, x1, y1 - t, rgb, a, true);
    }

    /// A shape by its signed distance (negative inside) over its box, smoothed at the edge.
    pub(super) fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), rgb: Rgb, a: f32, solid: bool, d: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32 - 1).max(0)..(y1.ceil() as i32 + 1).min(h) {
            for x in (x0.floor() as i32 - 1).max(0)..(x1.ceil() as i32 + 1).min(w) {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    Self::put(px, w, h, x, y, rgb, a * cover, solid);
                }
            }
        }
    }

    /// A box with round corners.
    fn round(&mut self, r: (f32, f32, f32, f32), round: f32, rgb: Rgb, a: f32) {
        self.shape(r, rgb, a, true, |x, y| {
            let (dx, dy) = ((r.0 - x).max(x - r.2) + round, (r.1 - y).max(y - r.3) + round);
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
        });
    }

    /// Closed outlines, their 0 at `at`.
    fn fill(&mut self, outlines: &[Vec<(f32, f32)>], at: (f32, f32), rgb: Rgb) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        key_picture::cover(outlines, at, |x, y, much| Self::put(px, w, h, x, y, rgb, much, true));
    }

    pub(super) fn disc(&mut self, cx: f32, cy: f32, r: f32, rgb: Rgb) {
        self.shape((cx - r, cy - r, cx + r, cy + r), rgb, 1.0, true, |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r);
    }

    fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), t: f32, rgb: Rgb) {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (ax.min(bx) - r, ay.min(by) - r, ax.max(bx) + r, ay.max(by) + r);
        self.shape(b, rgb, 1.0, true, |px, py| {
            let s = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            ((px - ax - s * dx).powi(2) + (py - ay - s * dy).powi(2)).sqrt() - r
        });
    }

    /// The pixels as [`Picture`] has them: GDI's letters (alpha left at 0) made solid.
    pub(super) fn finish(mut self) -> Vec<[u8; 4]> {
        let times = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
        let solid = |a: u8| if a == 0 { 255 } else { a };
        self.px().chunks_exact(4).map(|p| (p, solid(p[3]))).map(|(p, a)| [times(p[0], a), times(p[1], a), times(p[2], a), a]).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: objects created by `new` and `font`, deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            for &f in self.fonts.values() {
                DeleteObject(f);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// The pieces of `text` that stay whole on a line, and whether a space is before each. A line ends at a space (not at
/// one that says it is no end), and in Chinese and Japanese, which have none, beside any character but those that may
/// not begin or end one. Korean has spaces.
pub(super) fn pieces(text: &str) -> Vec<(&str, bool)> {
    /// May not begin a line.
    const CLOSING: &str = "、。，．・：；？！）］｝〉》」』】〕”’…ーぁぃぅぇぉっゃゅょァィゥェォッャュョ々,.:;?!)]}%";
    /// May not end one.
    const OPENING: &str = "（［｛〈《「『【〔“‘([{";
    let one = |c: char| matches!(c, '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}');
    let mut out = Vec::new();
    for word in text.split([' ', '\n']).filter(|w| !w.is_empty()) {
        let (mut start, mut before) = (0, None);
        for (at, c) in word.char_indices() {
            if let Some(b) = before
                && (one(b) || one(c))
                && !CLOSING.contains(c)
                && !OPENING.contains(b)
            {
                out.push((&word[start..at], start == 0));
                start = at;
            }
            before = Some(c);
        }
        out.push((&word[start..], start == 0));
    }
    out
}

/// Whether the menu's font is here: another one in its place has other widths.
#[cfg(test)]
pub(super) fn has_its_fonts() -> bool {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetTextFaceW(hdc: *mut c_void, count: i32, name: *mut u16) -> i32;
    }
    let mut c = Canvas::new(8, 8).unwrap();
    c.width("x", (BODY_FACE, 20, 400));
    let mut name = [0u16; 64];
    // SAFETY: our DC, and a buffer of the length given.
    let len = unsafe { GetTextFaceW(c.dc, 64, name.as_mut_ptr()) };
    String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize]) == BODY_FACE
}

/// What did not fit where it was painted, for the tests: its place and its text.
#[cfg(test)]
pub(super) mod cuts {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    thread_local!(static CUTS: RefCell<BTreeMap<(i32, i32), String>> = const { RefCell::new(BTreeMap::new()) });

    pub(super) fn note(x: f32, y: f32, text: &str) {
        CUTS.with_borrow_mut(|c| c.insert((x as i32, y as i32), text.to_owned()));
    }

    /// Those of this thread since the last call.
    pub(in super::super) fn take() -> BTreeMap<(i32, i32), String> {
        CUTS.take()
    }
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (mix(a.0, b.0, t), mix(a.1, b.1, t), mix(a.2, b.2, t))
}
