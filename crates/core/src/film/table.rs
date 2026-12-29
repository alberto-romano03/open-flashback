//! A table of 64 × 64 × 64 colours, as it is stored in the picture of a filter.
//!
//! The picture has 8 × 8 tiles for blue. In each, red goes from left to right
//! and green from top to bottom.

use std::io::Cursor;

pub(super) const EDGE: usize = 64;
const TILES: usize = 8;
const PICTURE: usize = TILES * EDGE;

/// The colours in the order of the pixels of the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table(Box<[[u8; 3]]>);

impl Table {
    /// Asks for every colour. Red, green and blue go from 0 to 1.
    pub fn new(colour: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        let colours = (0..PICTURE * PICTURE).map(|pixel| {
            let colour = colour(input(pixel).map(|value| value / 255.0));
            // `as` keeps the value between 0 and 255.
            colour.map(|value| (value * 255.0 + 0.5) as u8)
        });
        Self(colours.collect())
    }

    /// Changes nothing.
    pub fn neutral() -> Self {
        Self::new(|colour| colour)
    }

    /// `None` if the file is no filter.
    pub fn decode(png: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        if (info.width as usize, info.height as usize) != (PICTURE, PICTURE) {
            return None;
        }
        let mut bytes = vec![0; reader.output_buffer_size()?];
        let kind = reader.next_frame(&mut bytes).ok()?.color_type;
        let colours: Box<[_]> = match kind {
            png::ColorType::Rgb => bytes.as_chunks::<3>().0.into(),
            png::ColorType::Rgba => {
                let pixels = bytes.as_chunks::<4>().0.iter();
                pixels
                    .map(|[red, green, blue, _]| [*red, *green, *blue])
                    .collect()
            }
            png::ColorType::Grayscale => bytes.iter().map(|grey| [*grey; 3]).collect(),
            png::ColorType::GrayscaleAlpha => {
                let pixels = bytes.as_chunks::<2>().0.iter();
                pixels.map(|[grey, _]| [*grey; 3]).collect()
            }
            png::ColorType::Indexed => return None,
        };
        (colours.len() == PICTURE * PICTURE).then_some(Self(colours))
    }

    /// The table as a PNG file.
    pub fn encode(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, PICTURE as u32, PICTURE as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(self.0.as_flattened())?;
        writer.finish()?;
        Ok(file)
    }

    /// The colour for red, green and blue from 0 to 63.
    pub(super) fn entry(&self, [red, green, blue]: [usize; 3]) -> [f32; 3] {
        let x = blue % TILES * EDGE + red;
        let y = blue / TILES * EDGE + green;
        self.0[y * PICTURE + x].map(f32::from)
    }

    pub(super) fn colours(&self) -> &[[u8; 3]] {
        &self.0
    }

    /// Changes every colour. Gets what comes in and what comes out so far, from
    /// 0 to 255.
    pub(super) fn map(&self, change: impl Fn([f32; 3], [f32; 3]) -> [f32; 3]) -> Self {
        let colours = self.0.iter().enumerate();
        let changed = colours.map(|(pixel, colour)| {
            let changed = change(input(pixel), colour.map(f32::from));
            changed.map(|value| (value + 0.5) as u8)
        });
        Self(changed.collect())
    }
}

/// The colour whose place is this pixel, from 0 to 255.
fn input(pixel: usize) -> [f32; 3] {
    let (x, y) = (pixel % PICTURE, pixel / PICTURE);
    [x % EDGE, y % EDGE, y / EDGE * TILES + x / EDGE]
        .map(|value| value as f32 * 255.0 / (EDGE - 1) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_survives_its_file() {
        let table = Table::new(|[red, green, blue]| [blue, red * 0.5, 1.0 - green]);
        let file = table.encode().unwrap();
        assert_eq!(Table::decode(&file), Some(table));
        assert_eq!(Table::decode(&file[..500]), None);
    }

    #[test]
    fn every_colour_has_its_place() {
        let neutral = Table::neutral();
        assert_eq!(neutral.entry([0, 0, 0]), [0.0; 3]);
        assert_eq!(neutral.entry([63, 63, 63]), [255.0; 3]);
        assert_eq!(neutral.entry([21, 42, 63]), [85.0, 170.0, 255.0]);
        assert_eq!(neutral.map(|input, _| input), neutral);
    }
}
