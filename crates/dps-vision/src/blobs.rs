//! Connected groups of matching pixels, used to find icons and text.

use crate::frame::{Frame, Rect};

/// A group of touching pixels that all matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blob {
    pub rect: Rect,
    pub pixels: usize,
}

impl Blob {
    pub fn center_x(&self) -> f64 {
        self.rect.x as f64 + self.rect.w as f64 / 2.0
    }

    pub fn center_y(&self) -> f64 {
        self.rect.y as f64 + self.rect.h as f64 / 2.0
    }

    /// Share of the bounding box the pixels fill.
    pub fn fill(&self) -> f64 {
        self.pixels as f64 / (self.rect.w * self.rect.h) as f64
    }
}

/// Which pixels of `area` match, row by row.
pub struct Mask {
    pub area: Rect,
    bits: Vec<bool>,
}

impl Mask {
    pub fn new(frame: &Frame, area: Rect, matches: impl Fn([u8; 3]) -> bool) -> Self {
        let mut bits = Vec::with_capacity(area.w * area.h);
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                bits.push(matches(frame.rgb(x, y)));
            }
        }
        Self { area, bits }
    }

    /// Whether the pixel at frame coordinates (x, y) matched.
    pub fn get(&self, x: usize, y: usize) -> bool {
        x >= self.area.x
            && y >= self.area.y
            && x < self.area.x + self.area.w
            && y < self.area.y + self.area.h
            && self.bits[(y - self.area.y) * self.area.w + (x - self.area.x)]
    }

    /// Matching pixels inside `r` (frame coordinates).
    pub fn count_in(&self, r: Rect) -> usize {
        (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).filter(|&(x, y)| self.get(x, y)).count()
    }

    /// Groups of touching matched pixels (8-connected), at least `min_pixels`
    /// each, in frame coordinates.
    pub fn blobs(&self, min_pixels: usize) -> Vec<Blob> {
        let (w, h) = (self.area.w, self.area.h);
        let mut seen = vec![false; w * h];
        let mut stack = Vec::new();
        let mut out = Vec::new();
        for start in 0..w * h {
            if !self.bits[start] || seen[start] {
                continue;
            }
            seen[start] = true;
            stack.push(start);
            let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0, 0, 0);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                n += 1;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * w + nx as usize;
                        if self.bits[j] && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
            if n >= min_pixels {
                let rect = Rect { x: self.area.x + x0, y: self.area.y + y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
                out.push(Blob { rect, pixels: n });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_touching_and_apart_shapes() {
        // Two 2x3 bars one pixel apart, and a diagonal pair that touches.
        let (w, h) = (10, 6);
        let mut buf = vec![0u8; w * h * 4];
        let on = [(1, 1), (2, 1), (1, 2), (2, 2), (1, 3), (2, 3), (4, 1), (5, 1), (4, 2), (5, 2), (4, 3), (5, 3), (7, 4), (8, 5)];
        for (x, y) in on {
            buf[(y * w + x) * 4] = 255;
        }
        let f = Frame::packed(w, h, &buf).unwrap();
        let mask = Mask::new(&f, Rect { x: 0, y: 0, w, h }, |p| p[0] > 128);
        let blobs = mask.blobs(1);
        assert_eq!(blobs.len(), 3);
        assert_eq!(blobs[0], Blob { rect: Rect { x: 1, y: 1, w: 2, h: 3 }, pixels: 6 });
        assert_eq!(blobs[1].rect, Rect { x: 4, y: 1, w: 2, h: 3 });
        assert_eq!(blobs[2], Blob { rect: Rect { x: 7, y: 4, w: 2, h: 2 }, pixels: 2 });
        assert_eq!(mask.blobs(3).len(), 2);
        assert_eq!(mask.count_in(Rect { x: 0, y: 0, w: 3, h: 2 }), 2);
    }
}
