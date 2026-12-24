//! Captured screen images and the part of them the game draws into.

use std::fmt;

/// A rectangle in frame pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    /// Whether the two share any pixel.
    pub fn meets(&self, other: &Rect) -> bool {
        self.x < other.x + other.w && other.x < self.x + self.w && self.y < other.y + other.h && other.y < self.y + self.h
    }
}

/// One screen image: 8-bit RGBA, rows top to bottom.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    width: usize,
    height: usize,
    stride: usize,
    rgba: &'a [u8],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    Empty,
    /// The row stride is shorter than a row of pixels.
    Stride { stride: usize, width: usize },
    TooShort { needed: usize, got: usize },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "frame has no pixels"),
            Self::Stride { stride, width } => write!(f, "row stride {stride} is too short for {width} RGBA pixels"),
            Self::TooShort { needed, got } => write!(f, "frame needs {needed} bytes, got {got}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl<'a> Frame<'a> {
    /// `stride` is the number of bytes from one row to the next. Android's
    /// `ImageReader` pads rows, so it can be more than `width * 4`.
    pub fn new(width: usize, height: usize, stride: usize, rgba: &'a [u8]) -> Result<Self, FrameError> {
        if width == 0 || height == 0 {
            return Err(FrameError::Empty);
        }
        if stride < width * 4 {
            return Err(FrameError::Stride { stride, width });
        }
        let needed = stride * (height - 1) + width * 4;
        if rgba.len() < needed {
            return Err(FrameError::TooShort { needed, got: rgba.len() });
        }
        Ok(Self { width, height, stride, rgba })
    }

    /// A frame whose rows follow each other with no padding.
    pub fn packed(width: usize, height: usize, rgba: &'a [u8]) -> Result<Self, FrameError> {
        Self::new(width, height, width * 4, rgba)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// One row of pixels: `width * 4` bytes, RGBA.
    #[inline]
    pub fn row(&self, y: usize) -> &'a [u8] {
        &self.rgba[y * self.stride..y * self.stride + self.width * 4]
    }

    #[inline]
    pub fn rgb(&self, x: usize, y: usize) -> [u8; 3] {
        let i = y * self.stride + x * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }

    /// Brightness, 0-255.
    #[inline]
    pub fn luma(&self, x: usize, y: usize) -> u8 {
        let [r, g, b] = self.rgb(x, y);
        ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8
    }

    /// Opacity, 0-255. Screen frames are opaque; pictures such as avatars
    /// aren't.
    #[inline]
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.rgba[y * self.stride + x * 4 + 3]
    }
}

/// Brightness at or below this counts as a black bar.
const BAR_LUMA: u8 = 16;

/// The part of the frame the game draws into, without the black bars a
/// recording or a phone's notch area can add. `None` when the whole frame is
/// black (loading screens, fades).
pub fn game_area(frame: &Frame) -> Option<Rect> {
    let (w, h) = (frame.width(), frame.height());
    let row_is_bar = |y: usize| samples(w).all(|x| frame.luma(x, y) <= BAR_LUMA);
    let col_is_bar = |x: usize| samples(h).all(|y| frame.luma(x, y) <= BAR_LUMA);
    let top = (0..h).find(|&y| !row_is_bar(y))?;
    let bottom = (0..h).rev().find(|&y| !row_is_bar(y))?;
    let left = (0..w).find(|&x| !col_is_bar(x))?;
    let right = (0..w).rev().find(|&x| !col_is_bar(x))?;
    Some(Rect { x: left, y: top, w: right - left + 1, h: bottom - top + 1 })
}

/// About 64 evenly spread positions in `0..len`.
fn samples(len: usize) -> impl Iterator<Item = usize> {
    let step = (len / 64).max(1);
    (0..len).step_by(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        (0..w * h).flat_map(|_| [rgb[0], rgb[1], rgb[2], 255]).collect()
    }

    fn paint(buf: &mut [u8], w: usize, r: Rect, rgb: [u8; 3]) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let i = (y * w + x) * 4;
                buf[i..i + 3].copy_from_slice(&rgb);
            }
        }
    }

    #[test]
    fn rejects_bad_sizes() {
        assert_eq!(Frame::packed(0, 4, &[]).err(), Some(FrameError::Empty));
        assert_eq!(Frame::new(4, 4, 8, &[0; 64]).err(), Some(FrameError::Stride { stride: 8, width: 4 }));
        assert_eq!(Frame::packed(4, 4, &[0; 63]).err(), Some(FrameError::TooShort { needed: 64, got: 63 }));
    }

    #[test]
    fn padded_rows_are_skipped() {
        // 2x2 pixels with 4 bytes of padding per row.
        let data = [
            10, 0, 0, 255, 20, 0, 0, 255, 9, 9, 9, 9, //
            30, 0, 0, 255, 40, 0, 0, 255, 9, 9, 9, 9,
        ];
        let f = Frame::new(2, 2, 12, &data).unwrap();
        assert_eq!(f.rgb(1, 1), [40, 0, 0]);
        assert_eq!(f.rgb(0, 1), [30, 0, 0]);
    }

    #[test]
    fn finds_the_game_inside_letterbox_bars() {
        let (w, h) = (320, 180);
        let mut buf = solid(w, h, [0, 0, 0]);
        let game = Rect { x: 0, y: 24, w: 320, h: 132 };
        paint(&mut buf, w, game, [60, 60, 70]);
        let f = Frame::packed(w, h, &buf).unwrap();
        assert_eq!(game_area(&f), Some(game));
    }

    #[test]
    fn dark_but_not_black_scenes_are_kept() {
        let (w, h) = (200, 100);
        let buf = solid(w, h, [24, 24, 30]);
        let f = Frame::packed(w, h, &buf).unwrap();
        assert_eq!(game_area(&f), Some(Rect { x: 0, y: 0, w, h }));
    }

    #[test]
    fn a_black_frame_has_no_game_area() {
        let buf = solid(64, 36, [3, 3, 3]);
        assert_eq!(game_area(&Frame::packed(64, 36, &buf).unwrap()), None);
    }
}
