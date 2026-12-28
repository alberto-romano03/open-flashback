//! The stripe of the opening animation.
//!
//! Slint's software renderer cannot draw slanted shapes, but it can show
//! drawings.

use slint::{Color, Image};

/// A band from the top to the bottom edge. Empty if there is no space.
pub(crate) fn stripe(width: f32, height: f32, colour: Color) -> Image {
    if width < 1.0 || height < 1.0 {
        return Image::default();
    }
    Image::load_from_svg_data(drawing(width, height, &hex(colour)).as_bytes()).unwrap_or_else(
        |error| {
            tracing::warn!(%error, "the opening animation could not be drawn");
            Image::default()
        },
    )
}

/// The way colours are written in drawings.
pub(crate) fn hex(colour: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        colour.red(),
        colour.green(),
        colour.blue()
    )
}

fn drawing(width: f32, height: f32, colour: &str) -> String {
    let (from, to) = (0.30 * width, 0.82 * width);
    let (above, below) = (-0.08 * height, 1.08 * height);
    let thickness = (0.15 * width).clamp(76.0, 160.0);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><path d="M{from} {above}L{to} {below}" stroke="{colour}" stroke-width="{thickness}" stroke-linecap="square"/></svg>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_window() {
        let teal = Color::from_rgb_u8(0x3b, 0x7b, 0x80);
        assert_eq!(hex(teal), "#3b7b80");
        assert_eq!(stripe(1280.0, 720.0, teal).size().width, 1280);
        assert_eq!(stripe(0.0, 0.0, teal).size().width, 0);
        assert!(drawing(1280.0, 720.0, "#3b7b80").contains(r#"stroke-width="160""#));
        assert!(drawing(400.0, 720.0, "#3b7b80").contains(r#"stroke-width="76""#));
    }
}
