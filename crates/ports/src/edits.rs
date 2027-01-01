//! What the user does to a single photo: its look, its crop, its frame and the
//! date on it. A filter can bring all of these for a whole roll.

use std::fmt;

use crate::filters::FilterDetails;

/// Width to height of a photo that lies on its long side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ratio(pub u8, pub u8);

impl Ratio {
    /// Reads `3:2`.
    pub fn parse(text: &str) -> Option<Self> {
        let (width, height) = text.split_once(':')?;
        let side = |text: &str| text.trim().parse().ok().filter(|side| *side > 0);
        Some(Self(side(width)?, side(height)?))
    }
}

impl fmt::Display for Ratio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.0, self.1)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CropShape {
    /// The whole photo.
    #[default]
    Original,
    /// Any rectangle.
    Free,
    Ratio(Ratio),
}

/// A rectangle in a photo, in millionths of its width and height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Part {
    pub const ONE: u32 = 1_000_000;
    pub const WHOLE: Self = Self {
        left: 0,
        top: 0,
        width: Self::ONE,
        height: Self::ONE,
    };
}

/// How a photo is turned before anything else happens to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Turn {
    /// Quarter turns clockwise, 0 to 3.
    pub quarters: u8,
    /// So much more clockwise, in tenths of a degree.
    pub tilt: i16,
}

impl Turn {
    /// With the quarter turns, every direction is possible.
    pub const MOST_TILT: i16 = 450;

    pub fn is_none(self) -> bool {
        self == Self::default()
    }
}

/// The part of a photo that stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Crop {
    pub shape: CropShape,
    /// Upright or not, if the user chose it. Otherwise as the photo is.
    pub tall: Option<bool>,
    /// Shares of the photo after its quarter turns.
    pub part: Part,
    pub turn: Turn,
}

impl Default for Crop {
    fn default() -> Self {
        Self {
            shape: CropShape::Original,
            tall: None,
            part: Part::WHOLE,
            turn: Turn::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Colour(pub [u8; 3]);

impl Colour {
    pub const WHITE: Self = Self([255; 3]);

    /// Reads `#e2702c`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim().strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let number = u32::from_str_radix(digits, 16).ok()?;
        let [_, red, green, blue] = number.to_be_bytes();
        Some(Self([red, green, blue]))
    }
}

impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue] = self.0;
        write!(f, "#{red:02x}{green:02x}{blue:02x}")
    }
}

/// The frame around a photo, in percent of its short side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Border {
    /// On all sides. 0 means no frame at all.
    pub size: u8,
    /// So much more at the bottom.
    pub bottom: u8,
    pub colour: Colour,
}

impl Border {
    pub const LARGEST: u8 = 30;
    pub const LARGEST_BOTTOM: u8 = 40;

    pub fn is_there(&self) -> bool {
        self.size > 0
    }
}

impl Default for Border {
    fn default() -> Self {
        Self {
            size: 0,
            bottom: 0,
            colour: Colour::WHITE,
        }
    }
}

/// The order of year, month and day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum DateFormat {
    #[default]
    YearMonth,
    YearMonthDay,
    DayMonthYear,
    MonthDayYear,
}

impl DateFormat {
    pub const ALL: [Self; 4] = [
        Self::YearMonth,
        Self::YearMonthDay,
        Self::DayMonthYear,
        Self::MonthDayYear,
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }
}

/// How the date looks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DateStyle {
    pub format: DateFormat,
    /// File name of one of the user's fonts; empty for the digits of the app.
    pub font: String,
    /// `None` for orange, or grey on a photo without colours.
    pub colour: Option<Colour>,
    /// In percent of the usual size.
    pub size: u16,
    pub corner: Corner,
    /// On the frame instead of the photo, if there is a frame.
    pub on_border: bool,
}

impl DateStyle {
    pub const SMALLEST: u16 = 50;
    pub const LARGEST: u16 = 400;
}

impl Default for DateStyle {
    fn default() -> Self {
        Self {
            format: DateFormat::default(),
            font: String::new(),
            colour: None,
            size: 100,
            corner: Corner::default(),
            on_border: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct DateStamp {
    pub printed: bool,
    pub style: DateStyle,
}

impl DateStamp {
    /// The font that is needed to print it.
    pub fn font(&self) -> &str {
        if self.printed { &self.style.font } else { "" }
    }
}

/// What the user changed about one photo. What is missing is as the film of
/// the roll says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Edits {
    /// Only what changes colours and light is used.
    pub look: Option<FilterDetails>,
    pub crop: Option<Crop>,
    pub border: Option<Border>,
    pub date: Option<DateStamp>,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_ratios_are_read_strictly() {
        let orange = Colour::parse("#E2702c").unwrap();
        assert_eq!(
            (orange.0, &*orange.to_string()),
            ([226, 112, 44], "#e2702c")
        );
        for bad in [
            "", "#fff", "e2702c", "#e2702", "#+2702c", "#e2702cc", "#é2702",
        ] {
            assert_eq!(Colour::parse(bad), None, "{bad}");
        }
        assert_eq!(Ratio::parse("65:24"), Some(Ratio(65, 24)));
        assert_eq!(Ratio(3, 2).to_string(), "3:2");
        for bad in ["3", "0:2", "3:0", "-3:2", "300:2", "3:2:1", "a:b"] {
            assert_eq!(Ratio::parse(bad), None, "{bad}");
        }
    }
}
