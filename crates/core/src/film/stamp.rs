//! The date in the corner of a photo, like old cameras printed it.
//!
//! Sizes, place and colours are those of the official app, which writes it on
//! photos of 4144 × 3088 pixels. Its logo next to the date is left out.

use std::io::Cursor;

use flashback_ports::datetime::LocalDateTime;

use super::Film;

/// The digits 0 to 9 and an apostrophe, twice as large as needed.
const SHEET: &[u8] = include_bytes!("../../assets/stamp/digits.png");
const SHEET_SCALE: f32 = 2.0;
const CELL: usize = 80;
const TALL: usize = 96;
const APOSTROPHE: usize = 10;

/// Longest side of the photos that the sizes below are made for.
const PHOTO: f32 = 4144.0;
const FONT_SIZE: f32 = 48.0;
const ADVANCE: f32 = 39.17;
/// Four spaces between year and month.
const GAP: f32 = 38.36;
/// From the right and the lower edge.
const MARGIN: (f32, f32) = (192.0, 96.0);
/// Softens the edges like light on film.
const BLUR: f32 = 1.6;
const OPACITY: f32 = 0.7;

#[derive(Debug, thiserror::Error)]
#[error("the digits of the date are damaged")]
pub struct StampError;

/// The digits, ready to be used on many photos.
pub struct Digits(Vec<u8>);

impl Digits {
    pub fn new() -> Result<Self, StampError> {
        decode().map(Self).ok_or(StampError)
    }

    /// The average of a small square of the sheet, 0 to 1.
    fn sample(&self, digit: usize, x: f32, y: f32, side: f32) -> f32 {
        const STEPS: usize = 4;
        let at = |start: f32, step: usize| start + (step as f32 + 0.5) / STEPS as f32 * side;
        let mut sum = 0;
        for (x, y) in (0..STEPS * STEPS).map(|i| (at(x, i % STEPS), at(y, i / STEPS))) {
            if x >= 0.0 && y >= 0.0 && (x as usize) < CELL && (y as usize) < TALL {
                let row = y as usize * CELL * (APOSTROPHE + 1);
                sum += u32::from(self.0[row + digit * CELL + x as usize]);
            }
        }
        sum as f32 / (STEPS * STEPS * 255) as f32
    }
}

/// The date for photos of one film, size and month.
pub struct Stamp {
    photo_width: usize,
    left: usize,
    top: usize,
    width: usize,
    /// How much of the colour each pixel gets, 0 to 1.
    strength: Vec<f32>,
    colour: [f32; 3],
}

impl Stamp {
    /// Year and month, for example `'26 08`. The size is that of the upright
    /// photo.
    pub fn new(digits: &Digits, film: Film, date: &LocalDateTime, size: (u32, u32)) -> Self {
        let (photo_width, photo_height) = (size.0 as usize, size.1 as usize);
        let scale = photo_width.max(photo_height) as f32 / PHOTO;
        let (year, month, _) = date.date();
        let (year, month) = (usize::from(year), usize::from(month));
        let text = [
            (APOSTROPHE, 0.0),
            (year / 10 % 10, ADVANCE),
            (year % 10, 2.0 * ADVANCE),
            (month / 10, 3.0 * ADVANCE + GAP),
            (month % 10, 4.0 * ADVANCE + GAP),
        ];
        let text_width = (5.0 * ADVANCE + GAP) * scale;

        // Room for the soft edge on every side.
        let edge = (3.0 * BLUR * scale).ceil();
        let place = |photo: usize, margin: f32, length: f32| {
            (photo as f32 - margin * scale - length - edge).max(0.0) as usize
        };
        let left = place(photo_width, MARGIN.0, text_width);
        let top = place(photo_height, MARGIN.1, FONT_SIZE * scale);
        let width = ((text_width + 2.0 * edge).ceil() as usize).min(photo_width - left);
        let height = ((FONT_SIZE * scale + 2.0 * edge).ceil() as usize).min(photo_height - top);

        let step = SHEET_SCALE / scale;
        let mut strength = vec![0.0; width * height];
        for (digit, start) in text {
            for (index, value) in strength.iter_mut().enumerate() {
                let x = ((index % width) as f32 - edge - start * scale) * step;
                let y = ((index / width) as f32 - edge) * step;
                if x > -step && x < CELL as f32 {
                    *value += digits.sample(digit, x, y, step) * OPACITY;
                }
            }
        }
        blur(&mut strength, width, BLUR * scale);

        Self {
            photo_width,
            left,
            top,
            width,
            strength,
            colour: match film {
                Film::Mono => [204.0; 3],
                Film::Classic
                | Film::Cine
                | Film::Beta
                | Film::Gold
                | Film::RetroHaze
                | Film::Sample => [255.0, 76.5, 25.5],
            },
        }
    }

    /// Prints on a group of rows, of which the first has this number.
    pub fn apply(&self, first_row: usize, rgb: &mut [u8]) {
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

    const WIDTH: usize = 2072;
    const HEIGHT: usize = 1544;

    fn printed(date: &str, film: Film, (width, height): (usize, usize), rows: usize) -> Vec<u8> {
        let date = LocalDateTime::parse(date).unwrap();
        let size = (width as u32, height as u32);
        let stamp = Stamp::new(&Digits::new().unwrap(), film, &date, size);
        let mut photo = vec![0; width * height * 3];
        for (band, pixels) in photo.chunks_mut(rows * width * 3).enumerate() {
            stamp.apply(band * rows, pixels);
        }
        photo
    }

    /// Left, top, right and bottom of what was printed.
    fn bounds(photo: &[u8], width: usize) -> (usize, usize, usize, usize) {
        let inked = photo
            .chunks(3)
            .enumerate()
            .filter(|(_, pixel)| pixel[0] > 60);
        inked.fold((width, usize::MAX, 0, 0), |found, (index, _)| {
            let (x, y) = (index % width, index / width);
            (
                found.0.min(x),
                found.1.min(y),
                found.2.max(x),
                found.3.max(y),
            )
        })
    }

    #[test]
    fn stands_in_the_lower_right_corner() {
        for (width, height) in [(WIDTH, HEIGHT), (HEIGHT, WIDTH)] {
            let photo = printed("2028-08-01T00:00:00", Film::Gold, (width, height), 32);
            let (left, top, right, bottom) = bounds(&photo, width);
            assert!((width - 96 - 6..width - 96).contains(&right), "{right}");
            assert!((height - 48 - 3..height - 46).contains(&bottom), "{bottom}");
            assert!((22..=28).contains(&(bottom - top)), "{top} {bottom}");
            assert!((100..=118).contains(&(right - left)), "{left} {right}");
        }
    }

    #[test]
    fn does_not_depend_on_the_groups_of_rows() {
        let print = |rows| printed("2026-08-12T00:00:00", Film::Gold, (WIDTH, HEIGHT), rows);
        let whole = print(HEIGHT);
        assert!(print(1) == whole && print(32) == whole && print(7) == whole);
    }

    #[test]
    fn months_and_films_differ() {
        let print = |date, film| printed(date, film, (WIDTH, HEIGHT), HEIGHT);
        let august = print("2026-08-12T00:00:00", Film::Gold);
        assert!(august != print("2026-09-12T00:00:00", Film::Gold));
        assert!(august == print("2026-08-30T23:00:00", Film::Classic));
        let strongest = |photo: &[u8]| photo.chunks(3).max().map(<[u8]>::to_vec).unwrap();
        let orange = strongest(&august);
        assert!(
            orange[0] > 150 && orange[1] < 70 && orange[2] < 30,
            "{orange:?}"
        );
        let grey = strongest(&print("2026-08-12T00:00:00", Film::Mono));
        assert!(grey[0] > 120 && grey[0] == grey[2], "{grey:?}");
    }

    #[test]
    fn tiny_photos_are_no_problem() {
        for size in [(1, 1), (3, 200), (215, 149)] {
            printed("2026-08-12T00:00:00", Film::Gold, size, 1);
        }
    }
}
