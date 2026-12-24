//! Where everything of the panel goes. The full panel is laid out in the
//! units of the picture it was made after (1024 across, the panel from 5 to
//! 1020), each element where it was measured there; a part that is hidden
//! or folded closes up the space it had. What comes out is a list of
//! drawing steps ([`Cmd`]) and the places of what the shader draws itself
//! (the ground, the bars, the graph, the state's dot): the steps are drawn
//! again only when they changed.

use super::canvas::Canvas;
use super::config::{Config, Corner, Mode, SECTIONS};
use super::snapshot::{Section, Snapshot, State, Tone};
use super::text::{Align, Face, Letters, Style, style};

pub(super) const WHITE: [u8; 3] = [255, 255, 255];
const LABEL: [u8; 3] = [214, 216, 220];
const UNIT: [u8; 3] = [203, 204, 209];
const FRAME: [u8; 3] = [206, 207, 211];
const QUIET: [u8; 3] = [133, 135, 145];
pub(super) const LIVE: [u8; 3] = [96, 246, 206];
const WARN: [u8; 3] = [255, 181, 71];
const BAD: [u8; 3] = [255, 64, 92];
const RULE: [u8; 3] = [225, 227, 231];
pub(super) const GROUND: [u8; 3] = [9, 10, 13];

/// A unit's size in the output's pixels at a scale of 100% and 1440 lines:
/// the panel, 1015 units wide, is 400 pixels.
const PIXELS: f32 = 400.0 / 1015.0;
/// The panel's edge in the picture's units.
const EDGE: f32 = 5.0;
const WIDE: f32 = 1015.0;
const COMPACT_WIDE: f32 = 712.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Icon {
    Chip,
    Screen,
    Memory,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    Text { style: Style, at: (f32, f32), align: Align, colour: [u8; 3], text: String },
    Rect { area: [f32; 4], colour: [u8; 3], alpha: f32 },
    Round { area: [f32; 4], radius: f32, border: Option<f32>, colour: [u8; 3], alpha: f32 },
    Slash { left: f32, top: f32, bottom: f32, wide: f32, lean: f32, colour: [u8; 3] },
    Icon { icon: Icon, at: (f32, f32), unit: f32 },
}

/// What a place on the panel does while it is being edited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Header,
    Resize,
    Mode(Mode),
    Collapse,
    Expand,
    Fold(&'static str),
    Opacity(i32),
    Scale(i32),
    Corner(Corner),
    Pin,
    Seconds,
    Done,
    ResetLayout,
    ResetStatistics,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bar {
    pub area: [f32; 4],
    /// How full, 0 to 1.
    pub fill: f32,
    pub colour: [u8; 3],
}

/// A drawn panel: all places in pixels of its picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Scene {
    pub size: (u32, u32),
    pub cmds: Vec<Cmd>,
    /// The ground, which the panel is placed by.
    pub panel: [f32; 4],
    pub radius: f32,
    /// How much of the ground's opacity this mode takes, and of its edge.
    pub ground: f32,
    pub edge: f32,
    pub bars: Vec<Bar>,
    pub graph: Option<[f32; 4]>,
    /// The state's dot: its middle, radius and colour.
    pub dot: Option<([f32; 3], [u8; 3])>,
    pub hits: Vec<(Hit, [f32; 4])>,
    pub unit: f32,
    /// Lines of the detailed column that did not fit.
    pub hidden_lines: usize,
}

pub(super) struct Look<'a> {
    pub config: &'a Config,
    pub output: (u32, u32),
    /// The screen's size of text over the usual (its DPI over 96, times how
    /// much the window stretches the picture).
    pub dpi: f32,
    /// How much narrower to draw where the window widens the picture.
    pub squeeze: f32,
    pub editing: bool,
    /// Lines the detailed column is scrolled by.
    pub scroll: usize,
}

/// The size of a unit for an output: at 1440 lines the panel is as designed,
/// it follows larger ones, and on smaller ones shrinks less than they do so
/// that it can still be read.
pub(super) fn unit(output_height: u32, dpi: f32, scale: u32) -> f32 {
    let lines = output_height as f32 / 1440.0;
    let by_lines = if lines < 1.0 { lines.powf(0.62) } else { lines };
    PIXELS * by_lines.max(dpi) * scale as f32 / 100.0
}

struct Page<'a> {
    letters: &'a Letters,
    look: &'a Look<'a>,
    /// Pixels to a unit, down and across.
    k: f32,
    kx: f32,
    /// The picture's place at the page's left and top edge, in units.
    left: f32,
    top: f32,
    scene: Scene,
}

pub(super) fn scene(letters: &Letters, look: &Look, s: &Snapshot) -> Scene {
    let c = look.config;
    let mut k = unit(look.output.1, look.dpi, c.scale);
    // A panel larger than the output is drawn as large as fits.
    for _ in 0..4 {
        let made = at(letters, look, s, k);
        let (w, h) = (made.size.0 as f32, made.size.1 as f32);
        let room = (look.output.0 as f32 - 16.0, look.output.1 as f32 - 16.0);
        let over = (w / room.0.max(64.0)).max(h / room.1.max(64.0));
        if over <= 1.0 {
            return made;
        }
        k /= over * 1.004;
    }
    at(letters, look, s, k)
}

fn at(letters: &Letters, look: &Look, s: &Snapshot, k: f32) -> Scene {
    let mut p = Page { letters, look, k, kx: k * look.squeeze, left: EDGE, top: EDGE, scene: Scene::default() };
    p.scene.unit = k;
    let (wide, high) = match look.config.mode {
        Mode::Full => p.full(s),
        Mode::Compact => p.compact(s),
        Mode::Mini => p.mini(s),
        Mode::Fps => p.fps_only(s),
        Mode::Advanced => p.advanced(s),
    };
    p.scene.panel = [0.0, 0.0, (wide * p.kx).round(), (high * k).round()];
    if look.editing {
        p.tools(wide, high);
    }
    // The picture holds the panel and, while it is edited, the tools beside it.
    let (mut l, mut t, mut r, mut b) = (0.0f32, 0.0f32, p.scene.panel[2], p.scene.panel[3]);
    for (_, a) in &p.scene.hits {
        (l, t, r, b) = (l.min(a[0]), t.min(a[1]), r.max(a[2]), b.max(a[3]));
    }
    let (dx, dy) = ((-l).ceil(), (-t).ceil());
    p.scene.shift(dx, dy);
    p.scene.size = (((r + dx).ceil() as u32).max(1), ((b + dy).ceil() as u32).max(1));
    p.scene
}

impl Scene {
    fn shift(&mut self, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let area = |a: &mut [f32; 4]| {
            for (v, d) in a.iter_mut().zip([dx, dy, dx, dy]) {
                *v += d;
            }
        };
        for c in &mut self.cmds {
            match c {
                Cmd::Text { at, .. } | Cmd::Icon { at, .. } => (at.0, at.1) = (at.0 + dx, at.1 + dy),
                Cmd::Rect { area: a, .. } | Cmd::Round { area: a, .. } => area(a),
                Cmd::Slash { left, top, bottom, .. } => (*left, *top, *bottom) = (*left + dx, *top + dy, *bottom + dy),
            }
        }
        area(&mut self.panel);
        self.bars.iter_mut().for_each(|b| area(&mut b.area));
        self.hits.iter_mut().for_each(|h| area(&mut h.1));
        self.graph.iter_mut().for_each(area);
        if let Some((d, _)) = &mut self.dot {
            (d[0], d[1]) = (d[0] + dx, d[1] + dy);
        }
    }

    /// Draws the steps: premultiplied RGBA, clear where nothing is.
    pub(super) fn paint(&self, letters: &mut Letters, squeeze: f32) -> Canvas {
        let mut c = Canvas::new(self.size.0, self.size.1);
        for cmd in &self.cmds {
            match cmd {
                Cmd::Text { style, at, align, colour, text } => {
                    letters.draw(&mut c, *style, squeeze, *at, *align, *colour, text);
                }
                Cmd::Rect { area, colour, alpha } => c.rect(*area, *colour, *alpha),
                Cmd::Round { area, radius, border, colour, alpha } => c.round(*area, *radius, *border, *colour, *alpha),
                Cmd::Slash { left, top, bottom, wide, lean, colour } => c.slash(*left, *top, *bottom, *wide, *lean, *colour),
                Cmd::Icon { icon, at, unit } => draw_icon(&mut c, *icon, *at, *unit),
            }
        }
        c
    }
}

fn draw_icon(c: &mut Canvas, icon: Icon, (x, y): (f32, f32), k: f32) {
    let ink = [222, 224, 228];
    let line = (3.4 * k).max(1.0);
    let mut rect = |l: f32, t: f32, r: f32, b: f32| c.rect([x + l * k, y + t * k, x + r * k, y + b * k], ink, 1.0);
    match icon {
        // From 47,680 to 84,715: a square with three pins on each side.
        Icon::Chip => {
            for at in [10.0, 17.0, 24.0] {
                rect(at, 0.0, at + 3.2, 5.0);
                rect(at, 30.0, at + 3.2, 35.0);
                rect(0.0, at - 0.6, 5.5, at + 2.4);
                rect(31.5, at - 0.6, 37.0, at + 2.4);
            }
            c.round([x + 5.0 * k, y + 4.0 * k, x + 32.0 * k, y + 31.0 * k], 4.0 * k, Some(line), ink, 1.0);
        }
        // From 46,876 to 89,912.
        Icon::Screen => {
            rect(11.0, 32.5, 33.0, 36.0);
            c.round([x + 0.5 * k, y, x + 43.0 * k, y + 29.0 * k], 4.0 * k, Some(line), ink, 1.0);
        }
        // From 44,1201 to 91,1227.
        Icon::Memory => {
            for at in [3.5, 10.0, 16.0, 22.0, 28.0, 34.0, 39.5] {
                rect(at, 21.5, at + 3.4, 25.5);
            }
            for at in [10.0, 15.7, 22.3, 31.0] {
                rect(at, 10.8, at + 4.2, 14.2);
            }
            c.round([x, y + 0.5 * k, x + 47.0 * k, y + 22.0 * k], 2.5 * k, Some(line), ink, 1.0);
        }
    }
}

const fn number(cap: f32) -> Style {
    style(Face::Bold, cap, 0.055)
}

fn tone(t: Tone, accent: [u8; 3]) -> [u8; 3] {
    match t {
        Tone::Plain => WHITE,
        Tone::On => LIVE,
        Tone::Off => QUIET,
        Tone::Warn => WARN,
        Tone::Bad => BAD,
        Tone::Accent => accent,
    }
}

fn figure(v: Option<f32>, digits: usize) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{v:.digits$}"),
        _ => "N/A".into(),
    }
}

/// A time in the room of four figures.
fn time(v: Option<f32>) -> String {
    figure(v, if v.is_some_and(|v| v >= 1000.0) { 0 } else { 1 })
}

fn rate(v: Option<f32>) -> String {
    figure(v, 0)
}

pub(super) fn gib(bytes: u64) -> f32 {
    (bytes as f64 / (1u64 << 30) as f64) as f32
}

impl Page<'_> {
    fn x(&self, v: f32) -> f32 {
        (v - self.left) * self.kx
    }

    fn y(&self, v: f32) -> f32 {
        (v - self.top) * self.k
    }

    fn area(&self, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
        [self.x(l), self.y(t), self.x(r), self.y(b)]
    }

    fn styled(&self, s: Style) -> Style {
        Style { cap: s.cap * self.k * self.look.config.font as f32 / 100.0, ..s }
    }

    fn text(&mut self, s: Style, x: f32, baseline: f32, align: Align, colour: [u8; 3], text: impl Into<String>) {
        let (style, at) = (self.styled(s), (self.x(x), self.y(baseline)));
        self.scene.cmds.push(Cmd::Text { style, at, align, colour, text: text.into() });
    }

    /// A text's width in units.
    fn width(&self, s: Style, text: &str) -> f32 {
        self.letters.width(self.styled(s), self.look.squeeze, text) / self.kx
    }

    /// A rule across: on whole pixels, dimmer where it is thinner than one.
    fn rule(&mut self, l: f32, r: f32, y: f32, thick: f32, colour: [u8; 3]) {
        let (top, px) = (self.y(y).round(), thick * self.k);
        let high = px.round().max(1.0);
        let area = [self.x(l), top, self.x(r), top + high];
        self.scene.cmds.push(Cmd::Rect { area, colour, alpha: (px / high).clamp(0.25, 1.0) });
    }

    fn upright(&mut self, x: f32, t: f32, b: f32, thick: f32, colour: [u8; 3]) {
        let (left, px) = (self.x(x).round(), thick * self.kx);
        let wide = px.round().max(1.0);
        let area = [left, self.y(t), left + wide, self.y(b)];
        self.scene.cmds.push(Cmd::Rect { area, colour, alpha: (px / wide).clamp(0.25, 1.0) });
    }

    fn bar(&mut self, area: [f32; 4], fill: f32, colour: [u8; 3]) {
        let [l, t, r, b] = self.area(area);
        let area = [l.round(), t.round(), r.round(), b.round().max(t.round() + 2.0)];
        self.scene.bars.push(Bar { area, fill: if fill.is_finite() { fill.clamp(0.0, 1.0) } else { 0.0 }, colour });
    }

    fn hit(&mut self, hit: Hit, area: [f32; 4]) {
        let area = self.area(area);
        self.scene.hits.push((hit, area));
    }

    /// What was at `from` in the picture goes to `to` in this page.
    fn put(&mut self, from: f32, to: f32) {
        self.top = from - to;
    }

    /// The name, the state and the key, over `right` at the right.
    fn header(&mut self, s: &Snapshot, right: f32) {
        let accent = self.look.config.accent;
        for left in [40.6, 58.2, 75.7] {
            let (l, t, b) = (self.x(left), self.y(26.0), self.y(62.2));
            self.scene.cmds.push(Cmd::Slash { left: l, top: t, bottom: b, wide: 11.6 * self.kx, lean: 23.3 * self.kx, colour: accent });
        }
        self.text(style(Face::Logo, 35.5, -0.007), 121.0, 62.3, Align::Left, WHITE, "COGNAC");
        let end = right - 29.0;
        let compact = self.look.config.mode == Mode::Compact;
        if self.look.editing {
            // The key's box gives way to the buttons that fold and unfold.
            for (i, (hit, sign)) in [(Hit::Collapse, "–"), (Hit::Expand, "+")].into_iter().enumerate() {
                let l = end - 138.0 + 74.0 * i as f32;
                self.boxed([l, 20.0, l + 64.0, 69.0], hit, sign, false);
            }
            self.hit(Hit::Header, [EDGE, EDGE, end - 146.0, 84.0]);
        } else if !compact {
            let area = self.area([end - 74.0, 21.0, end, 67.5]);
            self.scene.cmds.push(Cmd::Round { area, radius: 7.0 * self.k, border: Some((2.6 * self.k).max(1.0)), colour: [208, 210, 214], alpha: 0.95 });
            self.text(style(Face::Bold, 23.0, 0.084), end - 37.0, 56.0, Align::Middle, WHITE, s.key.clone());
        }
        let (word, colour) = match s.state {
            State::Live => ("LIVE", LIVE),
            State::Paused => ("PAUSED", WARN),
            State::Waiting => ("WAITING", QUIET),
            State::Error => ("ERROR", BAD),
        };
        if !self.look.editing {
            let st = style(Face::Bold, 21.5, 0.087);
            let right = if compact { end } else { end - 112.0 };
            let w = self.width(st, word);
            self.text(st, right, 55.0, Align::Right, WHITE, word);
            let at = [self.x(right - w - 27.5), self.y(44.5), 9.6 * self.k];
            self.scene.dot = Some((at, colour));
        }
        self.rule(34.0, end, 85.0, 2.3, RULE);
    }

    /// The frame rate and the frame's time; returns the height it took.
    fn rates(&mut self, s: &Snapshot) {
        let c = self.look.config;
        if c.shows("fps") {
            let big = style(Face::Heavy, 118.0, -0.124);
            let text = rate(s.fps);
            let w = self.width(big, &text);
            let two = self.width(big, "16");
            // Two figures lie as in the picture; fewer or more keep the gap behind them.
            self.text(big, 50.0, 233.5, Align::Left, WHITE, text);
            let after = 50.0 + w + (274.0 - 50.0 - two).max(24.0);
            self.text(style(Face::Bold, 43.5, 0.062), after, 198.0, Align::Left, c.accent, "FPS");
            if let Some((shown, name)) = &s.generated {
                let text = format!("{} SHOWN · {name}", rate(*shown));
                self.text(style(Face::Text, 17.0, 0.10), after, 230.0, Align::Left, QUIET, text);
            }
        }
        if c.shows("fps") && c.shows("frame_time") {
            self.upright(552.0, 125.0, 218.0, 2.2, [137, 138, 147]);
        }
        if c.shows("frame_time") {
            self.text(style(Face::Text, 36.5, -0.074), 986.0, 170.0, Align::Right, UNIT, "ms");
            self.text(style(Face::Heavy, 57.5, -0.018), 903.0, 173.0, Align::Right, WHITE, time(s.ms));
            self.text(style(Face::Medium, 22.0, 0.20), 972.0, 214.5, Align::Right, FRAME, "FRAME TIME");
        }
    }

    fn lows(&mut self, s: &Snapshot) {
        let c = self.look.config;
        let (one, tenth) = (c.shows("low_1"), c.shows("low_01"));
        let label = style(Face::Text, 22.0, 0.086);
        let value = style(Face::Bold, 28.5, 0.09);
        if one {
            self.text(label, 141.0, 283.0, Align::Left, LABEL, "1% LOW");
            self.text(value, 407.0, 285.0, Align::Right, WHITE, figure(s.low_1, 1));
        }
        if one && tenth {
            self.upright(495.0, 253.0, 290.0, 2.0, [122, 123, 128]);
        }
        if tenth {
            self.text(label, 581.0, 283.0, Align::Left, LABEL, "0.1% LOW");
            self.text(value, 880.0, 284.5, Align::Right, WHITE, figure(s.low_01, 1));
        }
    }

    /// The processor's and the card's time of a frame, each as its share of
    /// the frame.
    fn bars(&mut self, s: &Snapshot, tracks: (f32, f32), right: f32) -> f32 {
        let c = self.look.config;
        let mut at = 0.0;
        for (key, name, ms, colour) in [("cpu", "CPU", s.cpu_ms, LIVE), ("gpu", "GPU", s.gpu_ms, c.accent)] {
            if !c.shows(key) {
                continue;
            }
            self.text(style(Face::Bold, 23.0, 0.105), 42.0, 359.0 + at, Align::Left, LABEL, name);
            let fill = ms.zip(s.ms).map_or(0.0, |(part, whole)| part / whole.max(0.01));
            self.bar([tracks.0, 340.5 + at, tracks.1, 358.5 + at], fill, colour);
            self.text(style(Face::Text, 24.0, 0.0), right, 356.5 + at, Align::Right, UNIT, "ms");
            self.text(style(Face::Bold, 24.0, 0.041), right - 57.0, 356.5 + at, Align::Right, WHITE, time(ms));
            at += 48.0;
        }
        at
    }

    fn graph(&mut self, l: f32, t: f32, r: f32, b: f32) {
        let area = self.area([l, t, r, b]).map(f32::round);
        self.scene.graph = Some(area);
        self.rule(l, r, b, 2.0, [66, 65, 70]);
    }

    fn percentiles(&mut self, s: &Snapshot) {
        let p = s.percentiles;
        let label = style(Face::Medium, 20.5, 0.110);
        let places: [(&str, f32, f32); 4] = [("P50", 43.0, 198.5), ("P95", 306.0, 459.5), ("P99", 559.0, 713.5), ("MAX", 813.0, 985.0)];
        for (i, (name, left, right)) in places.into_iter().enumerate() {
            let label = if i == 3 { style(Face::Medium, 20.0, 0.18) } else { label };
            let text = time(p.map(|p| p[i]));
            // A long figure pushes its name aside only as far as it must.
            let w = self.width(style(Face::Bold, 25.5, 0.042), &text);
            let name_w = self.width(label, name);
            let left = left.min(right - w - 12.0 - name_w);
            self.text(label, left, 638.5, Align::Left, LABEL, name);
            self.text(style(Face::Bold, 25.5, 0.042), right, 638.5, Align::Right, WHITE, text);
        }
        for x in [253.0, 510.0, 762.0] {
            self.upright(x, 611.0, 647.0, 2.0, [126, 128, 132]);
        }
    }

    /// A section's name behind its picture, and the rule beside it.
    #[allow(clippy::too_many_arguments)]
    fn title(&mut self, key: &'static str, icon: Option<Icon>, name: &str, at: (f32, f32), icon_at: (f32, f32), end: f32, cap: f32) {
        if let Some(icon) = icon {
            let place = (self.x(icon_at.0), self.y(icon_at.1));
            let unit = self.k;
            self.scene.cmds.push(Cmd::Icon { icon, at: place, unit });
        }
        let st = style(Face::Bold, cap, 0.285);
        self.text(st, at.0, at.1, Align::Left, WHITE, name);
        let w = self.width(st, name);
        let mut rule_end = end;
        if self.look.editing {
            let folded = self.look.config.is_folded(key);
            self.text(style(Face::Bold, cap * 1.2, 0.0), end - 12.0, at.1 + 1.0, Align::Middle, WHITE, if folded { "+" } else { "–" });
            self.hit(Hit::Fold(key), [at.0 - 10.0, at.1 - cap - 12.0, end + 6.0, at.1 + 12.0]);
            rule_end = end - 36.0;
        }
        self.rule(at.0 + w + 25.0, rule_end, at.1 - cap / 2.0 - 1.0, 2.0, [205, 207, 211]);
    }

    fn unit_row(&mut self, name: &str, value: String, unit: &str, base: f32, left: f32, right: f32) {
        self.text(style(Face::Text, 22.3, 0.02), left, base, Align::Left, LABEL, name);
        let st = style(Face::Text, 22.0, 0.06);
        let w = if value == "N/A" { 0.0 } else { self.width(st, unit) + 17.0 };
        if w > 0.0 {
            self.text(st, right, base, Align::Right, UNIT, unit);
        }
        let colour = if value == "N/A" { QUIET } else { WHITE };
        self.text(number(23.0), right - w, base, Align::Right, colour, value);
    }

    /// The three sections of the full panel, from `at` down; where they end.
    fn sections(&mut self, s: &Snapshot, mut at: f32) -> f32 {
        let c = self.look.config;
        const STEP: f32 = 40.6;
        if c.shows("graphics") {
            self.put(660.0, at);
            self.title("graphics", Some(Icon::Chip), "GRAPHICS", (112.0, 707.0), (47.0, 680.0), 985.0, 20.5);
            let mut base = 760.5;
            if !c.is_folded("graphics") {
                let g = &s.card;
                self.unit_row("GPU load", figure(g.load, 0), "%", base, 53.0, 978.5);
                self.unit_row("Power", figure(g.watts, 0), "W", base + STEP, 53.0, 978.5);
                self.unit_row("Clock", figure(g.core_mhz, 0), "MHz", base + 2.0 * STEP, 53.0, 978.5);
                base += 3.0 * STEP;
                if c.shows("temperatures") {
                    self.unit_row("Temperature", figure(g.celsius, 0), "°C", base, 53.0, 978.5);
                    base += STEP;
                }
            }
            at += base - 660.0 - 26.0;
        }
        if c.shows("display") {
            self.put(856.0, at);
            self.title("display", Some(Icon::Screen), "DISPLAY", (119.0, 903.0), (46.0, 876.0), 985.0, 20.0);
            let mut base = 953.0;
            if !c.is_folded("display") {
                for (name, value, t) in &s.display {
                    self.text(style(Face::Text, 22.0, 0.02), 54.0, base, Align::Left, LABEL, *name);
                    self.text(style(Face::Bold, 22.6, 0.07), 978.0, base, Align::Right, tone(*t, c.accent), value.clone());
                    base += 40.3;
                }
            }
            at += base - 856.0 - 14.0;
        }
        let (vram, ram) = (c.shows("vram"), c.shows("ram"));
        if vram || ram {
            self.put(1181.0, at);
            self.title("memory", Some(Icon::Memory), "MEMORY", (118.0, 1225.0), (44.0, 1201.0), 985.0, 20.5);
            let mut end = 1250.0;
            if !c.is_folded("memory") {
                let value = style(Face::Bold, 24.5, 0.052);
                let unit = style(Face::Mono, 24.0, 0.055);
                if vram {
                    self.text(style(Face::Medium, 22.0, 0.057), 49.0, 1280.0, Align::Left, LABEL, "VRAM");
                    if s.budget_set {
                        self.text(style(Face::Text, 15.0, 0.08), 160.0, 1280.0, Align::Left, QUIET, "BUDGET");
                    }
                    self.text(unit, 978.0, 1280.0, Align::Right, UNIT, "GiB");
                    let (used, budget) = s.vram;
                    let text = if budget == 0 { "N/A".into() } else { format!("{:.2} / {:.2}", gib(used), gib(budget)) };
                    self.text(value, 901.0, 1280.5, Align::Right, WHITE, text);
                    let share = if budget == 0 { 0.0 } else { used as f32 / budget as f32 };
                    self.bar([47.0, 1302.0, 979.0, 1322.0], share, memory_colour(c, share));
                    end = 1333.0;
                }
                if ram {
                    self.put(1181.0, at + if vram { 0.0 } else { -101.0 });
                    self.text(style(Face::Medium, 22.0, 0.10), 50.0, 1381.5, Align::Left, LABEL, "RAM");
                    self.text(unit, 978.0, 1379.0, Align::Right, UNIT, "GiB");
                    self.text(value, 901.0, 1379.0, Align::Right, WHITE, figure((s.ram > 0).then(|| gib(s.ram)), 2));
                    end = if vram { 1404.0 } else { 1303.0 };
                }
            }
            at += end - 1181.0;
        }
        at
    }

    fn footer(&mut self, s: &Snapshot, at: f32, left: f32, right: f32) -> f32 {
        // (Its rule lies 1426 down, its foot 1527.)
        self.put(1404.0, at);
        self.rule(left, right, 1426.0, 2.0, [229, 231, 233]);
        self.text(style(Face::Mono, 21.5, 0.208), left + 11.0, 1477.0, Align::Left, [200, 202, 206], "D3D12");
        self.text(style(Face::Mono, 21.5, 0.056), right - 7.0, 1477.0, Align::Right, LABEL, format!("BUILD {}", s.build));
        at + 1527.0 - 1404.0
    }

    /// The upper half of the full panel; where it ends.
    fn upper(&mut self, s: &Snapshot) -> f32 {
        let c = self.look.config;
        self.put(EDGE, 0.0);
        self.header(s, 1020.0);
        let mut at = 86.0 - EDGE;
        if c.shows("fps") || c.shows("frame_time") {
            self.put(86.0, at);
            self.rates(s);
            at += 242.0 - 86.0;
        }
        if c.shows("low_1") || c.shows("low_01") {
            self.put(242.0, at);
            self.lows(s);
            at += 309.0 - 242.0;
        } else {
            at += 14.0;
        }
        if c.shows("cpu") || c.shows("gpu") {
            self.put(309.0, at);
            self.rule(34.0, 991.0, 309.0, 2.0, [132, 134, 138]);
            let took = self.bars(s, (187.0, 804.0), 987.0);
            at += 437.0 - 309.0 - (96.0 - took);
        }
        if c.shows("graph") {
            self.put(437.0, at);
            self.rule(34.0, 991.0, 437.0, 2.0, [97, 99, 103]);
            self.graph(34.0, 446.0, 991.0, 589.0);
            at += 592.0 - 437.0;
        }
        if c.shows("percentiles") {
            self.put(592.0, at);
            self.percentiles(s);
            at += 660.0 - 592.0;
        }
        at
    }

    /// The hitches and the analysis, both hidden from the start.
    fn extra(&mut self, s: &Snapshot, mut at: f32) -> f32 {
        let c = self.look.config;
        if c.shows("stutters") {
            self.put(0.0, at);
            self.rule(34.0, 991.0, 2.0, 2.0, [97, 99, 103]);
            let places = [("STUTTERS", s.hitches.to_string(), 43.0, 330.0), ("FREEZES", s.freezes.to_string(), 372.0, 640.0),
                ("PER MIN", figure(s.hitches_per_minute, 1), 686.0, 985.0)];
            for (name, value, l, r) in places {
                self.text(style(Face::Text, 18.0, 0.10), l, 42.0, Align::Left, LABEL, name);
                self.text(style(Face::Bold, 22.0, 0.05), r, 42.0, Align::Right, WHITE, value);
            }
            at += 62.0;
        }
        if c.shows("analysis") {
            self.put(0.0, at);
            self.rule(34.0, 991.0, 2.0, 2.0, [97, 99, 103]);
            let a = &s.analysis;
            self.text(style(Face::Bold, 22.0, 0.12), 43.0, 46.0, Align::Left, tone(a.tone, c.accent), a.verdict);
            self.text(style(Face::Text, 18.0, 0.02), 985.0, 46.0, Align::Right, QUIET, a.dearest.clone());
            let row = [("Target", Some(a.target)), ("Current", s.ms), ("Over", s.ms.map(|v| (v - a.target).max(0.0)))];
            for (i, (name, v)) in row.into_iter().enumerate() {
                let l = 43.0 + 322.0 * i as f32;
                self.text(style(Face::Text, 18.0, 0.03), l, 84.0, Align::Left, LABEL, name);
                let colour = if i == 2 && v.is_some_and(|v| v > 0.5) { WARN } else { WHITE };
                self.text(style(Face::Bold, 19.0, 0.04), l + 298.0, 84.0, Align::Right, colour, format!("{} ms", figure(v, 2)));
            }
            at += 104.0;
        }
        if let Some(note) = &s.warning {
            self.put(0.0, at);
            self.text(style(Face::Bold, 18.0, 0.04), 512.0, 34.0, Align::Middle, WARN, note.clone());
            at += 52.0;
        }
        at
    }

    fn full(&mut self, s: &Snapshot) -> (f32, f32) {
        let mut at = self.upper(s);
        at = self.extra(s, at);
        at = self.sections(s, at);
        at = if self.look.config.shows("version") { self.footer(s, at, 35.0, 989.0) } else { at + 16.0 };
        self.framed();
        (WIDE, at)
    }

    fn framed(&mut self) {
        (self.scene.radius, self.scene.ground, self.scene.edge) = (20.0 * self.k, 1.0, 1.0);
    }

    fn compact(&mut self, s: &Snapshot) -> (f32, f32) {
        let c = self.look.config;
        let (left, right) = (34.0, EDGE + COMPACT_WIDE - 29.0);
        self.put(EDGE, 0.0);
        self.header(s, EDGE + COMPACT_WIDE);
        let mut at = 86.0;
        self.put(0.0, at);
        if c.shows("fps") {
            let big = style(Face::Heavy, 80.0, -0.10);
            let text = rate(s.fps);
            let w = self.width(big, &text);
            self.text(big, 44.0, 108.0, Align::Left, WHITE, text);
            self.text(style(Face::Bold, 32.0, 0.06), 44.0 + w + 20.0, 108.0, Align::Left, c.accent, "FPS");
        }
        if c.shows("frame_time") {
            self.text(style(Face::Text, 26.5, -0.05), right - 4.0, 108.0, Align::Right, UNIT, "ms");
            self.text(style(Face::Heavy, 42.0, -0.018), right - 66.0, 108.0, Align::Right, WHITE, time(s.ms));
        }
        at += if c.shows("fps") || c.shows("frame_time") { 134.0 } else { 16.0 };
        let mut row = |p: &mut Self, name: &str, value: String, unit: &str| {
            p.put(0.0, at);
            p.unit_row(name, value, unit, 24.0, 44.0, right - 4.0);
            at += 44.0;
        };
        if c.shows("low_1") {
            row(self, "1% LOW", figure(s.low_1, 1), "FPS");
        }
        if c.shows("cpu") {
            row(self, "CPU", time(s.cpu_ms), "ms");
        }
        if c.shows("gpu") {
            row(self, "GPU", time(s.gpu_ms), "ms");
        }
        if c.shows("graph") {
            self.put(0.0, at);
            self.graph(left, 4.0, right, 104.0);
            at += 128.0;
        }
        let mut row = |p: &mut Self, name: &str, value: String, unit: &str| {
            p.put(0.0, at);
            p.unit_row(name, value, unit, 24.0, 44.0, right - 4.0);
            at += 44.0;
        };
        if c.shows("graphics") {
            row(self, "GPU load", figure(s.card.load, 0), "%");
        }
        if c.shows("temperatures") {
            row(self, "Temperature", figure(s.card.celsius, 0), "°C");
        }
        if c.shows("vram") {
            let text = if s.vram.1 == 0 { "N/A".into() } else { format!("{:.1} / {:.1}", gib(s.vram.0), gib(s.vram.1)) };
            row(self, "VRAM", text, "GiB");
        }
        if c.shows("ram") {
            row(self, "RAM", figure((s.ram > 0).then(|| gib(s.ram)), 1), "GiB");
        }
        self.framed();
        (COMPACT_WIDE, at + 8.0)
    }

    fn mini(&mut self, s: &Snapshot) -> (f32, f32) {
        let c = self.look.config;
        const HIGH: f32 = 104.0;
        const BASE: f32 = 64.0;
        self.put(0.0, 0.0);
        self.left = 0.0;
        let mut x = 30.0;
        let (value, unit) = (style(Face::Bold, 27.0, 0.03), style(Face::Text, 22.0, 0.03));
        let mut parts = 0;
        // Each figure keeps the room of its longest usual text: the bar does not jump.
        let mut part = |p: &mut Self, before: &str, text: String, room: &str, after: &str, big: bool| {
            if parts > 0 {
                p.upright(x + 22.0, 34.0, 70.0, 2.0, [98, 101, 110]);
                x += 46.0;
            }
            parts += 1;
            if !before.is_empty() {
                p.text(unit, x, BASE, Align::Left, LABEL, before);
                x += p.width(unit, before) + 14.0;
            }
            let st = if big { style(Face::Heavy, 36.0, -0.04) } else { value };
            let w = p.width(st, room).max(p.width(st, &text));
            p.text(st, x + w, BASE + if big { 4.0 } else { 0.0 }, Align::Right, WHITE, text);
            x += w + 10.0;
            let st = if big { style(Face::Bold, 24.0, 0.05) } else { unit };
            p.text(st, x, BASE + if big { 4.0 } else { 0.0 }, Align::Left, if big { c.accent } else { UNIT }, after);
            x += p.width(st, after);
        };
        if c.shows("fps") {
            part(self, "", rate(s.fps), "00", "FPS", true);
        }
        if c.shows("frame_time") {
            part(self, "", time(s.ms), "00.0", "ms", false);
        }
        if c.shows("gpu") {
            part(self, "GPU", figure(s.card.load, 0), "00", "%", false);
        }
        if c.shows("temperatures") {
            part(self, "", figure(s.card.celsius, 0), "00", "°C", false);
        }
        if c.shows("vram") {
            part(self, "VRAM", figure((s.vram.1 > 0).then(|| gib(s.vram.0)), 1), "0.0", "GiB", false);
        }
        if c.shows("ram") && c.shows("temperatures") {
            part(self, "RAM", figure((s.ram > 0).then(|| gib(s.ram)), 1), "00.0", "GiB", false);
        }
        if !["fps", "frame_time", "gpu", "vram"].into_iter().any(|key| c.shows(key)) {
            part(self, "", rate(s.fps), "00", "FPS", true);
        }
        if c.shows("mini_graph") && (x + 330.0) * self.kx < self.look.output.0 as f32 * 0.7 {
            x += 34.0;
            let area = self.area([x, 20.0, x + 250.0, HIGH - 20.0]).map(f32::round);
            self.scene.graph = Some(area);
            x += 250.0;
        }
        x += 30.0;
        if self.look.editing {
            self.hit(Hit::Header, [0.0, 0.0, x, HIGH]);
        }
        (self.scene.radius, self.scene.ground, self.scene.edge) = (16.0 * self.k, 1.0, 0.8);
        self.left = EDGE;
        (x, HIGH)
    }

    fn fps_only(&mut self, s: &Snapshot) -> (f32, f32) {
        let c = self.look.config;
        self.put(0.0, 0.0);
        self.left = 0.0;
        let big = style(Face::Heavy, 76.0, -0.08);
        let text = rate(s.fps);
        let room = self.width(big, "00").max(self.width(big, &text));
        self.text(big, 24.0 + room, 98.0, Align::Right, WHITE, text);
        let unit = style(Face::Bold, 31.0, 0.06);
        self.text(unit, 24.0 + room + 18.0, 98.0, Align::Left, c.accent, "FPS");
        let wide = 24.0 + room + 18.0 + self.width(unit, "FPS") + 24.0;
        let mut high = 120.0;
        if c.fps_with_ms {
            let st = style(Face::Bold, 27.0, 0.03);
            let end = 24.0 + self.width(st, "000.0");
            self.text(st, end, 148.0, Align::Right, WHITE, time(s.ms));
            self.text(style(Face::Text, 25.0, 0.0), end + 12.0, 148.0, Align::Left, UNIT, "ms");
            high = 172.0;
        }
        if self.look.editing {
            self.hit(Hit::Header, [0.0, 0.0, wide, high]);
        }
        (self.scene.radius, self.scene.ground, self.scene.edge) = (14.0 * self.k, 0.62, 0.0);
        self.left = EDGE;
        (wide, high)
    }

    /// The full panel with a second column of the technical details.
    fn advanced(&mut self, s: &Snapshot) -> (f32, f32) {
        let mut at = self.upper(s);
        at = self.extra(s, at);
        at = self.sections(s, at);
        let high = at + 8.0;
        let (left, right) = (1050.0, 2020.0);
        let mut lines: Vec<(usize, usize)> = Vec::new();
        for (i, section) in s.details.iter().enumerate() {
            lines.push((i, usize::MAX));
            if !self.look.config.is_folded(section.key) {
                lines.extend((0..section.rows.len().div_ceil(2)).map(|r| (i, r)));
            }
        }
        const TITLE: f32 = 50.0;
        const ROW: f32 = 34.0;
        let tall = |l: &(usize, usize)| if l.1 == usize::MAX { TITLE } else { ROW };
        let room = (self.look.output.1 as f32 - 32.0) / self.k - 130.0;
        let all: f32 = lines.iter().map(tall).sum();
        let mut skip = 0;
        if all + 40.0 > room {
            // Only as far as the last line comes into view.
            let mut left_over = all + 40.0 - room;
            while left_over > 0.0 && skip < self.look.scroll {
                left_over -= tall(&lines[skip]);
                skip += 1;
            }
        }
        let mut y = 24.0;
        let mut hidden = skip;
        for (n, line) in lines.iter().enumerate().skip(skip) {
            if y + tall(line) > room.max(high) {
                hidden += lines.len() - n;
                break;
            }
            self.put(0.0, y);
            self.detail(&s.details[line.0], line.1, left, right);
            y += tall(line);
        }
        self.scene.hidden_lines = hidden;
        let high = high.max(y + 16.0);
        self.put(0.0, 0.0);
        self.upright(1028.0, 28.0, high - 12.0, 2.0, [84, 86, 92]);
        let high = if self.look.config.shows("version") { self.footer(s, high, 35.0, 2020.0) } else { high + 12.0 };
        self.framed();
        (2050.0, high)
    }

    fn detail(&mut self, section: &Section, line: usize, left: f32, right: f32) {
        let accent = self.look.config.accent;
        if line == usize::MAX {
            let key = SECTIONS.iter().copied().find(|k| *k == section.key).unwrap_or("system");
            self.title(key, None, section.title, (left, 36.0), (0.0, 0.0), right, 17.5);
            return;
        }
        let half = (right - left - 40.0) / 2.0;
        for (i, (name, value, t)) in section.rows.iter().skip(line * 2).take(2).enumerate() {
            let l = left + i as f32 * (half + 40.0);
            let (name_style, value_style) = (style(Face::Text, 17.0, 0.02), style(Face::Bold, 17.4, 0.045));
            self.text(name_style, l, 24.0, Align::Left, LABEL, *name);
            // A value too long for its half loses its end.
            let room = half - self.width(name_style, name) - 16.0;
            let mut value = value.clone();
            while value.chars().count() > 3 && self.width(value_style, &value) > room {
                value.pop();
                value.pop();
                value.push('…');
            }
            self.text(value_style, l + half, 24.0, Align::Right, tone(*t, accent), value);
        }
    }

    fn boxed(&mut self, area: [f32; 4], hit: Hit, text: &str, on: bool) {
        let accent = self.look.config.accent;
        let px = self.area(area);
        let (radius, line) = (7.0 * self.k, (2.0 * self.k).max(1.0));
        if on {
            self.scene.cmds.push(Cmd::Round { area: px, radius, border: None, colour: accent, alpha: 0.9 });
        } else {
            self.scene.cmds.push(Cmd::Round { area: px, radius, border: None, colour: [34, 36, 43], alpha: 0.95 });
            self.scene.cmds.push(Cmd::Round { area: px, radius, border: Some(line), colour: [150, 152, 160], alpha: 0.9 });
        }
        let middle = (area[1] + area[3]) / 2.0;
        self.text(style(Face::Bold, 18.5, 0.04), (area[0] + area[2]) / 2.0, middle + 9.0, Align::Middle, WHITE, text);
        self.hit(hit, area);
    }

    /// The buttons beside the panel while it is edited: under it, or over
    /// it where the panel lies low; from its left edge, or its right one.
    fn tools(&mut self, wide: f32, high: f32) {
        const WIDTH: f32 = 1015.0;
        const HEIGHT: f32 = 262.0;
        let c = self.look.config;
        let low = matches!(c.corner, Corner::BottomLeft | Corner::BottomRight) || c.corner == Corner::Custom && c.at.1 > 0.5;
        let to_right = matches!(c.corner, Corner::TopRight | Corner::BottomRight) || c.corner == Corner::Custom && c.at.0 > 0.5;
        // The corner that is dragged to make the panel larger.
        let handle = [wide - 34.0, high - 34.0, wide, high];
        self.put(0.0, 0.0);
        self.left = 0.0;
        for i in 0..3 {
            let at = 10.0 + 8.0 * i as f32;
            let (x, y, b) = (self.x(wide - at - 4.0), self.y(high - 9.0 - 3.0), self.y(high - 6.0));
            self.scene.cmds.push(Cmd::Round { area: [x, y, x + 5.0 * self.k, b], radius: 1.0, border: None, colour: UNIT, alpha: 0.9 });
        }
        self.left = if to_right { WIDTH - wide } else { 0.0 };
        let top = if low { -(HEIGHT + 14.0) } else { high + 14.0 };
        self.put(0.0, top);
        let ground = self.area([0.0, 0.0, WIDTH, HEIGHT]);
        let radius = 16.0 * self.k;
        self.scene.cmds.push(Cmd::Round { area: ground, radius, border: None, colour: GROUND, alpha: 0.96 });
        self.scene.cmds.push(Cmd::Round { area: ground, radius, border: Some((2.0 * self.k).max(1.0)), colour: [112, 114, 123], alpha: 0.9 });
        let names = [("FULL", Mode::Full), ("COMPACT", Mode::Compact), ("MINI", Mode::Mini), ("FPS", Mode::Fps), ("ADVANCED", Mode::Advanced)];
        let mut x = 20.0;
        for (name, mode) in names {
            let w = match mode { Mode::Full | Mode::Mini => 158.0, Mode::Fps => 130.0, _ => 238.0 };
            self.boxed([x, 18.0, x + w, 66.0], Hit::Mode(mode), name, c.mode == mode);
            x += w + 13.0;
        }
        let label = style(Face::Text, 17.0, 0.06);
        for (x, name, value, less, more) in [
            (20.0, "OPACITY", format!("{}%", c.opacity), Hit::Opacity(-5), Hit::Opacity(5)),
            (518.0, "SCALE", format!("{}%", c.scale), Hit::Scale(-1), Hit::Scale(1)),
        ] {
            self.text(label, x + 4.0, 110.0, Align::Left, LABEL, name);
            self.boxed([x + 190.0, 78.0, x + 250.0, 124.0], less, "–", false);
            self.text(style(Face::Bold, 20.0, 0.03), x + 334.0, 111.0, Align::Middle, WHITE, value);
            self.boxed([x + 417.0, 78.0, x + 477.0, 124.0], more, "+", false);
        }
        let mut x = 20.0;
        for (name, corner) in [("TOP L", Corner::TopLeft), ("TOP R", Corner::TopRight), ("BOT L", Corner::BottomLeft), ("BOT R", Corner::BottomRight)] {
            self.boxed([x, 136.0, x + 118.0, 184.0], Hit::Corner(corner), name, c.corner == corner);
            x += 127.0;
        }
        self.boxed([x, 136.0, x + 104.0, 184.0], Hit::Pin, "LOCK", c.locked);
        self.boxed([x + 113.0, 136.0, x + 207.0, 184.0], Hit::Seconds, &format!("{} s", c.seconds), false);
        self.boxed([x + 216.0, 136.0, x + 350.0, 184.0], Hit::ResetStatistics, "RESET", false);
        self.boxed([x + 359.0, 136.0, x + 467.0, 184.0], Hit::Done, "DONE", true);
        self.boxed([783.0, 196.0, 995.0, 244.0], Hit::ResetLayout, "DEFAULT", false);
        self.text(style(Face::Text, 16.5, 0.03), 24.0, 227.0, Align::Left, QUIET, "Drag the header or the lower right corner");
        // The panel's own places lie under the tools' in the list: looked at last.
        self.left = 0.0;
        self.put(0.0, 0.0);
        if !c.locked {
            self.hit(Hit::Resize, handle);
        }
        self.left = EDGE;
    }
}

/// The memory bar's colour: the accent, or by how full it is.
fn memory_colour(c: &Config, share: f32) -> [u8; 3] {
    match share {
        _ if !c.memory_levels => c.accent,
        s if s < 0.70 => LIVE,
        s if s < 0.85 => c.accent,
        s if s <= 0.95 => WARN,
        _ => BAD,
    }
}
