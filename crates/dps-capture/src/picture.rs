//! Pictures from PNG files: the avatars the operators are recognised by.

use std::fmt;
use std::io::Cursor;

use dps_vision::Frame;

/// The longest side a picture may have. Avatars are 180 pixels; this only
/// keeps a broken file from asking for all the memory there is.
const LONGEST_SIDE: u32 = 4096;

/// A decoded picture: 8-bit RGBA, rows packed.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum PictureError {
    /// Not a PNG, or a damaged one.
    Unreadable(String),
    TooBig { width: u32, height: u32 },
}

impl fmt::Display for PictureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "the picture can't be read: {why}"),
            Self::TooBig { width, height } => write!(f, "the picture is too big: {width}x{height}"),
        }
    }
}

impl std::error::Error for PictureError {}

impl Picture {
    /// Decodes a PNG of any kind (palette, grey, 16-bit, with or without
    /// transparency) to RGBA.
    pub fn from_png(bytes: &[u8]) -> Result<Self, PictureError> {
        let unreadable = |e: png::DecodingError| PictureError::Unreadable(e.to_string());
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(unreadable)?;
        let (width, height) = (reader.info().width, reader.info().height);
        if width > LONGEST_SIDE || height > LONGEST_SIDE {
            return Err(PictureError::TooBig { width, height });
        }
        let size = reader.output_buffer_size().ok_or(PictureError::TooBig { width, height })?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(unreadable)?;
        let (width, height) = (info.width as usize, info.height as usize);
        let rgba = match info.color_type {
            png::ColorType::Rgba => {
                // Rows can carry padding at the end.
                buf.chunks(info.line_size).take(height).flat_map(|row| &row[..width * 4]).copied().collect()
            }
            png::ColorType::GrayscaleAlpha => buf
                .chunks(info.line_size)
                .take(height)
                .flat_map(|row| row[..width * 2].as_chunks::<2>().0)
                .flat_map(|&[grey, alpha]| [grey, grey, grey, alpha])
                .collect(),
            other => return Err(PictureError::Unreadable(format!("unexpected colours: {other:?}"))),
        };
        Ok(Self { width, height, rgba })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The picture as the screen reader takes it.
    pub fn frame(&self) -> Frame<'_> {
        Frame::packed(self.width, self.height, &self.rgba).expect("a decoded picture has all its pixels")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_of(width: u32, height: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8], palette: Option<(&[u8], &[u8])>) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(color);
            encoder.set_depth(depth);
            if let Some((colors, alphas)) = palette {
                encoder.set_palette(colors.to_vec());
                encoder.set_trns(alphas.to_vec());
            }
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(data).unwrap();
        }
        out
    }

    #[test]
    fn reads_rgba_as_it_is() {
        let data = [10, 20, 30, 255, 40, 50, 60, 0, 70, 80, 90, 128, 1, 2, 3, 4];
        let picture = Picture::from_png(&png_of(2, 2, png::ColorType::Rgba, png::BitDepth::Eight, &data, None)).unwrap();
        assert_eq!((picture.width(), picture.height()), (2, 2));
        let frame = picture.frame();
        assert_eq!(frame.rgb(1, 0), [40, 50, 60]);
        assert_eq!(frame.alpha(1, 0), 0);
        assert_eq!(frame.rgb(0, 1), [70, 80, 90]);
        assert_eq!(frame.alpha(0, 1), 128);
    }

    #[test]
    fn a_picture_without_transparency_is_solid() {
        let data = [10, 20, 30, 40, 50, 60];
        let picture = Picture::from_png(&png_of(2, 1, png::ColorType::Rgb, png::BitDepth::Eight, &data, None)).unwrap();
        let frame = picture.frame();
        assert_eq!(frame.rgb(1, 0), [40, 50, 60]);
        assert_eq!((frame.alpha(0, 0), frame.alpha(1, 0)), (255, 255));
    }

    #[test]
    fn reads_palette_grey_and_16_bit_pictures() {
        // Palette: index 1 is a half-clear orange.
        let colors = [0, 0, 0, 250, 120, 10];
        let palette = png_of(3, 1, png::ColorType::Indexed, png::BitDepth::Eight, &[0, 1, 0], Some((&colors, &[255, 100])));
        let frame_of = Picture::from_png(&palette).unwrap();
        assert_eq!(frame_of.frame().rgb(1, 0), [250, 120, 10]);
        assert_eq!((frame_of.frame().alpha(0, 0), frame_of.frame().alpha(1, 0)), (255, 100));

        let grey = png_of(2, 1, png::ColorType::Grayscale, png::BitDepth::Eight, &[7, 200], None);
        let grey = Picture::from_png(&grey).unwrap();
        assert_eq!(grey.frame().rgb(1, 0), [200, 200, 200]);
        assert_eq!(grey.frame().alpha(1, 0), 255);

        // 16 bits a channel: the high byte is kept.
        let deep = [0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xff, 0xff];
        let deep = png_of(1, 1, png::ColorType::Rgba, png::BitDepth::Sixteen, &deep, None);
        let deep = Picture::from_png(&deep).unwrap();
        assert_eq!(deep.frame().rgb(0, 0), [0x12, 0x56, 0x9a]);
        assert_eq!(deep.frame().alpha(0, 0), 255);
    }

    #[test]
    fn refuses_what_isnt_a_picture() {
        assert!(matches!(Picture::from_png(b"not a png at all"), Err(PictureError::Unreadable(_))));
        let mut cut = png_of(2, 2, png::ColorType::Rgba, png::BitDepth::Eight, &[9; 16], None);
        cut.truncate(cut.len() - 20);
        assert!(matches!(Picture::from_png(&cut), Err(PictureError::Unreadable(_))));
    }

    #[test]
    fn refuses_a_picture_with_a_side_too_long() {
        let wide = png_of(5000, 2, png::ColorType::Grayscale, png::BitDepth::Eight, &[0; 10_000], None);
        assert!(matches!(Picture::from_png(&wide), Err(PictureError::TooBig { width: 5000, height: 2 })));
        let tall = png_of(2, 5000, png::ColorType::Grayscale, png::BitDepth::Eight, &[0; 10_000], None);
        assert!(matches!(Picture::from_png(&tall), Err(PictureError::TooBig { width: 2, height: 5000 })));
        let fits = png_of(4096, 1, png::ColorType::Grayscale, png::BitDepth::Eight, &[0; 4096], None);
        assert!(Picture::from_png(&fits).is_ok());
    }
}
