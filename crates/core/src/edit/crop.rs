//! Choosing the part of a photo that stays. All ways are shares of the width or
//! the height of the photo.

use flashback_ports::edits::{Crop, CropShape, Part, Ratio};

/// No part gets smaller than this.
const SMALLEST: f64 = 0.12;
const ONE: f64 = Part::ONE as f64;

/// The side or the corner that the user pulls: -1 for left or top, 1 for right
/// or bottom, 0 for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handle {
    pub x: i8,
    pub y: i8,
}

/// Width to height of a shape in this direction.
pub(super) fn ratio(Ratio(a, b): Ratio, tall: bool) -> f64 {
    let (long, short) = (f64::from(a.max(b)), f64::from(a.min(b)));
    if tall { short / long } else { long / short }
}

/// Whether the crop stands.
pub fn is_tall(crop: &Crop, photo: (u32, u32)) -> bool {
    crop.tall.unwrap_or(photo.1 > photo.0)
}

/// The share of the width to the share of the height; `None` if the user is
/// free to choose.
fn proportion(crop: &Crop, photo: (u32, u32)) -> Option<f64> {
    let CropShape::Ratio(shape) = crop.shape else {
        return None;
    };
    let wanted = ratio(shape, is_tall(crop, photo));
    Some(wanted * f64::from(photo.1) / f64::from(photo.0))
}

/// Left, top, width and height from 0 to 1.
type Sides = [f64; 4];

fn sides(part: &Part) -> Sides {
    [part.left, part.top, part.width, part.height].map(|side| f64::from(side) / ONE)
}

fn part([left, top, width, height]: Sides) -> Part {
    let whole = |side: f64| (side * ONE).round().clamp(0.0, ONE) as u32;
    let (width, height) = (whole(width).max(1), whole(height).max(1));
    Part {
        left: whole(left).min(Part::ONE - width),
        top: whole(top).min(Part::ONE - height),
        width,
        height,
    }
}

/// The largest part with this shape, as close as possible to where the part
/// was before.
pub fn shaped(crop: &Crop, shape: CropShape, tall: Option<bool>, photo: (u32, u32)) -> Crop {
    let new = Crop {
        shape,
        tall,
        part: crop.part,
    };
    let Some(proportion) = proportion(&new, photo) else {
        return match shape {
            CropShape::Original => Crop::default(),
            _ => new,
        };
    };
    let [left, top, width, height] = sides(&crop.part);
    let wide = proportion.min(1.0);
    let high = wide / proportion;
    let near = |start: f64, old: f64, new: f64| (start + (old - new) / 2.0).clamp(0.0, 1.0 - new);
    Crop {
        part: part([near(left, width, wide), near(top, height, high), wide, high]),
        ..new
    }
}

pub fn moved(crop: &Crop, right: f64, down: f64) -> Crop {
    let [left, top, width, height] = sides(&crop.part);
    Crop {
        part: part([
            (left + right).clamp(0.0, 1.0 - width),
            (top + down).clamp(0.0, 1.0 - height),
            width,
            height,
        ]),
        ..*crop
    }
}

/// `crop` is how it was when the user took the handle. The whole photo becomes
/// a free shape.
pub fn pulled(crop: &Crop, handle: Handle, right: f64, down: f64, photo: (u32, u32)) -> Crop {
    let mut new = *crop;
    if new.shape == CropShape::Original {
        new.shape = CropShape::Free;
    }
    let [left, top, width, height] = sides(&crop.part);
    let (end, bottom) = (left + width, top + height);
    let (mut l, mut t, mut r, mut b) = (left, top, end, bottom);
    // The photo may have been cut smaller than this in another way.
    let (least_x, least_y) = (SMALLEST.min(width), SMALLEST.min(height));
    match handle.x {
        ..0 => l = (l + right).clamp(0.0, (r - least_x).max(0.0)),
        0 => {}
        1.. => r = (r + right).clamp((l + least_x).min(1.0), 1.0),
    }
    match handle.y {
        ..0 => t = (t + down).clamp(0.0, (b - least_y).max(0.0)),
        0 => {}
        1.. => b = (b + down).clamp((t + least_y).min(1.0), 1.0),
    }
    if let Some(proportion) = proportion(&new, photo) {
        // The opposite corner stays where it is.
        let room_x = if handle.x < 0 { end } else { 1.0 - left };
        let room_y = if handle.y < 0 { bottom } else { 1.0 - top };
        let wide = (r - l).max((b - t) * proportion);
        let most = room_x.min(room_y * proportion);
        let least = (SMALLEST * proportion.max(1.0)).min(most);
        let wide = wide.clamp(least, most);
        let high = wide / proportion;
        l = if handle.x < 0 { end - wide } else { left };
        t = if handle.y < 0 { bottom - high } else { top };
        (r, b) = (l + wide, t + high);
    }
    new.part = part([l, t, r - l, b - t]);
    new
}

pub(super) trait Like {
    /// The same size and place as on another photo, if that has the same
    /// proportions.
    fn like(self, other: &Crop, other_photo: (u32, u32), photo: (u32, u32)) -> Crop;
}

impl Like for Crop {
    fn like(self, other: &Crop, other_photo: (u32, u32), photo: (u32, u32)) -> Crop {
        let sides = |(width, height): (u32, u32)| (u64::from(width), u64::from(height));
        let ((a, b), (c, d)) = (sides(other_photo), sides(photo));
        if a * d == b * c { *other } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (u32, u32) = (4144, 3088);

    fn shape(a: u8, b: u8) -> CropShape {
        CropShape::Ratio(Ratio(a, b))
    }

    /// Width to height in pixels.
    fn looks(crop: &Crop) -> f64 {
        let [_, _, width, height] = sides(&crop.part);
        width * 4144.0 / (height * 3088.0)
    }

    #[test]
    fn a_shape_takes_as_much_as_it_can() {
        let crop = shaped(&Crop::default(), shape(3, 2), None, WIDE);
        assert_eq!((crop.part.left, crop.part.width), (0, 1_000_000));
        assert!((looks(&crop) - 1.5).abs() < 1e-5);
        let upright = shaped(&crop, shape(3, 2), Some(true), WIDE);
        assert_eq!((upright.part.top, upright.part.height), (0, 1_000_000));
        assert!((looks(&upright) - 2.0 / 3.0).abs() < 1e-5);
        // Near the old place.
        let right = moved(&upright, 1.0, 0.0);
        assert_eq!(right.part.left + right.part.width, 1_000_000);
        let square = shaped(&right, shape(1, 1), None, WIDE);
        assert!(square.part.left > 200_000 && square.part.height == 1_000_000);
        assert_eq!(shaped(&right, CropShape::Free, None, WIDE).part, right.part);
        let whole = shaped(&right, CropShape::Original, None, WIDE);
        assert_eq!(whole, Crop::default());
    }

    #[test]
    fn pulling_keeps_the_shape_and_the_other_corner() {
        let crop = shaped(&Crop::default(), shape(16, 9), None, WIDE);
        for (x, y) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            for (right, down) in [
                (0.3, 0.2),
                (-0.3, -0.4),
                (2.0, 2.0),
                (-2.0, 0.1),
                (0.0, 0.0),
            ] {
                let new = pulled(&crop, Handle { x, y }, right, down, WIDE);
                assert!((looks(&new) - 16.0 / 9.0).abs() < 1e-4, "{new:?}");
                let (old, new) = (crop.part, new.part);
                let corner = |part: Part| {
                    let x = if x < 0 {
                        part.left + part.width
                    } else {
                        part.left
                    };
                    (
                        x,
                        if y < 0 {
                            part.top + part.height
                        } else {
                            part.top
                        },
                    )
                };
                let (old, now) = (corner(old), corner(new));
                assert!(old.0.abs_diff(now.0) <= 2 && old.1.abs_diff(now.1) <= 2);
                assert!(new.width >= 119_999 && new.left + new.width <= Part::ONE);
                assert!(new.height > 0 && new.top + new.height <= Part::ONE);
            }
        }
    }

    #[test]
    fn a_free_part_has_a_smallest_size() {
        let left = Handle { x: -1, y: 0 };
        let crop = pulled(&Crop::default(), left, 0.25, 0.5, WIDE);
        assert_eq!(crop.shape, CropShape::Free);
        assert_eq!(crop.part, part([0.25, 0.0, 0.75, 1.0]));
        let crop = pulled(&crop, left, 5.0, 0.0, WIDE);
        assert_eq!(crop.part, part([0.88, 0.0, 0.12, 1.0]));
        let crop = pulled(&crop, Handle { x: 1, y: 1 }, -9.0, -9.0, WIDE);
        assert_eq!(crop.part, part([0.88, 0.0, 0.12, 0.12]));
    }
}
