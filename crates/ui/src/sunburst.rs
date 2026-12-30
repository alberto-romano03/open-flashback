//! Frames of the turning sunburst in the title bar and in the opening animation.
//!
//! Slint's software renderer cannot rotate images, so the star is drawn at a
//! few angles up front. It has 12 points and looks the same every 30 degrees,
//! so 30 frames one degree apart are enough, also when it slows down.

use slint::{Image, LoadImageError};

const STAR: &str = include_str!("../assets/images/sun.svg");
const FRAMES: u8 = 30;
const DEGREES_PER_FRAME: f32 = 1.0;

pub(crate) fn frames() -> Result<Vec<Image>, LoadImageError> {
    (0..FRAMES)
        .map(|frame| {
            Image::load_from_svg_data(rotated(f32::from(frame) * DEGREES_PER_FRAME).as_bytes())
        })
        .collect()
}

/// The star turned clockwise around the centre of its 192 x 192 canvas.
fn rotated(degrees: f32) -> String {
    STAR.replacen(
        "<path",
        &format!("<path transform=\"rotate({degrees} 96 96)\""),
        1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_loads_and_only_the_angle_differs() {
        assert_eq!(frames().unwrap().len(), usize::from(FRAMES));
        assert!(rotated(3.6).contains("rotate(3.6 96 96)"));
        assert_ne!(rotated(0.0), rotated(2.0));
    }
}
