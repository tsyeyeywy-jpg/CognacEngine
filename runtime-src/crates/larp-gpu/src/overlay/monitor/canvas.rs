//! The picture the monitor's text and lines are drawn into on its own
//! thread: premultiplied RGBA. The panel's ground, the bars and the graph
//! are the shader's (`shader.rs`).

#[derive(Clone)]
pub(super) struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Canvas {
    pub(super) fn new(w: u32, h: u32) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h * 4) as usize] }
    }

    #[inline]
    fn put(&mut self, x: i32, y: i32, [r, g, b]: [u8; 3], cover: u32) {
        if cover == 0 || x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let p = &mut self.px[i..i + 4];
        let keep = 255 - cover;
        for (to, from) in p.iter_mut().zip([r, g, b, 255]) {
            *to = ((u32::from(from) * cover + u32::from(*to) * keep + 127) / 255) as u8;
        }
    }

    pub(super) fn mask(&mut self, x: i32, y: i32, (w, h): (u32, u32), mask: &[u8], colour: [u8; 3]) {
        for row in 0..h {
            for col in 0..w {
                self.put(x + col as i32, y + row as i32, colour, u32::from(mask[(row * w + col) as usize]));
            }
        }
    }

    /// Fills what `inside` says, by its distance in pixels from the edge
    /// (below 0 inside), within a box.
    pub(super) fn shape(&mut self, [l, t, r, b]: [f32; 4], colour: [u8; 3], alpha: f32, inside: impl Fn(f32, f32) -> f32) {
        for y in (t.floor() as i32 - 1).max(0)..(b.ceil() as i32 + 1).min(self.h as i32) {
            for x in (l.floor() as i32 - 1).max(0)..(r.ceil() as i32 + 1).min(self.w as i32) {
                let d = inside(x as f32 + 0.5, y as f32 + 0.5);
                let cover = (0.5 - d).clamp(0.0, 1.0) * alpha;
                self.put(x, y, colour, (cover * 255.0).round() as u32);
            }
        }
    }

    /// A filled box; its edges fall between pixels as they come.
    pub(super) fn rect(&mut self, [l, t, r, b]: [f32; 4], colour: [u8; 3], alpha: f32) {
        for y in (t.floor() as i32).max(0)..(b.ceil() as i32).min(self.h as i32) {
            let down = (b.min(y as f32 + 1.0) - t.max(y as f32)).clamp(0.0, 1.0);
            for x in (l.floor() as i32).max(0)..(r.ceil() as i32).min(self.w as i32) {
                let across = (r.min(x as f32 + 1.0) - l.max(x as f32)).clamp(0.0, 1.0);
                self.put(x, y, colour, (down * across * alpha * 255.0).round() as u32);
            }
        }
    }

    /// A box with round corners, filled or (with a `border`) its edge alone.
    pub(super) fn round(&mut self, area: [f32; 4], radius: f32, border: Option<f32>, colour: [u8; 3], alpha: f32) {
        let [l, t, r, b] = area;
        let (cx, cy, hx, hy) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let radius = radius.min(hx).min(hy);
        self.shape(area, colour, alpha, |x, y| {
            let (qx, qy) = ((x - cx).abs() - hx + radius, (y - cy).abs() - hy + radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            match border {
                Some(w) => (d + w / 2.0).abs() - w / 2.0,
                None => d,
            }
        });
    }

    /// A bar leaning right: `lean` further right at the top than at the
    /// bottom, `wide` across.
    pub(super) fn slash(&mut self, left: f32, top: f32, bottom: f32, wide: f32, lean: f32, colour: [u8; 3]) {
        let slope = lean / (bottom - top);
        let across = (1.0 + slope * slope).sqrt();
        self.shape([left, top, left + wide + lean, bottom], colour, 1.0, |x, y| {
            let edge = left + (bottom - y) * slope;
            ((edge - x) / across).max((x - edge - wide) / across).max(top - y).max(y - bottom)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_stay_in_the_picture_and_cover_their_middle() {
        let mut c = Canvas::new(20, 20);
        c.round([-5.0, -5.0, 30.0, 30.0], 4.0, None, [255, 0, 0], 1.0);
        assert!(c.px.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
        let mut c = Canvas::new(20, 20);
        c.rect([2.0, 2.0, 4.5, 4.0], [100, 100, 100], 1.0);
        assert_eq!(c.px[(2 * 20 + 2) * 4 + 3], 255);
        assert_eq!(c.px[(2 * 20 + 4) * 4 + 3], 128);
        assert_eq!(c.px[(4 * 20 + 2) * 4 + 3], 0);
    }
}
