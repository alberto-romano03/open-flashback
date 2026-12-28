//! The animation of the transfer page.
//!
//! Slint's software renderer cannot draw such lines, so they are painted here,
//! with the library that Slint uses for its drawings.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform,
};

/// Icons are designed on a square of this size.
const GRID: f32 = 24.0;
/// The space the scene is designed for, in logical pixels.
const WIDTH: f32 = 340.0;
const HEIGHT: f32 = 248.0;
/// An icon needs this long to shrink away, and the next one to grow.
const ZOOM: f32 = 0.22;
/// Each icon stays this long while photos arrive.
const TURN: f32 = 1.7;
/// Photos on their way at the same time.
const FLYING: u8 = 5;
const FLIGHT: f32 = 2.6;
/// Largest picture, for very large windows.
const MOST_PIXELS: f32 = 4000.0;

type Point = (f32, f32);
type Icon = Vec<Vec<Point>>;

/// What the scene tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Connecting,
    Wifi,
    Listing,
    Downloading,
    Deleting,
    Done,
    Failed,
}

pub(crate) struct Palette {
    pub(crate) ink: Color,
    pub(crate) accent: Color,
    pub(crate) brand: Color,
    pub(crate) soft: Color,
    /// The part of the ring that is still empty.
    pub(crate) track: Color,
    pub(crate) card: Color,
}

pub(crate) struct Scene {
    started: Instant,
    act: Option<Act>,
    /// Seconds since the start, when the act began.
    act_began: f32,
    /// The icon that is shown, and how large it is, from 0 to 1.
    shape: Shape,
    size: f32,
    /// The part of the ring that is drawn, on its way to the real progress.
    ring: f32,
    last: f32,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            act: None,
            act_began: 0.0,
            shape: Shape::Bluetooth,
            size: 1.0,
            ring: 0.0,
            last: 0.0,
        }
    }
}

impl Scene {
    /// Paints the scene as it is now, with this size in screen pixels.
    pub(crate) fn draw(
        &mut self,
        size: (f32, f32),
        act: Act,
        progress: f32,
        palette: &Palette,
    ) -> Option<Image> {
        self.draw_at(self.started.elapsed(), size, act, progress, palette)
    }

    fn draw_at(
        &mut self,
        time: Duration,
        (width, height): (f32, f32),
        act: Act,
        progress: f32,
        palette: &Palette,
    ) -> Option<Image> {
        let (width, height) = (width.min(MOST_PIXELS), height.min(MOST_PIXELS));
        if width < 1.0 || height < 1.0 {
            return None;
        }
        let now = time.as_secs_f32();
        self.advance(now, act, progress);

        let mut buffer =
            SharedPixelBuffer::<Rgba8Pixel>::new(width.round() as u32, height.round() as u32);
        let (columns, rows) = (buffer.width(), buffer.height());
        let canvas = PixmapMut::from_bytes(buffer.make_mut_bytes(), columns, rows)?;
        let zoom = (width / WIDTH).min(height / HEIGHT);
        // The origin is the centre of the ring.
        let place = Transform::from_scale(zoom, zoom).post_translate(width / 2.0, height / 2.0);
        let mut painter = Painter { canvas, place };
        self.paint(&mut painter, now, act, palette);
        Some(Image::from_rgba8_premultiplied(buffer))
    }

    fn advance(&mut self, now: f32, act: Act, progress: f32) {
        if self.act != Some(act) {
            // The first act needs no change.
            if self.act.is_none() {
                self.shape = act.shape(0.0);
            }
            self.act = Some(act);
            self.act_began = now;
        }
        let passed = (now - self.last).max(0.0);
        let shape = act.shape(now - self.act_began);
        if shape == self.shape {
            self.size = (self.size + passed / ZOOM).min(1.0);
        } else {
            // First the old icon goes, from whatever size it has.
            self.size -= passed / ZOOM;
            if self.size <= 0.0 {
                self.size = 0.0;
                self.shape = shape;
            }
        }
        let target = if act == Act::Done { 1.0 } else { progress };
        self.ring += (target.clamp(0.0, 1.0) - self.ring) * (1.0 - (-6.0 * passed).exp());
        self.last = now;
    }

    fn paint(&self, painter: &mut Painter, now: f32, act: Act, palette: &Palette) {
        let age = now - self.act_began;
        match act {
            Act::Connecting | Act::Wifi => ripples(painter, now, palette.brand),
            Act::Downloading => photos(painter, age, palette, 1.0),
            Act::Deleting => photos(painter, age, palette, -1.0),
            Act::Done => rays(painter, age, palette.accent),
            Act::Listing | Act::Failed => {}
        }

        painter.fill(circle(0.0, 0.0, 66.0), palette.soft, 1.0);
        let ring = |from: f32, part: f32| arc(0.0, 0.0, 80.0, from, from + part * TAU);
        painter.line(&ring(0.0, 1.0), palette.track, 6.0, 1.0);
        let top = -PI / 2.0;
        match act {
            // Nobody knows how long these take.
            Act::Connecting | Act::Wifi | Act::Listing => {
                let length = 0.17 + 0.07 * (now * 2.1).sin();
                painter.line(&ring(now * 3.2, length), palette.accent, 6.0, 1.0);
            }
            Act::Failed => painter.line(&ring(top, self.ring), palette.accent, 6.0, 0.45),
            _ => painter.line(&ring(top, self.ring), palette.accent, 6.0, 1.0),
        }

        let breath = if matches!(act, Act::Done | Act::Failed) {
            0.0
        } else {
            0.025 * (now * 2.4).sin()
        };
        let size = smooth(self.size);
        // Nothing can be drawn at no size.
        if size < 0.02 {
            return;
        }
        let scale = 2.9 * size * (1.0 + breath);
        let centred = Transform::from_translate(-GRID / 2.0, -GRID / 2.0).post_scale(scale, scale);
        let before = painter.place;
        painter.place = centred.post_concat(before);
        for line in &self.shape.icon() {
            painter.line(line, palette.ink, 1.9, size);
        }
        painter.place = before;
    }
}

impl Act {
    /// The icon after this many seconds.
    fn shape(self, age: f32) -> Shape {
        match self {
            Self::Connecting => Shape::Bluetooth,
            Self::Wifi => Shape::Wifi,
            Self::Listing => Shape::Camera,
            Self::Downloading => {
                let turns = [Shape::Download, Shape::Camera, Shape::Photo, Shape::Film];
                turns[(age / TURN) as usize % turns.len()]
            }
            Self::Deleting => Shape::Bin,
            Self::Done => Shape::Check,
            Self::Failed => Shape::Cross,
        }
    }
}

/// A ring of which only this part is left, for a square of `side` pixels. It
/// empties clockwise.
pub(crate) fn countdown(side: f32, part: f32, ink: Color, track: Color) -> Option<Image> {
    let side = side.round().min(MOST_PIXELS);
    if side < 1.0 {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side as u32, side as u32);
    let (columns, rows) = (buffer.width(), buffer.height());
    let canvas = PixmapMut::from_bytes(buffer.make_mut_bytes(), columns, rows)?;
    let place = Transform::from_scale(side / 100.0, side / 100.0);
    let mut painter = Painter { canvas, place };
    let top = -PI / 2.0;
    let ring = |part: f32| arc(50.0, 50.0, 46.0, top + (1.0 - part) * TAU, top + TAU);
    painter.line(&ring(1.0), track, 6.0, 1.0);
    let part = part.clamp(0.0, 1.0);
    // Otherwise a dot would be left.
    if part > 0.001 {
        painter.line(&ring(part), ink, 6.0, 1.0);
    }
    Some(Image::from_rgba8_premultiplied(buffer))
}

/// Rings that spread like radio waves.
fn ripples(painter: &mut Painter, now: f32, colour: Color) {
    for index in 0..2_u8 {
        let part = (now / 2.2 + f32::from(index) / 2.0).fract();
        let ring = circle(0.0, 0.0, 84.0 + 36.0 * part);
        painter.stroke(ring, colour, 2.5, 0.55 * (1.0 - part));
    }
}

/// Small photos that fly into the ring from both sides, or out of it if
/// `direction` is negative.
fn photos(painter: &mut Painter, age: f32, palette: &Palette, direction: f32) {
    for index in 0..FLYING {
        let number = f32::from(index);
        let part = age / FLIGHT - number / f32::from(FLYING);
        // Not all at once at the beginning.
        if part < 0.0 {
            continue;
        }
        let round = part.floor();
        let part = part.fract();
        let part = if direction < 0.0 { 1.0 - part } else { part };
        // Another height every time.
        let height = ((number + round * 3.0) * 2.4).sin();
        let side = if index % 2 == 0 { -1.0 } else { 1.0 };
        let near = part * part;
        let x = side * mix(158.0, 40.0, near);
        let y = height * 74.0 * (1.0 - near) - 30.0 * (part * PI).sin();
        let seen = (part * 5.0).min((1.0 - part) * 4.0).clamp(0.0, 1.0);
        let size = mix(1.0, 0.55, near);
        let before = painter.place;
        painter.place = Transform::from_rotate(side * 16.0 * (1.0 - part) * height)
            .post_scale(size, size)
            .post_translate(x, y)
            .post_concat(before);
        painter.fill(rounded(-17.0, -13.0, 34.0, 26.0, 5.0), palette.brand, seen);
        painter.fill(rounded(-14.5, -10.5, 29.0, 21.0, 3.0), palette.card, seen);
        let hills = [
            (-10.0, 6.0),
            (-3.0, -2.0),
            (2.0, 3.5),
            (5.0, 0.5),
            (10.0, 6.0),
        ];
        painter.line(&hills, palette.brand, 2.2, seen);
        painter.fill(circle(6.5, -5.0, 2.3), palette.accent, seen);
        painter.place = before;
    }
}

/// A short burst, like the sun of the app's title bar.
fn rays(painter: &mut Painter, age: f32, colour: Color) {
    let part = age / 0.9;
    if part >= 1.0 {
        return;
    }
    let spread = 1.0 - (1.0 - part).powi(3);
    for index in 0..20_u8 {
        let (sine, cosine) = (f32::from(index) * TAU / 20.0).sin_cos();
        let from = mix(84.0, 108.0, spread);
        let to = from + 12.0 * (part * PI).sin();
        let ray = [(cosine * from, sine * from), (cosine * to, sine * to)];
        painter.line(&ray, colour, 4.0, 1.0 - part);
    }
}

struct Painter<'a> {
    canvas: PixmapMut<'a>,
    place: Transform,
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

    fn fill(&mut self, path: Option<Path>, colour: Color, opacity: f32) {
        if let Some(path) = path {
            let paint = Self::paint(colour, opacity);
            self.canvas
                .fill_path(&path, &paint, FillRule::Winding, self.place, None);
        }
    }

    fn stroke(&mut self, path: Option<Path>, colour: Color, width: f32, opacity: f32) {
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

    fn line(&mut self, points: &[Point], colour: Color, width: f32, opacity: f32) {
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

fn circle(x: f32, y: f32, radius: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, radius)
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (index, (x, y)) in frame(x, y, width, height, radius).into_iter().enumerate() {
        if index == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path.close();
    path.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Bluetooth,
    Wifi,
    Camera,
    Photo,
    Film,
    Download,
    Bin,
    Check,
    Cross,
}

impl Shape {
    #[cfg(test)]
    const ALL: [Self; 9] = [
        Self::Bluetooth,
        Self::Wifi,
        Self::Camera,
        Self::Photo,
        Self::Film,
        Self::Download,
        Self::Bin,
        Self::Check,
        Self::Cross,
    ];

    fn icon(self) -> Icon {
        match self {
            Self::Bluetooth => {
                vec![vec![
                    (7.0, 7.0),
                    (17.0, 17.0),
                    (12.0, 22.0),
                    (12.0, 2.0),
                    (17.0, 7.0),
                    (7.0, 17.0),
                ]]
            }
            Self::Wifi => {
                let wave = |radius| arc(12.0, 20.0, radius, 1.255 * PI, 1.745 * PI);
                vec![
                    wave(15.0),
                    wave(10.0),
                    wave(5.0),
                    arc(12.0, 20.0, 0.3, 0.0, TAU),
                ]
            }
            // A compact camera with a strap.
            Self::Camera => vec![
                frame(1.5, 6.0, 21.0, 13.0, 2.5),
                arc(10.0, 12.5, 3.4, 0.0, TAU),
                frame(15.5, 8.8, 4.0, 2.6, 0.6),
                vec![(5.0, 6.0), (5.0, 4.0), (9.0, 4.0), (9.0, 6.0)],
            ],
            Self::Photo => {
                vec![
                    frame(3.0, 3.0, 18.0, 18.0, 2.5),
                    vec![(3.0, 17.0), (8.5, 11.5), (17.5, 20.5)],
                    arc(15.8, 8.2, 1.8, 0.0, TAU),
                ]
            }
            Self::Film => vec![
                frame(3.0, 3.0, 18.0, 18.0, 2.5),
                vec![(7.8, 3.0), (7.8, 21.0)],
                vec![(16.2, 3.0), (16.2, 21.0)],
                vec![(3.0, 12.0), (21.0, 12.0)],
            ],
            Self::Download => {
                vec![
                    vec![(3.0, 15.0), (3.0, 20.5), (21.0, 20.5), (21.0, 15.0)],
                    vec![(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)],
                    vec![(12.0, 3.0), (12.0, 15.0)],
                ]
            }
            Self::Bin => vec![
                vec![(5.0, 6.0), (6.0, 21.0), (18.0, 21.0), (19.0, 6.0)],
                vec![(3.0, 6.0), (21.0, 6.0)],
                vec![(8.5, 6.0), (8.5, 3.0), (15.5, 3.0), (15.5, 6.0)],
                vec![(12.0, 10.5), (12.0, 16.5)],
            ],
            Self::Check => {
                vec![vec![(4.5, 12.5), (10.0, 18.0), (19.5, 7.0)]]
            }
            Self::Cross => {
                vec![
                    vec![(6.0, 6.0), (18.0, 18.0)],
                    vec![(18.0, 6.0), (6.0, 18.0)],
                ]
            }
        }
    }
}

fn arc(x: f32, y: f32, radius: f32, from: f32, to: f32) -> Vec<Point> {
    const STEPS: u8 = 72;
    (0..=STEPS)
        .map(|step| {
            let angle = mix(from, to, f32::from(step) / f32::from(STEPS));
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect()
}

/// A rectangle with round corners that ends where it starts.
fn frame(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Vec<Point> {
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

fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// Starts and ends slowly.
fn smooth(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PALETTE: Palette = Palette {
        ink: Color::from_rgb_u8(10, 20, 30),
        accent: Color::from_rgb_u8(200, 100, 0),
        brand: Color::from_rgb_u8(0, 100, 100),
        soft: Color::from_rgb_u8(150, 200, 200),
        track: Color::from_rgb_u8(230, 230, 230),
        card: Color::from_rgb_u8(255, 255, 255),
    };

    #[test]
    fn icons_fit_their_square() {
        for shape in Shape::ALL {
            for (x, y) in shape.icon().into_iter().flatten() {
                let fits = |value: f32| (0.0..=GRID).contains(&value);
                assert!(fits(x) && fits(y), "{shape:?} at {x}, {y}");
            }
        }
    }

    #[test]
    fn icons_zoom_out_and_in_without_jumps() {
        let mut scene = Scene::default();
        scene.advance(0.0, Act::Connecting, 0.0);
        assert_eq!((scene.shape, scene.size), (Shape::Bluetooth, 1.0));
        let (mut shape, mut size) = (scene.shape, scene.size);
        let mut seen = vec![shape];
        for step in 0..=200_u8 {
            let now = f32::from(step) / 100.0;
            // The second change comes while the Wi-Fi icon still grows.
            let act = if step < 35 { Act::Wifi } else { Act::Failed };
            scene.advance(now, act, 0.0);
            assert!((scene.size - size).abs() < 0.06, "at {now}");
            if scene.shape != shape {
                assert!(scene.size < 0.01, "icons change only when they are gone");
                seen.push(scene.shape);
            }
            (shape, size) = (scene.shape, scene.size);
        }
        assert_eq!(seen, [Shape::Bluetooth, Shape::Wifi, Shape::Cross]);
        assert!(size > 0.99);
    }

    #[test]
    fn the_ring_follows_the_progress() {
        let mut scene = Scene::default();
        let mut ring = 0.0;
        for step in 1..=100_u8 {
            scene.advance(f32::from(step) / 30.0, Act::Downloading, 0.6);
            assert!(scene.ring >= ring && scene.ring <= 0.6);
            ring = scene.ring;
        }
        assert!(ring > 0.59);
        for step in 1..=100_u8 {
            scene.advance(4.0 + f32::from(step) / 30.0, Act::Done, 0.6);
        }
        assert!(scene.ring > 0.99);
    }

    #[test]
    fn every_act_can_be_painted() {
        let mut scene = Scene::default();
        let acts = [
            Act::Connecting,
            Act::Wifi,
            Act::Listing,
            Act::Downloading,
            Act::Deleting,
            Act::Done,
            Act::Failed,
        ];
        for (second, act) in (0_u8..).zip(acts) {
            let time = Duration::from_secs(second.into());
            let picture = scene.draw_at(time, (400.0, 248.0), act, 0.5, &PALETTE);
            assert_eq!(picture.unwrap().size().width, 400, "{act:?}");
        }
        let nothing = scene.draw_at(Duration::ZERO, (0.0, 0.0), Act::Done, 1.0, &PALETTE);
        assert!(nothing.is_none());
    }
}
