//! Turns a photo by quarters, and by a few degrees more.

use flashback_ports::edits::Turn;
use flashback_ports::image::Picture;

/// Width and height of a photo after its quarter turns. Tilting changes
/// nothing, because its corners are cut off.
pub fn turned_size(turn: Turn, (width, height): (u32, u32)) -> (u32, u32) {
    if turn.quarters % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    }
}

/// Sine and cosine of the tilt.
pub(super) fn tilt(turn: Turn) -> (f64, f64) {
    (f64::from(turn.tilt) / 10.0).to_radians().sin_cos()
}

/// The photo after turning. Where a tilted photo has no pixels, its edge goes
/// on.
pub fn turned(photo: &Picture, turn: Turn) -> Picture {
    let (width, height) = turned_size(turn, (photo.width, photo.height));
    let mut rgb = Vec::with_capacity(photo.rgb.len());
    if turn.tilt == 0 {
        let pixels = photo.rgb.as_chunks::<3>().0;
        let across = photo.width as usize;
        let (right, bottom) = (across.max(1) - 1, (photo.height as usize).max(1) - 1);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let (x, y) = match turn.quarters % 4 {
                    1 => (y, bottom - x),
                    2 => (right - x, bottom - y),
                    3 => (right - y, x),
                    _ => (x, y),
                };
                rgb.extend_from_slice(&pixels[y * across + x]);
            }
        }
    } else {
        let (sin, cos) = tilt(turn);
        let (sin, cos) = (sin as f32, cos as f32);
        let middle = (width as f32 / 2.0, height as f32 / 2.0);
        let (from_x, from_y) = (photo.width as f32 / 2.0, photo.height as f32 / 2.0);
        for y in 0..height {
            let down = y as f32 + 0.5 - middle.1;
            for x in 0..width {
                let right = x as f32 + 0.5 - middle.0;
                let (x, y) = (right * cos + down * sin, down * cos - right * sin);
                let (x, y) = match turn.quarters % 4 {
                    1 => (y, -x),
                    2 => (-x, -y),
                    3 => (-y, x),
                    _ => (x, y),
                };
                rgb.extend_from_slice(&between(photo, x + from_x - 0.5, y + from_y - 0.5));
            }
        }
    }
    Picture { width, height, rgb }
}

/// The colour between four pixels.
fn between(photo: &Picture, x: f32, y: f32) -> [u8; 3] {
    let (right, bottom) = (photo.width as usize - 1, photo.height as usize - 1);
    let (x, y) = (x.clamp(0.0, right as f32), y.clamp(0.0, bottom as f32));
    let (left, top) = (x as usize, y as usize);
    let pixels = photo.rgb.as_chunks::<3>().0;
    let row = |y: usize| {
        let row = y * photo.width as usize;
        (pixels[row + left], pixels[row + (left + 1).min(right)])
    };
    let (above, below) = (row(top), row((top + 1).min(bottom)));
    let (x, y) = (x.fract(), y.fract());
    std::array::from_fn(|c| {
        let mix = |(a, b): ([u8; 3], [u8; 3])| {
            let (a, b) = (f32::from(a[c]), f32::from(b[c]));
            a + (b - a) * x
        };
        let (above, below) = (mix(above), mix(below));
        (above + (below - above) * y + 0.5) as u8
    })
}

/// Paints over what a tilted photo does not cover.
pub(crate) fn hide_corners(picture: &mut Picture, turn: Turn, colour: [u8; 3]) {
    let (sin, cos) = tilt(turn);
    let (wide, high) = (
        f64::from(picture.width) / 2.0,
        f64::from(picture.height) / 2.0,
    );
    let rows = picture
        .rgb
        .chunks_exact_mut(picture.width.max(1) as usize * 3);
    for (y, row) in rows.enumerate() {
        let down = y as f64 + 0.5 - high;
        for (x, pixel) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let right = x as f64 + 0.5 - wide;
            let (x, y) = (right * cos + down * sin, down * cos - right * sin);
            if x.abs() > wide || y.abs() > high {
                *pixel = colour;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(quarters: u8, tilt: i16) -> Turn {
        Turn { quarters, tilt }
    }

    /// Every pixel has its number.
    fn numbers(width: u32, height: u32) -> Picture {
        let rgb = (0..width * height).flat_map(|number| [number as u8; 3]);
        Picture {
            width,
            height,
            rgb: rgb.collect(),
        }
    }

    fn reds(picture: &Picture) -> Vec<u8> {
        picture.rgb.iter().step_by(3).copied().collect()
    }

    #[test]
    fn quarters_go_clockwise() {
        // 0 1 2
        // 3 4 5
        let photo = numbers(3, 2);
        let once = turned(&photo, turn(1, 0));
        assert_eq!((once.width, once.height), (2, 3));
        assert_eq!(reds(&once), [3, 0, 4, 1, 5, 2]);
        assert_eq!(reds(&turned(&photo, turn(2, 0))), [5, 4, 3, 2, 1, 0]);
        assert_eq!(reds(&turned(&photo, turn(3, 0))), [2, 5, 1, 4, 0, 3]);
        assert_eq!(turned(&turned(&once, turn(1, 0)), turn(2, 0)), photo);
    }

    #[test]
    fn a_tilt_goes_clockwise_too() {
        // Bright above the middle.
        let mut photo = numbers(101, 101);
        photo.rgb.fill(0);
        photo.rgb[(10 * 101 + 50) * 3..][..3].fill(255);
        let tilted = turned(&photo, turn(0, 450));
        let reds = reds(&tilted);
        let brightest = (0..reds.len()).max_by_key(|place| reds[*place]).unwrap();
        let (x, y) = (brightest % 101, brightest / 101);
        assert!(x.abs_diff(78) <= 1 && y.abs_diff(22) <= 1, "{x}, {y}");
    }

    #[test]
    fn a_small_tilt_agrees_with_quarters() {
        let photo = numbers(12, 9);
        for quarters in 0..4 {
            let exact = turned(&photo, turn(quarters, 0));
            let tilted = turned(&photo, turn(quarters, 1));
            assert_eq!((exact.width, exact.height), (tilted.width, tilted.height));
            let pairs = reds(&exact).into_iter().zip(reds(&tilted));
            assert!(pairs.into_iter().all(|(a, b)| a.abs_diff(b) <= 1));
        }
    }

    #[test]
    fn only_corners_are_hidden() {
        let mut picture = numbers(40, 30);
        picture.rgb.fill(200);
        hide_corners(&mut picture, turn(0, 100), [1; 3]);
        let reds = reds(&picture);
        assert_eq!((reds[0], reds[39], reds[15 * 40 + 20]), (1, 1, 200));
        let hidden = reds.iter().filter(|red| **red == 1).count();
        assert!((20..300).contains(&hidden), "{hidden}");
    }
}
