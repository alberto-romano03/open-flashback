//! Choosing the part of a photo that stays. All ways are shares of the width or
//! the height of the photo after its quarter turns. `photo` is always its size
//! before them.

use flashback_ports::edits::{Crop, CropShape, Part, Ratio, Turn};

use super::turn::{tilt, turned_size};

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
    let (width, height) = turned_size(crop.turn, photo);
    crop.tall.unwrap_or(height > width)
}

/// The share of the width to the share of the height; `None` if the user is
/// free to choose.
fn proportion(crop: &Crop, photo: (u32, u32)) -> Option<f64> {
    let CropShape::Ratio(shape) = crop.shape else {
        return None;
    };
    let wanted = ratio(shape, is_tall(crop, photo));
    let (width, height) = turned_size(crop.turn, photo);
    Some(wanted * f64::from(height) / f64::from(width))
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

/// What a part must stay inside of: the photo, and its frame if it is tilted.
/// Everything is measured in pixels from the middle.
struct Room {
    /// Half of the width and of the height.
    half: (f64, f64),
    sin: f64,
    cos: f64,
}

/// Forgives rounding.
const ALMOST: f64 = 1e-5;

impl Room {
    fn new(photo: (u32, u32), turn: Turn) -> Self {
        let (width, height) = turned_size(turn, photo);
        let (sin, cos) = tilt(turn);
        Self {
            half: (f64::from(width) / 2.0, f64::from(height) / 2.0),
            sin,
            cos,
        }
    }

    /// Seen from the tilted photo.
    fn tilted(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x * self.cos + y * self.sin, y * self.cos - x * self.sin)
    }

    /// How far the corners of a part with this size get, across and down.
    fn reach(&self, (width, height): (f64, f64)) -> (f64, f64) {
        let (sin, cos) = (self.sin.abs() / 2.0, self.cos / 2.0);
        (width * cos + height * sin, width * sin + height * cos)
    }

    /// How many times larger a part in the middle could be.
    fn most(&self, size: (f64, f64)) -> f64 {
        let (x, y) = self.reach(size);
        let (wide, high) = self.half;
        (wide / x)
            .min(high / y)
            .min(2.0 * wide / size.0)
            .min(2.0 * high / size.1)
    }

    /// The closest middle for a part with this size, which fits somewhere.
    fn near(&self, middle: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        let (wide, high) = self.half;
        let clamp = |(x, y): (f64, f64), (a, b): (f64, f64)| {
            let (a, b) = ((wide - a).max(0.0), (high - b).max(0.0));
            (x.clamp(-a, a), y.clamp(-b, b))
        };
        let (straight, tilted) = ((size.0 / 2.0, size.1 / 2.0), self.reach(size));
        let mut middle = clamp(middle, straight);
        if self.sin == 0.0 {
            return middle;
        }
        // Each step undoes a little of the other one.
        for _ in 0..8 {
            let (x, y) = clamp(self.tilted(middle), tilted);
            middle = (x * self.cos - y * self.sin, y * self.cos + x * self.sin);
            middle = clamp(middle, straight);
        }
        let (x, y) = self.tilted(middle);
        let share = |far: f64, reach: f64, half: f64| {
            let room = (half - reach).max(0.0);
            if far.abs() > room {
                room / far.abs()
            } else {
                1.0
            }
        };
        let share = share(x, tilted.0, wide).min(share(y, tilted.1, high));
        (middle.0 * share, middle.1 * share)
    }

    fn shares(&self, (x, y): (f64, f64), (width, height): (f64, f64)) -> Sides {
        let (wide, high) = (2.0 * self.half.0, 2.0 * self.half.1);
        [
            0.5 + (x - width / 2.0) / wide,
            0.5 + (y - height / 2.0) / high,
            width / wide,
            height / high,
        ]
    }

    /// The middle and the size of a part.
    fn pixels(&self, [left, top, width, height]: Sides) -> ((f64, f64), (f64, f64)) {
        let (wide, high) = (2.0 * self.half.0, 2.0 * self.half.1);
        (
            (
                (left + width / 2.0 - 0.5) * wide,
                (top + height / 2.0 - 0.5) * high,
            ),
            (width * wide, height * high),
        )
    }

    /// How much of the way from `old` to `new` all corners stay on the photo.
    /// Both are left, top, right and bottom.
    fn way(&self, old: Sides, new: Sides) -> f64 {
        let (wide, high) = self.half;
        let mut way: f64 = 1.0;
        for (x, y) in [(0, 1), (2, 1), (0, 3), (2, 3)] {
            let corner = |sides: Sides| {
                let (x, y) = (sides[x] - 0.5, sides[y] - 0.5);
                self.tilted((x * 2.0 * wide, y * 2.0 * high))
            };
            let (old, new) = (corner(old), corner(new));
            for (old, new, half) in [(old.0, new.0, wide), (old.1, new.1, high)] {
                let room = half * (1.0 + ALMOST);
                if new.abs() > room && new != old {
                    way = way.min((room.copysign(new) - old) / (new - old));
                }
            }
        }
        way.max(0.0)
    }
}

/// The largest part with this shape, as close as possible to where the part
/// was before. A free part only gets smaller if it must.
pub fn shaped(crop: &Crop, shape: CropShape, tall: Option<bool>, photo: (u32, u32)) -> Crop {
    let room = Room::new(photo, crop.turn);
    let (middle, size) = room.pixels(sides(&crop.part));
    let new = Crop {
        shape,
        tall: tall.filter(|_| shape != CropShape::Original),
        ..*crop
    };
    let (size, scale) = match shape {
        CropShape::Free => (size, room.most(size).min(1.0)),
        CropShape::Original => (room.half, room.most(room.half)),
        CropShape::Ratio(shape) => {
            let size = (ratio(shape, is_tall(&new, photo)), 1.0);
            (size, room.most(size))
        }
    };
    let size = (size.0 * scale, size.1 * scale);
    Crop {
        part: part(room.shares(room.near(middle, size), size)),
        ..new
    }
}

/// Turns the photo with its crop, once clockwise.
pub fn turned(crop: &Crop) -> Crop {
    let Part {
        left,
        top,
        width,
        height,
    } = crop.part;
    Crop {
        shape: crop.shape,
        tall: crop.tall.map(|tall| !tall),
        part: Part {
            left: Part::ONE.saturating_sub(top + height),
            top: left,
            width: height,
            height: width,
        },
        turn: Turn {
            quarters: (crop.turn.quarters + 1) % 4,
            ..crop.turn
        },
    }
}

/// Tilts the photo behind the crop, which keeps its shape. It gets smaller if
/// it must, and stays as large as possible if it was.
pub fn tilted(crop: &Crop, tilt: i16, photo: (u32, u32)) -> Crop {
    let (middle, size) = Room::new(photo, crop.turn).pixels(sides(&crop.part));
    let before = Room::new(photo, crop.turn).most(size);
    let turn = Turn {
        tilt: tilt.clamp(-Turn::MOST_TILT, Turn::MOST_TILT),
        ..crop.turn
    };
    let room = Room::new(photo, turn);
    let most = room.most(size);
    let scale = if before < 1.001 { most } else { most.min(1.0) };
    let size = (size.0 * scale, size.1 * scale);
    Crop {
        part: part(room.shares(room.near(middle, size), size)),
        turn,
        ..*crop
    }
}

pub fn moved(crop: &Crop, right: f64, down: f64, photo: (u32, u32)) -> Crop {
    let room = Room::new(photo, crop.turn);
    let [left, top, width, height] = sides(&crop.part);
    let (middle, size) = room.pixels([left + right, top + down, width, height]);
    Crop {
        part: part(room.shares(room.near(middle, size), size)),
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
    let old = [left, top, end, bottom];
    let [mut l, mut t, mut r, mut b] = old;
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
    if crop.turn.tilt != 0 {
        let room = Room::new(photo, crop.turn);
        let towards = |from: Sides, to: Sides| {
            let way = room.way(from, to);
            std::array::from_fn(|side| from[side] + (to[side] - from[side]) * way)
        };
        [l, t, r, b] = if matches!(new.shape, CropShape::Ratio(_)) {
            towards(old, [l, t, r, b])
        } else {
            // One direction goes on when the other one has to stop.
            let across: Sides = towards(old, [l, old[1], r, old[3]]);
            towards(across, [across[0], t, across[2], b])
        };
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

    fn tilt_of(tilt: i16) -> Turn {
        Turn { quarters: 0, tilt }
    }

    /// Whether all corners are on the tilted photo.
    fn is_covered(crop: &Crop, photo: (u32, u32)) -> bool {
        let room = Room::new(photo, crop.turn);
        let (middle, size) = room.pixels(sides(&crop.part));
        let (x, y) = room.tilted(middle);
        let reach = room.reach(size);
        x.abs() + reach.0 <= room.half.0 * (1.0 + 2.0 * ALMOST)
            && y.abs() + reach.1 <= room.half.1 * (1.0 + 2.0 * ALMOST)
    }

    #[test]
    fn tilting_keeps_the_shape_and_shows_no_corners() {
        let upright = |crop: &Crop| {
            let (_, (width, height)) = Room::new(WIDE, crop.turn).pixels(sides(&crop.part));
            width / height
        };
        let free = Crop {
            shape: CropShape::Free,
            part: part([0.25, 0.0, 0.75, 1.0]),
            ..Crop::default()
        };
        let crops = [
            Crop::default(),
            shaped(&Crop::default(), shape(3, 2), None, WIDE),
            shaped(&Crop::default(), shape(3, 2), Some(true), WIDE),
            shaped(&Crop::default(), shape(65, 24), None, WIDE),
            shaped(&Crop::default(), shape(1, 1), None, WIDE),
            free,
            moved(&shaped(&free, shape(1, 1), None, WIDE), 1.0, 0.0, WIDE),
            turned(&shaped(&Crop::default(), shape(16, 9), None, WIDE)),
        ];
        for crop in crops {
            for tilt in [-450, -200, -7, 1, 24, 130, 449, 450, 9000] {
                let new = tilted(&crop, tilt, WIDE);
                assert!(is_covered(&new, WIDE), "{new:?}");
                assert!((upright(&new) / upright(&crop) - 1.0).abs() < 1e-4);
                // Cannot be larger: the next step would show a corner.
                let (_, size) = Room::new(WIDE, new.turn).pixels(sides(&new.part));
                assert!((Room::new(WIDE, new.turn).most(size) - 1.0).abs() < 1e-4);
                for (x, y) in [(9.0, 9.0), (-0.1, 0.02), (0.0, -3.0)] {
                    assert!(is_covered(&moved(&new, x, y, WIDE), WIDE));
                }
                for (x, y) in [(1, 1), (-1, 1), (0, -1), (1, 0)] {
                    let far = pulled(&new, Handle { x, y }, 2.0, -2.0, WIDE);
                    assert!(is_covered(&far, WIDE), "{far:?}");
                }
            }
        }
        // A little of it is enough at 10 degrees: 4:3 keeps about 82 percent.
        let level = tilted(&Crop::default(), 100, WIDE);
        assert!((0.80..0.84).contains(&sides(&level.part)[2]), "{level:?}");
        assert_eq!(tilted(&level, 0, WIDE), Crop::default());
    }

    #[test]
    fn a_small_crop_does_not_shrink_when_tilted() {
        let small = Crop {
            shape: CropShape::Free,
            part: part([0.4, 0.4, 0.2, 0.2]),
            ..Crop::default()
        };
        assert_eq!(tilted(&small, 300, WIDE).part, small.part);
    }

    #[test]
    fn a_crop_turns_with_its_photo() {
        let crop = Crop {
            part: part([0.1, 0.2, 0.3, 0.4]),
            turn: tilt_of(50),
            ..shaped(&Crop::default(), shape(3, 2), None, WIDE)
        };
        let once = turned(&crop);
        assert_eq!(once.part, part([0.4, 0.1, 0.4, 0.3]));
        assert_eq!((once.turn.quarters, once.turn.tilt), (1, 50));
        assert!(!is_tall(&crop, WIDE) && is_tall(&once, WIDE));
        let chosen = Crop {
            tall: Some(true),
            ..crop
        };
        assert!(!is_tall(&turned(&chosen), WIDE));
        assert_eq!(turned(&turned(&turned(&once))), crop);
    }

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
        let right = moved(&upright, 1.0, 0.0, WIDE);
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
