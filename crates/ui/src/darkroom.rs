//! The animation while a roll is developed.
//!
//! A film comes out of its cassette and drifts through a darkroom, in which
//! the sun of the logo is the lamp. On their way the pictures appear: first
//! the shapes, then the colours. The more photos are done, the farther the
//! film has come. When the roll is ready, the light goes on.

use std::f32::consts::{PI, TAU};
use std::time::Instant;

use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer};
use tiny_skia::{PixmapMut, Transform};

use crate::paint::{Painter, circle, mix, mixed, polygon, rounded, smooth};

/// The height the scene is designed for, in logical pixels. It may be as wide
/// as it wants, normally about 370.
const HEIGHT: f32 = 196.0;
const MOST_PIXELS: f32 = 4000.0;

/// Where the film leaves the cassette, and the line it follows.
const MOUTH: f32 = 74.0;
const MIDDLE: f32 = 118.0;
/// Of the film and its frames.
const TALL: f32 = 74.0;
const FRAME: (f32, f32) = (69.0, 46.0);
const PITCH: f32 = 76.0;
/// The blank start of the film, in frames.
const LEADER: f32 = 0.45;
/// Frames that come out by themselves at the start, and until the end.
const FIRST: f32 = 3.6;
const REST: f32 = 9.0;
/// Seconds for the film to come out at the start, and to go back in.
const ENTRANCE: f32 = 1.3;
/// Frames per second while nothing is reported.
const DRIFT: f32 = 0.12;
const PICTURES: i32 = 5;

const NIGHT: Color = Color::from_rgb_u8(0x1d, 0x13, 0x11);
/// The orange film base, and a frame on which nothing can be seen yet.
const BASE: Color = Color::from_rgb_u8(0x9c, 0x50, 0x26);
const LATENT: Color = Color::from_rgb_u8(0x4a, 0x24, 0x15);
const SUN: Color = Color::from_rgb_u8(0xf5, 0xb8, 0x45);
const CREAM: Color = Color::from_rgb_u8(0xfb, 0xf3, 0xe4);
const INK: Color = Color::from_rgb_u8(0x2b, 0x27, 0x25);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Developing,
    /// The film goes back.
    Cancelling,
    Ready,
}

/// Colours of the theme.
pub(crate) struct Palette {
    pub(crate) accent: Color,
    pub(crate) body: Color,
    pub(crate) strap: Color,
}

pub(crate) struct Darkroom {
    started: Instant,
    last: f32,
    /// How much film is out, in frames.
    out: f32,
    /// The reported part, followed smoothly.
    part: f32,
    /// From darkness to light, from 0 to 1.
    light: f32,
    /// Seconds since the roll is ready.
    ready: f32,
    /// How far the lamp has turned, in degrees.
    turned: f32,
}

impl Default for Darkroom {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            last: 0.0,
            out: 0.0,
            part: 0.0,
            light: 0.0,
            ready: 0.0,
            turned: 0.0,
        }
    }
}

impl Darkroom {
    /// Paints the scene as it is now, with this size in screen pixels.
    /// `round` is the radius of its upper corners.
    pub(crate) fn draw(
        &mut self,
        size: (f32, f32),
        round: f32,
        act: Act,
        progress: f32,
        palette: &Palette,
    ) -> Option<Image> {
        let now = self.started.elapsed().as_secs_f32();
        self.advance(now, act, progress);
        self.paint(now, size, round, palette)
    }

    fn advance(&mut self, now: f32, act: Act, progress: f32) {
        // After a break, such as a minimized window, it goes on where it was.
        let passed = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        let follow = |speed: f32| 1.0 - (-speed * passed).exp();
        match act {
            Act::Developing => {
                self.part += (progress.clamp(0.0, 1.0) - self.part) * follow(5.0);
                let entrance = FIRST * settle(now / ENTRANCE);
                let wanted = entrance + REST * self.part + DRIFT * now;
                // Never backwards.
                self.out = self.out.max(wanted);
            }
            Act::Cancelling => self.out -= self.out * follow(3.5),
            Act::Ready => {
                self.ready += passed;
                self.light += (1.0 - self.light) * follow(5.0);
                self.out += passed * 1.6 * (-1.8 * self.ready).exp();
            }
        }
        let speed = match act {
            Act::Developing => 16.0 + 40.0 * (0.5 + 0.5 * (now * 1.9).sin()).powi(3),
            Act::Cancelling => -120.0,
            Act::Ready => 420.0 * (-2.6 * self.ready).exp(),
        };
        self.turned = (self.turned + speed * passed).rem_euclid(360.0);
    }

    fn paint(
        &self,
        now: f32,
        (width, height): (f32, f32),
        round: f32,
        palette: &Palette,
    ) -> Option<Image> {
        let (width, height) = (width.min(MOST_PIXELS), height.min(MOST_PIXELS));
        if width < 1.0 || height < 1.0 {
            return None;
        }
        let mut buffer =
            SharedPixelBuffer::<Rgba8Pixel>::new(width.round() as u32, height.round() as u32);
        let (columns, rows) = (buffer.width(), buffer.height());
        let canvas = PixmapMut::from_bytes(buffer.make_mut_bytes(), columns, rows)?;
        // The film may be longer than designed, but never too low.
        let zoom = height / HEIGHT;
        let wide = width / zoom;
        let mut painter = Painter {
            canvas,
            place: Transform::from_scale(zoom, zoom),
        };
        self.room(&mut painter, now, wide, round / zoom, palette);
        self.film(&mut painter, now, wide);
        self.cassette(&mut painter, palette);
        Some(Image::from_rgba8_premultiplied(buffer))
    }

    /// The walls, the lamp and the dust in its light.
    fn room(&self, painter: &mut Painter, now: f32, wide: f32, round: f32, palette: &Palette) {
        let lamp = (wide * 0.6, 21.0);
        let day = mixed(palette.accent, CREAM, 0.82);
        // Round corners above only: the lower ones are outside.
        let wall = || rounded(0.0, 0.0, wide, HEIGHT + round + 1.0, round);
        painter.fill(wall(), mixed(NIGHT, day, self.light * 0.85), 1.0);
        // A lamp is never quite still.
        let flicker = 1.0 + 0.05 * (now * 2.3).sin() + 0.03 * (now * 5.1).sin();
        let strong = mix(0.62, 0.7, self.light) * flicker;
        let glow = mixed(palette.accent, SUN, mix(0.35, 0.8, self.light));
        painter.glow(
            wall(),
            lamp,
            wide * mix(0.62, 0.95, self.light),
            glow,
            strong,
        );

        for index in 0..11_u8 {
            let number = f32::from(index);
            let life = (now * (0.05 + 0.011 * (number * 1.7).sin()) + number * 0.37).fract();
            let x = wide * (number * 0.618).fract() + 9.0 * (now * 0.6 + number).sin();
            let near = 1.0 - ((x - lamp.0) / (wide * 0.6)).abs().min(1.0);
            let seen = (life * PI).sin() * near * 0.5;
            let size = 0.8 + 0.5 * (number * 2.1).sin().abs();
            painter.fill(circle(x, HEIGHT * (1.0 - life), size), SUN, seen);
        }

        if self.ready > 0.0 {
            self.rays(painter, lamp);
        }
        let grown = 1.0 + 0.22 * (self.ready * 3.4).min(PI).sin();
        painter.fill(star(lamp, 15.0 * grown, self.turned), SUN, 1.0);
    }

    fn rays(&self, painter: &mut Painter, lamp: (f32, f32)) {
        let part = (self.ready / 0.8).min(1.0);
        let spread = settle(part);
        for index in 0..24_u8 {
            let (sine, cosine) = (f32::from(index) * TAU / 24.0 + 0.13).sin_cos();
            let from = mix(20.0, 62.0, spread);
            let to = from + 16.0 * (part * PI).sin();
            let at = |far: f32| (lamp.0 + cosine * far, lamp.1 + sine * far);
            painter.line(&[at(from), at(to)], SUN, 3.0, 1.0 - part);
        }
    }

    /// Height of the film at this place, and its slope. It moves like in a
    /// bath, but not where the cassette holds it.
    fn wave(now: f32, x: f32) -> (f32, f32) {
        let free = ((x - MOUTH) / 150.0).clamp(0.0, 1.0);
        let high = 5.0 * free * free;
        let turn = x * 0.021 - now * 1.7;
        (MIDDLE + high * turn.sin(), high * 0.021 * turn.cos())
    }

    fn film(&self, painter: &mut Painter, now: f32, wide: f32) {
        let end = (MOUTH + self.out * PITCH).min(wide + PITCH);
        if end <= MOUTH + 1.0 {
            return;
        }
        let edge = |offset: f32| {
            let steps = ((end - MOUTH) / 6.0).ceil() as u16;
            (0..=steps).map(move |step| {
                let x = mix(MOUTH, end, f32::from(step) / f32::from(steps));
                (x, Self::wave(now, x).0 + offset)
            })
        };
        let band = |above: f32, below: f32| {
            let mut points: Vec<_> = edge(above).collect();
            points.extend(edge(below).collect::<Vec<_>>().into_iter().rev());
            polygon(&points)
        };
        let half = TALL / 2.0;
        painter.fill(
            band(9.0 - half, 9.0 + half),
            Color::from_rgb_u8(0, 0, 0),
            0.22,
        );
        let base = mixed(BASE, SUN, self.light * 0.25);
        painter.fill(band(-half, half), base, 1.0);

        // Eight holes per frame above and below, as on real film.
        let hole = mixed(NIGHT, CREAM, self.light * 0.75);
        let step = PITCH / 8.0;
        let mut x = end - step * 0.5;
        while x > MOUTH + 2.0 {
            if x < wide + 4.0 {
                let (y, _) = Self::wave(now, x);
                for side in [-1.0, 1.0] {
                    let top = y + side * (half - 6.5) - 3.0;
                    painter.fill(rounded(x - 2.3, top, 4.6, 6.0, 1.3), hole, 0.9);
                }
            }
            x -= step;
        }

        let before = painter.place;
        for index in 0..=(self.out.ceil() as i32) {
            let x = end_of(self.out) - (LEADER + 0.5 + index as f32) * PITCH;
            if x > wide + PITCH / 2.0 {
                continue;
            }
            // Still inside the cassette, which is painted over its start.
            if x < MOUTH - FRAME.0 / 2.0 {
                break;
            }
            let (y, slope) = Self::wave(now, x);
            painter.place = Transform::from_rotate(slope.atan().to_degrees())
                .post_translate(x, y)
                .post_concat(before);
            let far = (x - MOUTH - 30.0) / (wide - MOUTH - 100.0);
            picture(painter, index % PICTURES, far.max(self.light));
        }
        painter.place = before;
    }

    /// In the colours of the camera, with a sun on it.
    fn cassette(&self, painter: &mut Painter, palette: &Palette) {
        let (left, top, wide, tall) = (18.0, MIDDLE - 45.0, 54.0, 90.0);
        let metal = Color::from_rgb_u8(0xc9, 0xc2, 0xba);
        painter.fill(
            rounded(left + 5.0, top + 8.0, wide, tall, 7.0),
            Color::from_rgb_u8(0, 0, 0),
            0.25,
        );
        // The spool, which turns while film comes out.
        painter.fill(rounded(left + 17.0, top - 9.0, 20.0, 14.0, 2.5), INK, 1.0);
        let turn = self.out * 2.6;
        for index in 0..4_u8 {
            let (sine, cosine) = (turn + f32::from(index) * PI / 2.0).sin_cos();
            // Only what is in front.
            if cosine > 0.0 {
                let x = left + 27.0 + 8.5 * sine;
                painter.line(&[(x, top - 7.0), (x, top - 3.0)], metal, 1.6, cosine);
            }
        }
        // The lips, between which the film comes out.
        painter.fill(
            rounded(MOUTH - 9.0, top + 5.0, 12.0, tall - 10.0, 2.5),
            INK,
            1.0,
        );
        painter.fill(rounded(left, top, wide, tall, 5.0), palette.body, 1.0);
        painter.fill(
            rounded(left, top + 14.0, wide, tall - 28.0, 0.5),
            palette.strap,
            1.0,
        );
        painter.fill(rounded(left, top + tall - 32.0, wide, 5.0, 0.5), CREAM, 0.9);
        painter.fill(star((left + wide / 2.0, top + 36.0), 12.0, 0.0), SUN, 1.0);
        // Light on something round.
        painter.fill(rounded(left + 7.0, top, 5.0, tall, 2.0), CREAM, 0.18);
        painter.fill(rounded(left + wide - 9.0, top, 9.0, tall, 3.0), INK, 0.16);
        for y in [top - 1.0, top + tall - 6.0] {
            painter.fill(rounded(left - 2.0, y, wide + 4.0, 7.0, 3.0), metal, 1.0);
            painter.fill(rounded(left + 5.0, y + 1.2, 9.0, 1.6, 0.8), CREAM, 0.7);
        }
    }
}

fn end_of(out: f32) -> f32 {
    MOUTH + out * PITCH
}

/// Starts fast and stops slowly.
fn settle(part: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// The sun of the logo.
fn star((x, y): (f32, f32), radius: f32, degrees: f32) -> Option<tiny_skia::Path> {
    let points: Vec<_> = (0..24_u8)
        .map(|index| {
            let far = if index % 2 == 0 { radius } else { radius * 0.8 };
            let angle = degrees.to_radians() + f32::from(index) * TAU / 24.0;
            (x + far * angle.cos(), y + far * angle.sin())
        })
        .collect();
    polygon(&points)
}

/// A small photo around the origin. `stage` goes from 0, when nothing can be
/// seen, to 1.
fn picture(painter: &mut Painter, kind: i32, stage: f32) {
    let (wide, tall) = FRAME;
    let (left, top) = (-wide / 2.0, -tall / 2.0);
    let (right, bottom) = (-left, -top);
    painter.fill(rounded(left, top, wide, tall, 2.5), LATENT, 1.0);
    // First the shapes appear in brown, then the colours.
    let seen = smooth(stage * 1.7);
    let colour = smooth((stage - 0.35) / 0.6);
    if seen < 0.01 {
        return;
    }
    let tone = |red: u8, green: u8, blue: u8| {
        let bright =
            (0.3 * f32::from(red) + 0.59 * f32::from(green) + 0.11 * f32::from(blue)) / 255.0;
        let brown = mixed(LATENT, Color::from_rgb_u8(0xe8, 0xb4, 0x7e), bright);
        mixed(brown, Color::from_rgb_u8(red, green, blue), colour)
    };
    let mut fill = |path, colour| painter.fill(path, colour, seen);
    // Everything between a line and the lower edge.
    let ground = |line: &[(f32, f32)]| {
        let mut points = line.to_vec();
        points.extend([(right, bottom), (left, bottom)]);
        polygon(&points)
    };
    let all = || rounded(left, top, wide, tall, 2.5);
    match kind {
        // Mountains in the evening.
        0 => {
            fill(all(), tone(0xf6, 0xc3, 0x8a));
            fill(circle(13.0, -7.0, 7.0), tone(0xfd, 0xf0, 0xc8));
            let far = [
                (left, 4.0),
                (-22.0, -9.0),
                (-9.0, 3.0),
                (6.0, -4.0),
                (right, 8.0),
            ];
            fill(ground(&far), tone(0xb5, 0x6b, 0x72));
            let near = [
                (left, 14.0),
                (-12.0, 7.0),
                (9.0, 13.0),
                (24.0, 5.0),
                (right, 9.0),
            ];
            fill(ground(&near), tone(0x4d, 0x4a, 0x6b));
        }
        // A boat.
        1 => {
            fill(all(), tone(0xa9, 0xd6, 0xde));
            fill(ground(&[(left, 6.0), (right, 6.0)]), tone(0x2f, 0x7f, 0x8c));
            fill(
                polygon(&[(-2.0, -16.0), (-2.0, 4.0), (-17.0, 4.0)]),
                tone(0xfb, 0xf6, 0xea),
            );
            fill(
                polygon(&[(1.0, -12.0), (1.0, 4.0), (13.0, 4.0)]),
                tone(0xe2, 0x70, 0x2c),
            );
            let hull = [(-19.0, 6.0), (16.0, 6.0), (10.0, 13.0), (-13.0, 13.0)];
            fill(polygon(&hull), tone(0x5b, 0x33, 0x2a));
        }
        // Somebody in front of a wall.
        2 => {
            fill(all(), tone(0xe9, 0xc4, 0x4e));
            let coat = [
                (-16.0, bottom),
                (-13.0, 11.0),
                (-5.0, 7.0),
                (5.0, 7.0),
                (13.0, 11.0),
                (16.0, bottom),
            ];
            fill(polygon(&coat), tone(0x2f, 0x6f, 0x73));
            fill(circle(0.0, -5.5, 10.5), tone(0x3b, 0x26, 0x20));
            fill(circle(0.0, -2.5, 8.0), tone(0xe8, 0xb0, 0x8c));
        }
        // A town at night.
        3 => {
            fill(all(), tone(0x2c, 0x3a, 0x63));
            fill(circle(21.0, -12.0, 5.0), tone(0xf7, 0xed, 0xcf));
            for (index, (x, high)) in [
                (-31.0, 18.0),
                (-18.0, 30.0),
                (-5.0, 22.0),
                (8.0, 27.0),
                (21.0, 15.0),
            ]
            .into_iter()
            .enumerate()
            {
                let shade = if index % 2 == 0 {
                    tone(0x12, 0x17, 0x2e)
                } else {
                    tone(0x1d, 0x25, 0x47)
                };
                fill(rounded(x, bottom - high, 11.0, high, 0.5), shade);
                for row in 0..2_u8 {
                    let y = bottom - high + 4.0 + 7.0 * f32::from(row);
                    fill(
                        rounded(x + 2.0 + 4.0 * f32::from(row), y, 3.0, 3.5, 0.4),
                        tone(0xf5, 0xc4, 0x5a),
                    );
                }
            }
        }
        // A flower.
        _ => {
            fill(all(), tone(0xc9, 0xdc, 0xb4));
            fill(
                ground(&[(left, 16.0), (0.0, 13.0), (right, 17.0)]),
                tone(0x5d, 0x8a, 0x4e),
            );
            fill(rounded(-1.2, 0.0, 2.4, 18.0, 1.0), tone(0x3f, 0x6b, 0x3a));
            for petal in 0..6_u8 {
                let (sine, cosine) = (f32::from(petal) * TAU / 6.0).sin_cos();
                fill(
                    circle(7.0 * cosine, -5.0 + 7.0 * sine, 4.8),
                    tone(0xd9, 0x5f, 0x6c),
                );
            }
            fill(circle(0.0, -5.0, 4.5), tone(0xf6, 0xc9, 0x4a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PALETTE: Palette = Palette {
        accent: Color::from_rgb_u8(0xe2, 0x70, 0x2c),
        body: Color::from_rgb_u8(0xec, 0xe8, 0xe5),
        strap: Color::from_rgb_u8(0x3b, 0x7b, 0x80),
    };

    #[test]
    fn the_film_follows_the_progress_and_goes_back() {
        let mut room = Darkroom::default();
        let mut now = 0.0;
        let mut last = 0.0;
        for step in 0..=120_u8 {
            now += 1.0 / 30.0;
            room.advance(now, Act::Developing, f32::from(step) / 120.0);
            assert!(
                room.out >= last && room.out - last < 0.5,
                "no jumps at {now}"
            );
            last = room.out;
        }
        assert!(room.out > FIRST + 0.8 * REST);
        // A minimized window gets no new pictures for a while.
        now += 60.0;
        room.advance(now, Act::Cancelling, 0.0);
        assert!(room.out > last / 2.0);
        for _ in 0..60 {
            now += 1.0 / 30.0;
            room.advance(now, Act::Cancelling, 0.0);
        }
        assert!(room.out < 0.1);
    }

    #[test]
    fn it_gets_light_when_the_roll_is_ready() {
        let brightness = |room: &Darkroom| {
            let picture = room.paint(1.0, (372.0, 196.0), 20.0, &PALETTE).unwrap();
            let pixels = picture.to_rgba8().unwrap();
            assert_eq!(pixels.as_slice()[0].a, 0, "the corner is round");
            let bytes = pixels.as_bytes().iter();
            bytes.map(|byte| u64::from(*byte)).sum::<u64>()
        };
        let mut room = Darkroom::default();
        room.advance(0.1, Act::Developing, 0.5);
        let dark = brightness(&room);
        for step in 2..=12_u8 {
            room.advance(f32::from(step) / 10.0, Act::Ready, 1.0);
        }
        assert!(brightness(&room) > dark * 5 / 4);
        assert!(room.paint(0.0, (0.0, 0.0), 20.0, &PALETTE).is_none());
    }
}
