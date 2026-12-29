//! Simple shapes for the animations.
//!
//! Slint's software renderer cannot draw them, so they are painted with the
//! library that Slint uses for its drawings.

use std::f32::consts::PI;

use slint::Color;
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, RadialGradient,
    SpreadMode, Stroke, Transform,
};

pub(crate) type Point = (f32, f32);

pub(crate) struct Painter<'a> {
    pub(crate) canvas: PixmapMut<'a>,
    pub(crate) place: Transform,
}

impl Painter<'_> {
    fn paint(colour: Color, opacity: f32) -> Paint<'static> {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let alpha = f32::from(colour.alpha()) * opacity.clamp(0.0, 1.0);
        paint.set_color_rgba8(colour.red(), colour.green(), colour.blue(), alpha as u8);
        paint
    }

    pub(crate) fn fill(&mut self, path: Option<Path>, colour: Color, opacity: f32) {
        if let Some(path) = path {
            let paint = Self::paint(colour, opacity);
            self.canvas
                .fill_path(&path, &paint, FillRule::Winding, self.place, None);
        }
    }

    /// Light that gets weaker with the distance from `centre`.
    pub(crate) fn glow(
        &mut self,
        path: Option<Path>,
        centre: Point,
        radius: f32,
        colour: Color,
        opacity: f32,
    ) {
        let stop = |at: f32, part: f32| {
            let alpha = (opacity * part).clamp(0.0, 1.0) * 255.0;
            let (red, green, blue) = (colour.red(), colour.green(), colour.blue());
            GradientStop::new(
                at,
                tiny_skia::Color::from_rgba8(red, green, blue, alpha as u8),
            )
        };
        let centre = tiny_skia::Point::from_xy(centre.0, centre.1);
        let shader = RadialGradient::new(
            centre,
            0.0,
            centre,
            radius,
            vec![
                stop(0.0, 1.0),
                stop(0.3, 0.5),
                stop(0.65, 0.15),
                stop(1.0, 0.0),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let (Some(path), Some(shader)) = (path, shader) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            self.canvas
                .fill_path(&path, &paint, FillRule::Winding, self.place, None);
        }
    }

    pub(crate) fn stroke(&mut self, path: Option<Path>, colour: Color, width: f32, opacity: f32) {
        if let Some(path) = path {
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            let paint = Self::paint(colour, opacity);
            self.canvas
                .stroke_path(&path, &paint, &stroke, self.place, None);
        }
    }

    pub(crate) fn line(&mut self, points: &[Point], colour: Color, width: f32, opacity: f32) {
        let mut path = PathBuilder::new();
        for (index, (x, y)) in points.iter().enumerate() {
            if index == 0 {
                path.move_to(*x, *y);
            } else {
                path.line_to(*x, *y);
            }
        }
        self.stroke(path.finish(), colour, width, opacity);
    }
}

pub(crate) fn circle(x: f32, y: f32, radius: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, radius)
}

pub(crate) fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    polygon(&frame(x, y, width, height, radius))
}

pub(crate) fn polygon(points: &[Point]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (index, (x, y)) in points.iter().enumerate() {
        if index == 0 {
            path.move_to(*x, *y);
        } else {
            path.line_to(*x, *y);
        }
    }
    path.close();
    path.finish()
}

pub(crate) fn arc(x: f32, y: f32, radius: f32, from: f32, to: f32) -> Vec<Point> {
    const STEPS: u8 = 72;
    (0..=STEPS)
        .map(|step| {
            let angle = mix(from, to, f32::from(step) / f32::from(STEPS));
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect()
}

/// A rectangle with round corners that ends where it starts.
pub(crate) fn frame(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Vec<Point> {
    let (left, top) = (x + radius, y + radius);
    let (right, bottom) = (x + width - radius, y + height - radius);
    let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
    let mut points = Vec::new();
    for (corner, turn) in corners.into_iter().zip([2.0_f32, 3.0, 4.0, 5.0]) {
        for step in 0..=6_u8 {
            let angle = (turn + f32::from(step) / 6.0) * PI / 2.0;
            points.push((
                corner.0 + radius * angle.cos(),
                corner.1 + radius * angle.sin(),
            ));
        }
    }
    points.push((x, top));
    points
}

pub(crate) fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// From one colour to another; opaque.
pub(crate) fn mixed(from: Color, to: Color, part: f32) -> Color {
    let part = part.clamp(0.0, 1.0);
    let channel = |from: u8, to: u8| mix(from.into(), to.into(), part).round() as u8;
    Color::from_rgb_u8(
        channel(from.red(), to.red()),
        channel(from.green(), to.green()),
        channel(from.blue(), to.blue()),
    )
}

/// Starts and ends slowly.
pub(crate) fn smooth(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}
