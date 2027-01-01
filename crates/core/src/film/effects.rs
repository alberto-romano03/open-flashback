//! What lens and film do around the colours: light that spreads, fringes, dark
//! corners and grain.
//!
//! A photo is developed in groups of rows, so nothing here may look at other
//! rows of what is being developed. Light that spreads comes from a small copy
//! of the photo instead, which is blurred. All sizes are fractions of the
//! photo, so that a preview looks like the result.

use flashback_ports::filters::Effects;
use flashback_ports::image::{Area, ImageCodec, ImageError, Picture};

use super::look::Look;

/// The longest side of the copy for the light.
const SMALL: u32 = 384;
/// Red gets larger and blue smaller by this share.
const FRINGE: f32 = 0.0016;
/// Grains along the short side of a photo.
const GRAINS: f32 = 900.0;
/// Side of the pattern of grain, which repeats.
const PATTERN: usize = 512;

/// What is developed: a photo of any size, or a part of it. All numbers are
/// pixels of that size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Size of the whole photo.
    pub photo: (f32, f32),
    /// Left and upper edge of what is developed.
    pub from: (f32, f32),
    /// Its width.
    pub width: usize,
    /// The part of the photo that stays: left, top, width and height. Its
    /// corners get darker, and not those of the whole photo.
    pub kept: [f32; 4],
}

impl View {
    /// A photo in this size.
    pub fn whole((width, height): (u32, u32)) -> Self {
        let size = (width as f32, height as f32);
        Self {
            photo: size,
            from: (0.0, 0.0),
            width: width as usize,
            kept: [0.0, 0.0, size.0, size.1],
        }
    }
}

/// The effects for one photo.
pub struct Finish<'a> {
    effects: Effects,
    view: View,
    /// The photo before it is developed, for the fringes, and where it starts.
    photo: Option<(&'a Picture, (f32, f32))>,
    glow: Option<Glow>,
    grain: Option<Grain>,
}

/// Which photos an effect needs.
pub fn needs_photo(effects: Effects) -> bool {
    effects.aberration
}

pub fn needs_small(effects: Effects) -> bool {
    effects.bloom || effects.halation
}

/// Works also with a version of the photo that is not in full size.
pub fn small_copy(codec: &dyn ImageCodec, photo: &Picture) -> Result<Picture, ImageError> {
    let long = photo.width.max(photo.height);
    if long <= SMALL {
        return Ok(photo.clone());
    }
    let whole = Area {
        left: 0.0,
        top: 0.0,
        width: f64::from(photo.width),
        height: f64::from(photo.height),
    };
    let side = |length: u32| (length * SMALL / long).max(1);
    codec.resize(photo, whole, (side(photo.width), side(photo.height)))
}

/// The same from the file of a photo, without decoding all of it.
pub fn small_copy_of_jpeg(codec: &dyn ImageCodec, jpeg: &[u8]) -> Result<Picture, ImageError> {
    let (width, height) = codec.size(jpeg)?;
    let long = width.max(height).max(1);
    let side = |length: u32| (length * SMALL / long).max(1);
    let photo = codec.decode(jpeg, Some((side(width), side(height))))?;
    small_copy(codec, &photo)
}

impl<'a> Finish<'a> {
    /// `small` is a copy of the whole photo for which [`needs_small`] asks.
    /// `photo` has the size of the view, and may also be only a part of it that
    /// starts at a certain place. `seed` is any number that belongs to the
    /// photo, so that its grain is its own.
    pub fn new(
        look: &Look,
        view: View,
        photo: Option<(&'a Picture, (f32, f32))>,
        small: Option<&Picture>,
        seed: usize,
    ) -> Self {
        let effects = look.effects();
        Self {
            effects,
            view,
            photo: photo.filter(|_| effects.aberration),
            glow: small
                .filter(|_| needs_small(effects))
                .map(|small| Glow::new(look, small)),
            grain: effects.grain.then(|| Grain::new(seed)),
        }
    }

    /// Develops a group of rows.
    pub fn develop(&self, look: &Look, first_row: usize, rgb: &mut [u8]) {
        self.split(first_row, rgb);
        look.apply(rgb);
        self.finish(first_row, rgb);
    }

    /// The glass bends every colour in another way. That happens before the
    /// light gets to the film.
    fn split(&self, first_row: usize, rgb: &mut [u8]) {
        let Some((photo, start)) = self.photo else {
            return;
        };
        let (left, top) = self.view.from;
        let (width, height) = self.view.photo;
        let (middle_x, middle_y) = middle([0.0, 0.0, width, height]);
        for (row, pixels) in rgb.chunks_exact_mut(self.view.width * 3).enumerate() {
            let down = (first_row + row) as f32 + top - middle_y;
            for (x, pixel) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let right = x as f32 + left - middle_x;
                for (channel, size) in [(0, 1.0 - FRINGE), (2, 1.0 + FRINGE)] {
                    let place = (
                        middle_x + right * size - start.0,
                        middle_y + down * size - start.1,
                    );
                    pixel[channel] = sample(photo, place, channel);
                }
            }
        }
    }

    fn finish(&self, first_row: usize, rgb: &mut [u8]) {
        if self.glow.is_none() && self.grain.is_none() && !self.effects.vignette {
            return;
        }
        let (width, height) = self.view.photo;
        let (left, top) = self.view.from;
        let (middle_x, middle_y) = middle(self.view.kept);
        let (to_x, to_y) = (middle_x - self.view.kept[0], middle_y - self.view.kept[1]);
        let corner = to_x * to_x + to_y * to_y;
        let grains = GRAINS / width.min(height).max(1.0);
        for (row, pixels) in rgb.chunks_exact_mut(self.view.width * 3).enumerate() {
            let y = (first_row + row) as f32 + top;
            let glow = self.glow.as_ref().map(|glow| glow.row(y / height));
            for (x, pixel) in pixels.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let x = x as f32 + left;
                let mut colour = pixel.map(|value| f32::from(value) / 255.0);
                if let Some(glow) = &glow {
                    let light = glow.at(x / width);
                    // Like a second photo on the same film: never above white.
                    for (value, light) in colour.iter_mut().zip(light) {
                        *value += (1.0 - *value) * light;
                    }
                }
                if self.effects.vignette {
                    let (right, down) = (x - middle_x, y - middle_y);
                    // What is further away will be cut off.
                    let far = ((right * right + down * down) / corner.max(1.0)).min(1.0);
                    colour = colour.map(|value| value * (1.0 - 0.5 * far * far));
                }
                if let Some(grain) = &self.grain {
                    let [red, green, blue] = colour;
                    let brightness = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
                    // Black and white have less of it.
                    let room = 0.25 + 3.0 * brightness * (1.0 - brightness);
                    let grain = grain.at(x * grains, y * grains) * room * 0.075;
                    colour = colour.map(|value| value + grain);
                }
                *pixel = colour.map(|value| (value * 255.0 + 0.5) as u8);
            }
        }
    }
}

/// The pixel in the middle of a part.
fn middle([left, top, width, height]: [f32; 4]) -> (f32, f32) {
    (left + (width - 1.0) / 2.0, top + (height - 1.0) / 2.0)
}

/// One colour between four pixels.
fn sample(photo: &Picture, (x, y): (f32, f32), channel: usize) -> u8 {
    let (width, height) = (photo.width as usize, photo.height as usize);
    let (x, y) = (
        x.clamp(0.0, (width - 1) as f32),
        y.clamp(0.0, (height - 1) as f32),
    );
    let (left, top) = (x as usize, y as usize);
    let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
    let at = |x: usize, y: usize| f32::from(photo.rgb[(y * width + x) * 3 + channel]);
    let across = |y: usize| at(left, y) + (at(right, y) - at(left, y)) * x.fract();
    let (above, below) = (across(top), across(bottom));
    (above + (below - above) * y.fract() + 0.5) as u8
}

/// Light that spreads from the bright parts.
struct Glow {
    width: usize,
    height: usize,
    light: Vec<[f32; 3]>,
}

impl Glow {
    fn new(look: &Look, small: &Picture) -> Self {
        let mut developed = small.rgb.clone();
        look.apply(&mut developed);
        let (width, height) = (small.width as usize, small.height as usize);
        let bright: Vec<_> = developed
            .as_chunks::<3>()
            .0
            .iter()
            .map(|pixel| {
                let colour = pixel.map(|value| f32::from(value) / 255.0);
                let most = colour.into_iter().fold(0.0, f32::max);
                let above = ((most - 0.72) / 0.28).clamp(0.0, 1.0);
                colour.map(|value| value * above * above)
            })
            .collect();
        let long = width.max(height);
        let mut light = vec![[0.0; 3]; bright.len()];
        // `inside` is how much of it the bright parts get themselves.
        let mut add = |radius: usize, tint: [f32; 3], inside: f32| {
            let mut spread = bright.clone();
            blur(&mut spread, width, height, radius.max(1));
            for ((light, spread), bright) in light.iter_mut().zip(spread).zip(&bright) {
                for c in 0..3 {
                    let spread = (spread[c] - bright[c] * (1.0 - inside)).max(0.0);
                    light[c] = (light[c] + spread * tint[c]).min(1.0);
                }
            }
        };
        let effects = look.effects();
        if effects.bloom {
            add(long / 28, [0.4; 3], 1.0);
        }
        if effects.halation {
            // The film sends the light back once more, and red gets furthest. It
            // shows around a lamp, and not in the middle of a white cloud.
            let tint = if look.is_colourless() {
                [0.4; 3]
            } else {
                [0.95, 0.24, 0.05]
            };
            add(long / 110, tint, 0.0);
        }
        Self {
            width,
            height,
            light,
        }
    }

    /// The light at this height, from 0 to 1.
    fn row(&self, y: f32) -> GlowRow {
        let y = y.clamp(0.0, 1.0) * (self.height - 1) as f32;
        let (top, share) = (y as usize, y.fract());
        let row = |y: usize| self.light.chunks_exact(self.width).nth(y);
        let above = row(top).unwrap_or_default();
        let below = row(top + 1).unwrap_or(above);
        let mixed = above
            .iter()
            .zip(below)
            .map(|(above, below)| mix(*above, *below, share));
        GlowRow(mixed.collect())
    }
}

struct GlowRow(Vec<[f32; 3]>);

impl GlowRow {
    fn at(&self, x: f32) -> [f32; 3] {
        let x = x.clamp(0.0, 1.0) * (self.0.len() - 1) as f32;
        let left = self.0[x as usize];
        let right = self.0.get(x as usize + 1).copied().unwrap_or(left);
        mix(left, right, x.fract())
    }
}

fn mix(a: [f32; 3], b: [f32; 3], share: f32) -> [f32; 3] {
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * share)
}

/// Three simple blurs look like a soft one.
fn blur(light: &mut [[f32; 3]], width: usize, height: usize, radius: usize) {
    let mut line = Vec::with_capacity(width.max(height));
    for _ in 0..3 {
        for row in light.chunks_exact_mut(width) {
            blur_line(row, 0, 1, width, radius, &mut line);
        }
        for column in 0..width {
            blur_line(light, column, width, height, radius, &mut line);
        }
    }
}

/// Every value becomes the mean of its neighbours. The edge goes on outside.
fn blur_line(
    light: &mut [[f32; 3]],
    start: usize,
    step: usize,
    length: usize,
    radius: usize,
    line: &mut Vec<[f32; 3]>,
) {
    line.clear();
    line.extend((0..length).map(|place| light[start + place * step]));
    let at = |place: isize| line[place.clamp(0, length as isize - 1) as usize];
    let reach = radius as isize;
    let share = 1.0 / (2 * radius + 1) as f32;
    let mut sum = [0.0; 3];
    for place in -reach..=reach {
        let value = at(place);
        sum = std::array::from_fn(|c| sum[c] + value[c]);
    }
    for place in 0..length as isize {
        light[start + place as usize * step] = sum.map(|sum| sum * share);
        let (new, old) = (at(place + reach + 1), at(place - reach));
        sum = std::array::from_fn(|c| sum[c] + new[c] - old[c]);
    }
}

/// A pattern of soft specks between -1 and 1.
struct Grain {
    pattern: Box<[f32]>,
    /// Where this photo starts in it.
    start: usize,
}

impl Grain {
    fn new(seed: usize) -> Self {
        // The same numbers every time: a photo looks the same tomorrow.
        let mut state = 0x2545_f491_u32;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        // The sum of two is more often close to the middle.
        let pattern = (0..PATTERN * PATTERN).map(|_| noise() * 0.6 + noise() * 0.6);
        Self {
            pattern: pattern.collect(),
            start: seed.wrapping_mul(0x9e37_79b1) >> 7,
        }
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let (left, top) = (x as usize, y as usize);
        let place = |x: usize, y: usize| {
            let row = (y + self.start / PATTERN) % PATTERN;
            self.pattern[row * PATTERN + (x + self.start) % PATTERN]
        };
        let across = |y: usize| {
            let start = place(left, y);
            start + (place(left + 1, y) - start) * x.fract()
        };
        let (above, below) = (across(top), across(top + 1));
        above + (below - above) * y.fract()
    }
}

#[cfg(test)]
mod tests {
    use flashback_ports::filters::FilterDetails;

    use super::*;
    use crate::film::Table;

    const SIZE: (usize, usize) = (60, 40);

    /// Dark, with a white square in the middle.
    fn photo() -> Picture {
        let pixels = (0..SIZE.0 * SIZE.1).flat_map(|pixel| {
            let (x, y) = (pixel % SIZE.0, pixel / SIZE.0);
            let bright = (25..35).contains(&x) && (15..25).contains(&y);
            [if bright { 255 } else { 40 }; 3]
        });
        Picture {
            width: SIZE.0 as u32,
            height: SIZE.1 as u32,
            rgb: pixels.collect(),
        }
    }

    fn look(change: impl FnOnce(&mut Effects)) -> Look {
        let mut details = FilterDetails::default();
        change(&mut details.effects);
        Look::of_table(&Table::neutral(), &details)
    }

    fn finish<'a>(look: &Look, photo: &'a Picture) -> Finish<'a> {
        let size = (photo.width, photo.height);
        Finish::new(
            look,
            View::whole(size),
            Some((photo, (0.0, 0.0))),
            Some(photo),
            7,
        )
    }

    fn developed(look: &Look) -> Vec<[u8; 3]> {
        let photo = photo();
        let mut rgb = photo.rgb.clone();
        finish(look, &photo).develop(look, 0, &mut rgb);
        rgb.as_chunks::<3>().0.to_vec()
    }

    fn at(pixels: &[[u8; 3]], x: usize, y: usize) -> [u8; 3] {
        pixels[y * SIZE.0 + x]
    }

    #[test]
    fn nothing_happens_without_effects() {
        let pixels = developed(&look(|_| {}));
        assert_eq!(pixels.as_flattened(), photo().rgb);
    }

    #[test]
    fn every_effect_is_where_it_belongs() {
        let bloom = developed(&look(|effects| effects.bloom = true));
        let [red, green, blue] = at(&bloom, 23, 20);
        assert!(red > 45 && red == green && green == blue, "{red}");
        assert!(at(&bloom, 0, 0)[0] <= 42);

        let halation = developed(&look(|effects| effects.halation = true));
        let [red, green, blue] = at(&halation, 24, 20);
        assert!(red > green && green >= blue && red > 60, "{red} {green}");

        let vignette = developed(&look(|effects| effects.vignette = true));
        assert_eq!(at(&vignette, 30, 20), [255; 3]);
        assert!(at(&vignette, 0, 0)[0] < 25);

        let grain = developed(&look(|effects| effects.grain = true));
        let shades: std::collections::HashSet<_> = grain.iter().map(|pixel| pixel[0]).collect();
        assert!(shades.len() > 8);
        let mean = grain[..600]
            .iter()
            .map(|pixel| f32::from(pixel[0]))
            .sum::<f32>()
            / 600.0;
        assert!((mean - 40.0).abs() < 1.5, "as bright as before: {mean}");
        assert!(
            grain
                .iter()
                .all(|[red, green, blue]| red == green && green == blue)
        );
    }

    #[test]
    fn fringes_grow_towards_the_edges() {
        // Stripes from left to right, wide enough to see the shift.
        let photo = Picture {
            width: 1000,
            height: 2,
            rgb: (0..2000)
                .flat_map(|pixel| [if pixel % 20 < 10 { 0 } else { 200 }; 3])
                .collect(),
        };
        let look = look(|effects| effects.aberration = true);
        let mut rgb = photo.rgb.clone();
        finish(&look, &photo).develop(&look, 0, &mut rgb);
        let apart = |from: usize| {
            let pixels = rgb.as_chunks::<3>().0[from..from + 100].iter();
            pixels
                .map(|[red, _, blue]| u32::from(red.abs_diff(*blue)))
                .sum::<u32>()
        };
        assert!(apart(0) > 5 * apart(450).max(1), "{}", apart(0));
        assert!(
            rgb.iter()
                .skip(1)
                .step_by(3)
                .eq(photo.rgb.iter().skip(1).step_by(3))
        );
    }

    #[test]
    fn groups_of_rows_fit_together() {
        let look = look(|effects| {
            *effects = Effects {
                bloom: true,
                aberration: true,
                vignette: true,
                halation: true,
                grain: true,
            }
        });
        let photo = photo();
        let finish = finish(&look, &photo);
        let mut whole = photo.rgb.clone();
        finish.develop(&look, 0, &mut whole);
        let mut parts = photo.rgb.clone();
        for (group, rows) in parts.chunks_mut(7 * SIZE.0 * 3).enumerate() {
            finish.develop(&look, group * 7, rows);
        }
        assert_eq!(whole, parts);
    }
}
