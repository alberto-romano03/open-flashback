//! Where everything lies on a finished photo.

use flashback_ports::edits::{Border, Crop, CropShape, Part};
use flashback_ports::image::Sheet;

use super::crop::{is_tall, ratio};
use super::turn::turned_size;

/// The finished photo in full size, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The photo after its quarter turns.
    pub photo: (u32, u32),
    pub sheet: Sheet,
    /// Width of the frame at the top and at both sides.
    pub side: u32,
    pub bottom: u32,
}

impl Layout {
    /// `photo` is the size of the upright photo.
    pub fn new(photo: (u32, u32), crop: &Crop, border: &Border) -> Self {
        let (from, part) = cut(photo, crop);
        let photo = turned_size(crop.turn, photo);
        let short = part.0.min(part.1);
        let share = |percent: u8| (short * u32::from(percent) + 50) / 100;
        let (side, more) = if border.is_there() {
            (share(border.size), share(border.bottom))
        } else {
            (0, 0)
        };
        let bottom = side + more;
        Self {
            photo,
            sheet: Sheet {
                size: (part.0 + 2 * side, part.1 + side + bottom),
                from,
                part,
                place: (side, side),
            },
            side,
            bottom,
        }
    }
}

/// Place and size of the part in pixels. Its shape is as exact as whole pixels
/// can be.
fn cut(photo: (u32, u32), crop: &Crop) -> ((u32, u32), (u32, u32)) {
    let (width, height) = turned_size(crop.turn, photo);
    if crop.shape == CropShape::Original && crop.turn.tilt == 0 {
        return ((0, 0), (width, height));
    }
    let length = |share: u32, all: u32| {
        let pixels = u64::from(share) * u64::from(all) + u64::from(Part::ONE / 2);
        // Never more than `all`.
        (pixels / u64::from(Part::ONE)) as u32
    };
    let Part {
        left,
        top,
        width: wide,
        height: high,
    } = crop.part;
    let wide = length(wide, width).clamp(1, width);
    let high = match crop.shape {
        CropShape::Ratio(shape) => {
            let wanted = ratio(shape, is_tall(crop, photo));
            (f64::from(wide) / wanted).round() as u32
        }
        _ => length(high, height),
    };
    let high = high.clamp(1, height);
    let from = (
        length(left, width).min(width - wide),
        length(top, height).min(height - high),
    );
    (from, (wide, high))
}

#[cfg(test)]
mod tests {
    use flashback_ports::edits::{Colour, Ratio};

    use super::*;
    use crate::edit::crop::shaped;

    #[test]
    fn a_frame_is_measured_by_the_short_side() {
        let photo = (4144, 3088);
        let plain = Layout::new(photo, &Crop::default(), &Border::default());
        assert_eq!(plain.sheet, Sheet::whole(photo));

        let shape = CropShape::Ratio(Ratio(1, 1));
        let square = shaped(&Crop::default(), shape, None, photo);
        let border = Border {
            size: 6,
            bottom: 16,
            colour: Colour::WHITE,
        };
        let layout = Layout::new(photo, &square, &border);
        assert_eq!(layout.sheet.part, (3088, 3088));
        assert_eq!(layout.sheet.from, (528, 0));
        assert_eq!((layout.side, layout.bottom), (185, 185 + 494));
        assert_eq!(layout.sheet.size, (3088 + 370, 3088 + 185 + 679));
        // The second number means nothing without a frame.
        let none = Border { size: 0, ..border };
        assert_eq!(Layout::new(photo, &square, &none).sheet.size, (3088, 3088));
    }

    #[test]
    fn parts_stay_inside_the_photo() {
        for photo in [(4144, 3088), (3088, 4144), (7, 3), (1, 1)] {
            for (a, b) in [(3, 2), (65, 24), (1, 1), (255, 1)] {
                for tall in [None, Some(true), Some(false)] {
                    let shape = CropShape::Ratio(Ratio(a, b));
                    let crop = shaped(&Crop::default(), shape, tall, photo);
                    let Sheet { from, part, .. } =
                        Layout::new(photo, &crop, &Border::default()).sheet;
                    assert!(part.0 > 0 && part.1 > 0);
                    assert!(from.0 + part.0 <= photo.0 && from.1 + part.1 <= photo.1);
                }
            }
        }
    }
}
