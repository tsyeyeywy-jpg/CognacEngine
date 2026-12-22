//! The frame-time line: a column of the graph is a slice of time that keeps
//! the shortest and longest value the line has in it, so that a single long
//! frame shows however many frames a column stands for. The columns lie on
//! a grid of time of their own and the whole line moves left by the part of
//! a column that has passed: a drawn peak keeps its shape while it moves.

use std::collections::VecDeque;

/// The widest graph in columns, and the frames kept to draw it anew.
pub(super) const COLUMNS: usize = 1000;
const KEPT: usize = 16_384;

pub(super) struct Graph {
    /// A column's length in microseconds, and the graph's width in them.
    slice: f64,
    wide: usize,
    /// A ring by column number: the least and most of the line, in ms.
    columns: Vec<(f32, f32)>,
    /// The time of the last frame's end, and that frame's own time.
    now: f64,
    last: Option<f32>,
    history: VecDeque<u32>,
    seconds: u32,
    /// What the graph's top stands for: drawn, and wanted since.
    pub top: f32,
    wanted: f32,
    wanted_for: f32,
}

const NONE: (f32, f32) = (f32::MAX, 0.0);

/// What the top may be, in ms.
const TOPS: [f32; 15] = [10.0, 20.0, 25.0, 30.0, 40.0, 50.0, 66.0, 80.0, 100.0, 130.0, 160.0, 200.0, 300.0, 500.0, 1000.0];

impl Graph {
    pub(super) fn new() -> Graph {
        Graph {
            slice: 1.0,
            wide: 0,
            columns: vec![NONE; COLUMNS + 4],
            now: 0.0,
            last: None,
            history: VecDeque::with_capacity(KEPT),
            seconds: 0,
            top: 50.0,
            wanted: 50.0,
            wanted_for: 0.0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.history.clear();
        self.columns.fill(NONE);
        (self.now, self.last) = (0.0, None);
    }

    /// The graph is `wide` columns for `seconds`: the line is made anew
    /// from the kept frames if either changed.
    pub(super) fn shape(&mut self, wide: usize, seconds: u32) {
        let wide = wide.clamp(1, COLUMNS);
        if (wide, seconds) == (self.wide, self.seconds) {
            return;
        }
        (self.wide, self.seconds) = (wide, seconds);
        self.slice = f64::from(seconds) * 1e6 / wide as f64;
        self.columns.fill(NONE);
        (self.now, self.last) = (0.0, None);
        for i in 0..self.history.len() {
            self.line_to(self.history[i]);
        }
    }

    pub(super) fn add(&mut self, us: u32) {
        if self.history.len() == KEPT {
            self.history.pop_front();
        }
        self.history.push_back(us);
        if self.wide != 0 {
            self.line_to(us);
        }
    }

    fn line_to(&mut self, us: u32) {
        let n = self.columns.len() as i64;
        let ms = us as f32 / 1000.0;
        let (from, to) = (self.now, self.now + f64::from(us));
        let before = self.last.unwrap_or(ms);
        let (a, b) = ((from / self.slice) as i64, (to / self.slice) as i64);
        for c in a.max(b - n + 1)..=b {
            let i = c.rem_euclid(n) as usize;
            if c > a || self.last.is_none() {
                self.columns[i] = NONE;
            }
            let at = |t: f64| {
                let part = ((t - from) / (to - from).max(1.0)).clamp(0.0, 1.0) as f32;
                before + (ms - before) * part
            };
            let (p, q) = (at(c as f64 * self.slice), at((c + 1) as f64 * self.slice));
            let column = &mut self.columns[i];
            *column = (column.0.min(p.min(q)), column.1.max(p.max(q)));
        }
        (self.now, self.last) = (to, Some(ms));
    }

    /// Moves the top towards what suits frames whose 95% and longest are
    /// these: up after a moment, down only once much less has been enough
    /// for a while. The longest frame alone does not set it: it is drawn
    /// up to the top.
    pub(super) fn aim(&mut self, p50: f32, p95: f32, passed: f32) {
        let need = (p95 * 1.35).max(p50 * 1.6).max(8.0);
        let fit = TOPS.iter().copied().find(|&t| t >= need).unwrap_or(1000.0);
        let change = fit > self.wanted || need < self.wanted * 0.62;
        self.wanted_for = if change { self.wanted_for + passed } else { 0.0 };
        if self.wanted_for > if fit > self.wanted { 0.4 } else { 2.5 } {
            (self.wanted, self.wanted_for) = (fit, 0.0);
        }
        self.top += (self.wanted - self.top) * (1.0 - (-passed / 0.12).exp());
        if (self.top - self.wanted).abs() < self.wanted * 0.002 {
            self.top = self.wanted;
        }
    }

    /// The columns, newest first, as shares of the top in 65535ths (the
    /// least in the low half; all ones: nothing there), one more than the
    /// graph is wide, and the part of a column passed since the newest began.
    pub(super) fn words(&self, out: &mut [u32]) -> (usize, f32) {
        let n = self.columns.len() as i64;
        let count = (self.wide + 2).min(out.len());
        let head = (self.now / self.slice) as i64;
        for (k, word) in out[..count].iter_mut().enumerate() {
            let c = head - k as i64;
            let (lo, hi) = if c < 0 || self.last.is_none() { NONE } else { self.columns[c.rem_euclid(n) as usize] };
            let share = |v: f32| ((v / self.top).clamp(0.0, 1.0) * 65_000.0) as u32;
            *word = if lo > hi { u32::MAX } else { share(lo) | share(hi) << 16 };
        }
        (count, (self.now / self.slice - head as f64) as f32)
    }

    /// Frame times worth a line across, as shares of the top from below:
    /// those of whole frame rates that lie apart from one another.
    pub(super) fn guides(&self) -> Vec<(f32, f32)> {
        let mut out: Vec<(f32, f32)> = Vec::new();
        for ms in [33.333, 16.667, 66.667, 50.0, 100.0, 25.0, 40.0, 133.333, 200.0, 500.0] {
            let at = ms / self.top;
            if (0.10..0.95).contains(&at) && out.iter().all(|(o, _)| (o - at).abs() > 0.14) && out.len() < 4 {
                out.push((at, ms));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn highest(g: &Graph) -> u32 {
        let mut out = vec![0; COLUMNS + 2];
        let (n, _) = g.words(&mut out);
        out[..n].iter().filter(|&&w| w != u32::MAX).map(|w| w >> 16).max().unwrap_or(0)
    }

    #[test]
    fn a_single_long_frame_survives_any_width() {
        for (wide, seconds) in [(40, 60), (378, 10), (900, 5)] {
            let mut g = Graph::new();
            g.shape(wide, seconds);
            g.top = 100.0;
            for i in 0..400 {
                g.add(if i == 380 { 90_000 } else { 8_000 });
            }
            assert!((highest(&g) as f32 / 65_000.0 - 0.9).abs() < 0.001, "{wide} columns of {seconds} s");
        }
    }

    #[test]
    fn a_new_width_draws_the_same_history() {
        let mut g = Graph::new();
        g.shape(300, 10);
        g.top = 100.0;
        for i in 0..100u32 {
            g.add(20_000 + i * 500);
        }
        let before = highest(&g);
        g.shape(500, 30);
        assert_eq!(highest(&g), before);
        g.clear();
        assert_eq!(highest(&g), 0);
    }

    #[test]
    fn the_columns_join_up() {
        let mut g = Graph::new();
        g.shape(378, 10);
        g.top = 100.0;
        for us in [60_000, 20_000, 80_000, 30_000, 70_000].repeat(60) {
            g.add(us);
        }
        let mut out = vec![0; COLUMNS + 2];
        let (n, _) = g.words(&mut out);
        for pair in out[1..n].windows(2) {
            let [(a, b), (c, d)] = [pair[0], pair[1]].map(|w| (w & 0xFFFF, w >> 16));
            assert!(a <= d + 1 && c <= b + 1, "a gap between {a}..{b} and {c}..{d}");
        }
    }

    #[test]
    fn the_top_does_not_follow_a_single_freeze() {
        let mut g = Graph::new();
        (g.top, g.wanted) = (100.0, 100.0);
        for _ in 0..20 {
            g.aim(60.0, 70.0, 0.06);
        }
        assert_eq!(g.top, 100.0);
        // Slower for good: up within a second. Faster for good: down, but not at once.
        for _ in 0..20 {
            g.aim(100.0, 140.0, 0.06);
        }
        assert!(g.top > 180.0);
        for _ in 0..20 {
            g.aim(30.0, 34.0, 0.06);
        }
        assert!(g.top > 180.0);
        for _ in 0..60 {
            g.aim(30.0, 34.0, 0.06);
        }
        assert!(g.top <= 50.5);
    }

    #[test]
    fn guides_are_few_and_apart() {
        let mut g = Graph::new();
        for top in TOPS {
            g.top = top;
            let all = g.guides();
            assert!(all.len() <= 4);
            assert!(top < 20.0 || !all.is_empty(), "none at {top}");
        }
    }
}
