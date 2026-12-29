//! New colours spread in a circle from the place where they were chosen.
//!
//! The window changes at once, below a picture of how it was before. A hole
//! grows in that picture.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::paint::smooth;
use crate::{AppWindow, Reveal, Theme};

pub(crate) fn connect(window: &AppWindow) {
    let cover: Rc<RefCell<Option<Cover>>> = Rc::default();
    let reveal = window.global::<Reveal>();
    reveal.on_switch_night({
        let (window, cover) = (window.as_weak(), cover.clone());
        move |x, y| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let old = Cover::new(&window, x, y);
            let (reveal, theme) = (window.global::<Reveal>(), window.global::<Theme>());
            reveal.set_picture(old.as_ref().map(Cover::picture).unwrap_or_default());
            reveal.set_running(old.is_some());
            *cover.borrow_mut() = old;
            theme.set_night(!theme.get_night());
            theme.invoke_chosen();
        }
    });
    reveal.on_step({
        let (window, cover) = (window.as_weak(), cover.clone());
        move || {
            let Some(window) = window.upgrade() else {
                return;
            };
            let reveal = window.global::<Reveal>();
            let mut cover = cover.borrow_mut();
            let Some(old) = cover.as_mut() else { return };
            // Making the picture of the window took a moment that does not count.
            let started = *old.started.get_or_insert_with(Instant::now);
            let whole = window.global::<Theme>().get_reveal().max(1) as f32;
            let part = started.elapsed().as_secs_f32() * 1000.0 / whole;
            if part >= 1.0 {
                *cover = None;
                reveal.set_running(false);
                reveal.set_picture(Image::default());
                return;
            }
            // Otherwise the pixels would be shared, and copied for the change.
            reveal.set_picture(Image::default());
            old.open(smooth(part));
            reveal.set_picture(old.picture());
        }
    });
    reveal.on_end({
        let window = window.as_weak();
        move || {
            *cover.borrow_mut() = None;
            if let Some(window) = window.upgrade() {
                let reveal = window.global::<Reveal>();
                reveal.set_running(false);
                reveal.set_picture(Image::default());
            }
        }
    });
}

/// The window without its title bar, as it was.
struct Cover {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    /// Where the hole starts, and how far it is from there to the farthest corner.
    centre: (f32, f32),
    reach: f32,
    radius: f32,
    started: Option<Instant>,
}

impl Cover {
    fn new(window: &AppWindow, x: f32, y: f32) -> Option<Self> {
        let shot = match window.window().take_snapshot() {
            Ok(shot) => shot,
            Err(error) => {
                tracing::warn!(%error, "dark mode comes without its animation");
                return None;
            }
        };
        let scale = window.window().scale_factor();
        let top = (window.global::<Theme>().get_title_bar_height() * scale).round() as u32;
        let (width, height) = (shot.width(), shot.height().checked_sub(top)?);
        if width == 0 || height == 0 {
            return None;
        }
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let below = shot.as_slice().get(top as usize * width as usize..)?;
        pixels.make_mut_slice().copy_from_slice(below);
        Some(Self::with(
            pixels,
            (x * scale, y.mul_add(scale, -(top as f32))),
        ))
    }

    fn with(pixels: SharedPixelBuffer<Rgba8Pixel>, centre: (f32, f32)) -> Self {
        let far = |at: f32, end: u32| at.abs().max((end as f32 - at).abs());
        let reach = far(centre.0, pixels.width()).hypot(far(centre.1, pixels.height()));
        Self {
            pixels,
            centre,
            reach,
            radius: 0.0,
            started: None,
        }
    }

    fn picture(&self) -> Image {
        Image::from_rgba8_premultiplied(self.pixels.clone())
    }

    /// Makes the hole this large, from 0 to 1. Only the ring that is new is touched.
    fn open(&mut self, part: f32) {
        let (before, now) = (self.radius, self.reach * part);
        if now <= before {
            return;
        }
        self.radius = now;
        let width = self.pixels.width() as usize;
        let (left, top) = self.centre;
        // Half the width of a circle at this height; `None` above and below it.
        let half = |radius: f32, away: f32| {
            let square = radius * radius - away * away;
            (radius > 0.0 && square > 0.0).then(|| square.sqrt())
        };
        let column = |x: f32| (x.max(0.0) as usize).min(width);
        for (row, line) in self
            .pixels
            .make_mut_slice()
            .chunks_exact_mut(width)
            .enumerate()
        {
            let away = row as f32 + 0.5 - top;
            let Some(outer) = half(now + 0.5, away) else {
                continue;
            };
            // What the last picture left untouched or half transparent.
            let inner = half(before - 0.5, away).unwrap_or(0.0);
            let sides = [
                column(left - outer)..column(left - inner + 1.0),
                column(left + inner)..column(left + outer + 1.0),
            ];
            for side in sides {
                let start = side.start;
                for (offset, pixel) in line[side].iter_mut().enumerate() {
                    let across = (start + offset) as f32 + 0.5 - left;
                    let cover = (across.hypot(away) - now + 0.5).clamp(0.0, 1.0);
                    if cover < 1.0 {
                        let fade = |value: u8| (f32::from(value) * cover) as u8;
                        *pixel = Rgba8Pixel::new(
                            fade(pixel.r),
                            fade(pixel.g),
                            fade(pixel.b),
                            fade(pixel.a),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hole_grows_until_nothing_is_left() {
        let (width, height) = (97_u32, 61_u32);
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        pixels
            .make_mut_slice()
            .fill(Rgba8Pixel::new(10, 20, 30, 255));
        // One of them outside, as when the switch was scrolled away.
        for centre in [(80.0, 12.0), (30.5, -9.0)] {
            let mut cover = Cover::with(pixels.clone(), centre);
            for step in 1_u8..=20 {
                let part = f32::from(step) / 20.0;
                cover.open(part);
                let radius = cover.reach * part;
                for (index, pixel) in (0_u32..).zip(cover.pixels.as_slice()) {
                    let (x, y) = ((index % width) as f32 + 0.5, (index / width) as f32 + 0.5);
                    let distance = (x - centre.0).hypot(y - centre.1);
                    if distance < radius - 1.0 {
                        assert_eq!(pixel.a, 0, "inside, at {x}, {y}");
                    } else if distance > radius + 1.0 {
                        assert_eq!(pixel.a, 255, "outside, at {x}, {y}");
                    }
                }
            }
            assert!(cover.pixels.as_slice().iter().all(|pixel| pixel.a == 0));
        }
    }
}
