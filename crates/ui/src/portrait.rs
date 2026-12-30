//! Small drawings of a camera, to choose a theme by its colours.

use slint::{Color, Image};

/// A camera with this body and strap. One can look inside a clear one.
pub(crate) fn portrait(body: Color, strap: Color, clear: bool) -> Image {
    // The same colour all around, also where the strap crosses the edge.
    let edge = body.mix(&Color::from_rgb_u8(0x8a, 0x85, 0x82), 0.55);
    let drawing = drawing(&hex(body), &hex(strap), &hex(edge), clear);
    Image::load_from_svg_data(drawing.as_bytes()).unwrap_or_else(|error| {
        tracing::warn!(%error, "a theme could not be drawn");
        Image::default()
    })
}

/// The way colours are written in drawings.
fn hex(colour: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        colour.red(),
        colour.green(),
        colour.blue()
    )
}

/// The edge lies wholly inside the picture; otherwise its outer half is cut off.
fn drawing(body: &str, strap: &str, edge: &str, clear: bool) -> String {
    let inside = if clear {
        format!(
            r##"<rect x="26" y="66" width="54" height="24" rx="5" fill="#2f6fc4"/><path d="M112 74c18-14 30 4 44-12" stroke="#f4c02c" stroke-width="3" fill="none"/><path d="M112 82c18-14 34 4 46-10" stroke="{strap}" stroke-width="3" fill="none"/><path d="M8 12h36v10H8zM120 44h30v10h-30z" fill="{strap}" opacity=".75"/><rect width="160" height="99" rx="14" fill="#5d5753" opacity=".38"/>"##
        )
    } else {
        String::new()
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 99.2"><clipPath id="c"><rect x="1" y="1" width="158" height="97.2" rx="13"/></clipPath><g clip-path="url(#c)"><rect width="160" height="99.2" fill="{body}"/>{inside}<path d="M0 22h42l22 78H0z" fill="#000" opacity=".08"/><path d="M50 0h30l27 99.2H77z" fill="{strap}"/><rect x="94" y="12" width="24" height="16" rx="3" fill="#151312"/><rect x="100" y="16" width="12" height="8" rx="1.5" fill="#cfd6d8"/><rect x="126" y="13" width="24" height="12" rx="2" fill="#dfe3e4"/></g><circle cx="78.500" cy="49.600" r="21" fill="{body}"/><circle cx="78.500" cy="49.600" r="21" fill="#fff" opacity=".12"/><circle cx="78.500" cy="49.600" r="12.500" fill="#151312"/><circle cx="75" cy="46" r="3" fill="#8d979a"/><circle cx="145" cy="86" r="3.500" fill="#f9b115"/><rect x="1" y="1" width="158" height="97.2" rx="13" fill="none" stroke="{edge}" stroke-width="1.6"/></svg>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_both_kinds() {
        let (body, strap) = (Color::from_rgb_u8(1, 2, 3), Color::from_rgb_u8(4, 5, 6));
        for clear in [false, true] {
            assert_eq!(portrait(body, strap, clear).size().width, 160);
        }
        assert!(drawing("#010203", "#040506", "#070809", false).contains("#040506"));
    }
}
