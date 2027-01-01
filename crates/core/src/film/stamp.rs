//! The date on a photo, like old cameras printed it.
//!
//! The usual size, place and colours are those of the official app, which
//! writes it on photos of 4144 × 3088 pixels. Its logo next to the date is left
//! out. The digits come with the app or from a font of the user.

use std::io::Cursor;

use flashback_ports::fonts::FontStore;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Vector;
use swash::{FontRef, GlyphId};

/// The digits 0 to 9 and an apostrophe, twice as large as needed.
const SHEET: &[u8] = include_bytes!("../../assets/stamp/digits.png");
const SHEET_SCALE: f32 = 2.0;
const CELL: usize = 80;
const TALL: usize = 96;
const APOSTROPHE: usize = 10;

/// Longest side of the photos that the sizes below are made for.
pub const PHOTO: f32 = 4144.0;
/// Height of the digits.
pub const FONT_SIZE: f32 = 48.0;
const ADVANCE: f32 = 39.17;
/// Four spaces between year and month.
const GAP: f32 = 38.36;
/// From the side and from the upper or lower edge.
pub const MARGIN: (f32, f32) = (192.0, 96.0);
/// Softens the edges like light on film.
const BLUR: f32 = 1.6;
const OPACITY: f32 = 0.7;

/// The space between two words in a font of the user, as a share of its size.
const FONT_GAP: f32 = 0.35;
/// How far letters may stick out of their place, as a share of the font size.
const SLANT: f32 = 0.3;

#[derive(Debug, thiserror::Error)]
#[error("the digits of the date are damaged")]
pub struct StampError;

/// Digits that are ready to be used on many photos.
pub struct Letters(Kind);

enum Kind {
    Sheet(Vec<u8>),
    Font(Font),
}

/// A font of the user. All lengths are for a font size of 1.
struct Font {
    file: Vec<u8>,
    /// Above and below the line on which the digits stand.
    above: f32,
    below: f32,
}

impl Letters {
    /// The digits that come with the app.
    pub fn digital() -> Result<Self, StampError> {
        let sheet = decode().ok_or(StampError)?;
        Ok(Self(Kind::Sheet(sheet)))
    }

    /// `None` if this is not a font or has no digits.
    pub fn of_font(file: Vec<u8>) -> Option<Self> {
        /// Large enough to measure without rounding.
        const SIZE: f32 = 1000.0;
        let font = FontRef::from_index(&file, 0)?;
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(font).size(SIZE).build();
        let (mut above, mut below) = (0f32, 0f32);
        for digit in '0'..='9' {
            let glyph = glyph(&font, digit)?;
            let bounds = scaler.scale_outline(glyph)?.bounds();
            above = above.max(bounds.max.y / SIZE);
            below = below.max(-bounds.min.y / SIZE);
        }
        let fits = |length: f32| length.is_finite() && length < 4.0;
        (above > 0.05 && fits(above) && fits(below)).then_some(Self(Kind::Font(Font {
            file,
            above,
            below,
        })))
    }

    /// The font with this file name; without a name, or if it cannot be used,
    /// the digits of the app.
    pub fn load(name: &str, fonts: &dyn FontStore) -> Result<Self, StampError> {
        if name.is_empty() {
            return Self::digital();
        }
        let font = fonts.read(name).map(Self::of_font);
        match font {
            Ok(Some(letters)) => return Ok(letters),
            Ok(None) => tracing::warn!(name, "this font has no digits"),
            Err(error) => tracing::warn!(%error, name, "this font cannot be read"),
        }
        Self::digital()
    }

    /// Places every letter of some words. `scale` is 1 for the usual size.
    pub fn line(&self, words: &[String], scale: f32) -> Line<'_> {
        let mut letters = Vec::new();
        let mut width = 0.0;
        let (below, slant) = match &self.0 {
            Kind::Sheet(_) => {
                for (word, text) in words.iter().enumerate() {
                    let first = letters.len() as f32 * ADVANCE + word as f32 * GAP;
                    letters.extend(text.chars().enumerate().map(|(index, letter)| {
                        let cell = letter
                            .to_digit(10)
                            .map_or(APOSTROPHE, |digit| digit as usize);
                        (cell as GlyphId, (first + index as f32 * ADVANCE) * scale)
                    }));
                }
                let gaps = words.len().saturating_sub(1) as f32 * GAP;
                width = (letters.len() as f32 * ADVANCE + gaps) * scale;
                (0.0, 0.0)
            }
            Kind::Font(font) => {
                let size = font.size(scale);
                // It was read before.
                if let Some(face) = FontRef::from_index(&font.file, 0) {
                    let metrics = face.glyph_metrics(&[]).scale(size);
                    for (word, text) in words.iter().enumerate() {
                        if word > 0 {
                            width += FONT_GAP * size;
                        }
                        // A font may not have an apostrophe.
                        for letter in text.chars().filter_map(|letter| glyph(&face, letter)) {
                            letters.push((letter, width));
                            width += metrics.advance_width(letter);
                        }
                    }
                }
                (font.below * size, SLANT * size)
            }
        };
        Line {
            source: self,
            letters,
            scale,
            width,
            below,
            slant,
        }
    }
}

impl Font {
    /// So that its digits are as high as those of the app.
    fn size(&self, scale: f32) -> f32 {
        FONT_SIZE * scale / self.above
    }
}

/// `None` if the font does not have this letter.
fn glyph(font: &FontRef<'_>, letter: char) -> Option<GlyphId> {
    Some(font.charmap().map(letter)).filter(|glyph| *glyph != 0)
}

/// Words with a size, but not yet in a place.
pub struct Line<'a> {
    source: &'a Letters,
    /// Number of the letter and where it starts.
    letters: Vec<(GlyphId, f32)>,
    scale: f32,
    pub width: f32,
    /// How far digits go below the line on which they stand.
    below: f32,
    /// How far they may go beyond the sides.
    slant: f32,
}

/// Where to print on a picture and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Width and height of the picture.
    pub picture: (usize, usize),
    /// Where the text ends, or starts if `starts`.
    pub x: f32,
    pub starts: bool,
    /// The line on which the digits stand.
    pub y: f32,
    /// Like light on film, and not like ink on paper.
    pub soft: bool,
    pub colour: [f32; 3],
}

/// A date for photos of one size and month.
pub struct Stamp {
    photo_width: usize,
    left: usize,
    top: usize,
    width: usize,
    /// How much of the colour each pixel gets, 0 to 1.
    strength: Vec<f32>,
    colour: [f32; 3],
}

impl Line<'_> {
    pub fn height(&self) -> f32 {
        FONT_SIZE * self.scale
    }

    pub fn print(&self, place: &Place) -> Stamp {
        let (photo_width, photo_height) = place.picture;
        let sigma = if place.soft { BLUR * self.scale } else { 0.0 };
        // Room for the soft edge on every side.
        let edge = (3.0 * sigma + self.slant).ceil();
        let start = |start: f32, photo: usize| (start.max(0.0) as usize).min(photo);
        let text = if place.starts {
            place.x - edge
        } else {
            place.x - self.width - edge
        };
        let left = start(text, photo_width);
        let top = start(place.y - FONT_SIZE * self.scale - edge, photo_height);
        let width = ((self.width + 2.0 * edge).ceil() as usize).min(photo_width - left);
        let height = FONT_SIZE * self.scale + self.below + 2.0 * edge;
        let height = (height.ceil() as usize).min(photo_height - top);

        let mut strength = vec![0.0; width * height];
        if width > 0 && height > 0 {
            match &self.source.0 {
                Kind::Sheet(sheet) => self.draw_digits(sheet, edge, width, &mut strength),
                Kind::Font(font) => self.draw_font(font, edge, width, &mut strength),
            }
            if place.soft {
                for value in &mut strength {
                    *value *= OPACITY;
                }
                blur(&mut strength, width, sigma);
            }
        }
        Stamp {
            photo_width,
            left,
            top,
            width,
            strength,
            colour: place.colour,
        }
    }

    fn draw_digits(&self, sheet: &[u8], edge: f32, width: usize, strength: &mut [f32]) {
        let step = SHEET_SCALE / self.scale;
        for (digit, start) in &self.letters {
            for (index, value) in strength.iter_mut().enumerate() {
                let x = ((index % width) as f32 - edge - start) * step;
                let y = ((index / width) as f32 - edge) * step;
                if x > -step && x < CELL as f32 {
                    *value += sample(sheet, usize::from(*digit), x, y, step);
                }
            }
        }
    }

    fn draw_font(&self, font: &Font, edge: f32, width: usize, strength: &mut [f32]) {
        let Some(face) = FontRef::from_index(&font.file, 0) else {
            return;
        };
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(face).size(font.size(self.scale)).build();
        let line = edge + FONT_SIZE * self.scale;
        for (glyph, start) in &self.letters {
            let x = edge + start;
            let drawn = Render::new(&[Source::Outline])
                .offset(Vector::new(x.fract(), -line.fract()))
                .render(&mut scaler, *glyph);
            let Some(drawn) = drawn else {
                continue;
            };
            let place = drawn.placement;
            let (left, top) = (x as i32 + place.left, line as i32 - place.top);
            let rows = drawn.data.chunks_exact(place.width.max(1) as usize);
            for (y, row) in (top..).zip(rows) {
                for (x, ink) in (left..).zip(row) {
                    let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
                        continue;
                    };
                    if x < width
                        && let Some(value) = strength.get_mut(y * width + x)
                    {
                        *value = (*value + f32::from(*ink) / 255.0).min(1.0);
                    }
                }
            }
        }
    }
}

impl Stamp {
    /// Prints on a group of rows, of which the first has this number.
    pub fn apply(&self, first_row: usize, rgb: &mut [u8]) {
        if self.width == 0 {
            return;
        }
        for (y, line) in self.strength.chunks_exact(self.width).enumerate() {
            let Some(row) = (self.top + y).checked_sub(first_row) else {
                continue;
            };
            let start = (row * self.photo_width + self.left) * 3;
            let Some(pixels) = rgb.get_mut(start..start + self.width * 3) else {
                return;
            };
            for (pixel, strength) in pixels.as_chunks_mut::<3>().0.iter_mut().zip(line) {
                for (value, colour) in pixel.iter_mut().zip(self.colour) {
                    let old = f32::from(*value);
                    // `as` keeps the value between 0 and 255.
                    *value = (old + (colour - old) * strength + 0.5) as u8;
                }
            }
        }
    }
}

/// The average of a small square of the sheet, 0 to 1.
fn sample(sheet: &[u8], digit: usize, x: f32, y: f32, side: f32) -> f32 {
    const STEPS: usize = 4;
    let at = |start: f32, step: usize| start + (step as f32 + 0.5) / STEPS as f32 * side;
    let mut sum = 0;
    for (x, y) in (0..STEPS * STEPS).map(|i| (at(x, i % STEPS), at(y, i / STEPS))) {
        if x >= 0.0 && y >= 0.0 && (x as usize) < CELL && (y as usize) < TALL {
            let row = y as usize * CELL * (APOSTROPHE + 1);
            sum += u32::from(sheet[row + digit * CELL + x as usize]);
        }
    }
    sum as f32 / (STEPS * STEPS * 255) as f32
}

/// Gaussian blur, first along the rows and then along the columns.
fn blur(values: &mut [f32], width: usize, sigma: f32) {
    let reach = (3.0 * sigma).ceil() as usize;
    let weights: Vec<f32> = (0..=reach)
        .map(|distance| (-0.5 * (distance as f32 / sigma).powi(2)).exp())
        .collect();
    let total = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    let height = values.len() / width;
    for (count, length, step, jump) in [(height, width, 1, width), (width, height, width, 1)] {
        for line in 0..count {
            let first = line * jump;
            let old: Vec<f32> = (0..length).map(|i| values[first + i * step]).collect();
            for i in 0..length {
                let at = |i: Option<usize>| i.and_then(|i| old.get(i)).unwrap_or(&0.0);
                let sides = weights
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(distance, weight)| {
                        weight * (at(i.checked_sub(distance)) + at(Some(i + distance)))
                    });
                values[first + i * step] = (weights[0] * old[i] + sides.sum::<f32>()) / total;
            }
        }
    }
}

fn decode() -> Option<Vec<u8>> {
    let mut reader = png::Decoder::new(Cursor::new(SHEET)).read_info().ok()?;
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut bytes).ok()?;
    let expected = (
        info.width as usize,
        info.height as usize,
        info.color_type,
        info.bit_depth,
    ) == (
        CELL * (APOSTROPHE + 1),
        TALL,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
    );
    expected.then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest picture that has the line at its lower right.
    fn print(letters: &Letters, text: &str, scale: f32, soft: bool) -> (Stamp, f32) {
        let words: Vec<_> = text.split(' ').map(str::to_owned).collect();
        let line = letters.line(&words, scale);
        let place = Place {
            picture: (1000, 400),
            x: 900.0,
            starts: false,
            y: 300.0,
            soft,
            colour: [255.0; 3],
        };
        (line.print(&place), line.width)
    }

    /// Left, top, right and bottom of what was printed.
    fn bounds(stamp: &Stamp) -> [usize; 4] {
        let mut photo = vec![0; 1000 * 400 * 3];
        stamp.apply(0, &mut photo);
        let inked = photo.chunks(3).enumerate().filter(|(_, rgb)| rgb[0] > 100);
        inked.fold([usize::MAX, usize::MAX, 0, 0], |found, (index, _)| {
            let (x, y) = (index % 1000, index / 1000);
            let [left, top, right, bottom] = found;
            [left.min(x), top.min(y), right.max(x), bottom.max(y)]
        })
    }

    /// A font that only has squares: digits of 1 em and advance 1.2 em.
    fn squares() -> Vec<u8> {
        include_bytes!("../../tests/data/squares.ttf").to_vec()
    }

    #[test]
    fn digits_stand_on_the_line() {
        let digital = Letters::digital().unwrap();
        for (scale, soft) in [(1.0, false), (2.5, true), (0.5, false)] {
            let (stamp, width) = print(&digital, "08 26", scale, soft);
            let [left, top, right, bottom] = bounds(&stamp);
            let near =
                |found: usize, wanted: f32| (found as f32 - wanted).abs() < 8.0 * scale + 2.0;
            assert!(near(right, 900.0) && near(left, 900.0 - width), "{scale}");
            assert!(near(bottom, 300.0) && near(top, 300.0 - 48.0 * scale));
        }
    }

    #[test]
    fn fonts_are_as_high_as_the_digits_of_the_app() {
        let font = Letters::of_font(squares()).unwrap();
        let (stamp, width) = print(&font, "'26 08", 1.0, false);
        let [left, top, right, bottom] = bounds(&stamp);
        // The font has no apostrophe.
        assert!((width - 48.0 * (4.0 * 1.2 + 0.35)).abs() < 0.1, "{width}");
        assert_eq!((top, bottom), (252, 299));
        assert!(left.abs_diff(900 - width as usize) <= 1, "{left}");
        assert!(
            (right as f32 - (900.0 - 0.2 * 48.0)).abs() <= 1.5,
            "{right}"
        );
    }

    #[test]
    fn only_fonts_with_digits_are_used() {
        assert!(Letters::of_font(Vec::new()).is_none());
        assert!(Letters::of_font(SHEET.to_vec()).is_none());
        let font = squares();
        for length in 0..font.len() {
            // Anything but a panic.
            let _ = Letters::of_font(font[..length].to_vec());
        }
    }
}
