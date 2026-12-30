//! Simple shapes for the animations.
//!
//! Slint's software renderer cannot draw them, so they are painted with the
//! library that Slint uses for its drawings.

use std::f32::consts::PI;

use slint::Color;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform,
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

/// Starts and ends slowly.
pub(crate) fn smooth(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}
