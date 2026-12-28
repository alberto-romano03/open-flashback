//! Scrolls a grid of 500 synthetic photos and reports how evenly frames arrive.
//!
//! `cargo run --release -p flashback-ui --example scroll_bench -- <seconds> [maximized]`
//! To compare with the GPU, add `--features gpu` and set `SLINT_BACKEND=winit-femtovg`.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{
    ComponentHandle, Image, Model, ModelRc, ModelTracker, Rgb8Pixel, SharedPixelBuffer, VecModel,
};

slint::slint! {
    #[edition = "1.19"]
    import { ListView } from "std-widgets.slint";

    export component Bench inherits Window {
        in property <[[image]]> rows;
        in property <length> tile: 236px;
        // The scroll position for this moment.
        callback position() -> length;
        // Called while drawing, so exactly once per frame.
        pure callback drawn(duration) -> color;

        // The list manages its own position, so it is set anew on every frame.
        property <duration> clock: animation-tick();
        changed clock => {
            list.content-y = -root.position();
        }

        title: "Scroll bench";
        preferred-width: 1280px;
        preferred-height: 720px;
        background: #f2ede5;

        // One pixel whose colour is only looked up when a frame is drawn.
        Rectangle {
            x: 0;
            y: 0;
            width: 1px;
            height: 1px;
            background: root.drawn(root.clock);
        }

        list := ListView {
            for photos in root.rows: HorizontalLayout {
                height: root.tile * 0.75 + 12px;
                spacing: 12px;
                padding-left: 20px;
                padding-bottom: 12px;
                alignment: start;

                for photo in photos: Rectangle {
                    width: root.tile;
                    border-radius: 12px;
                    clip: true;

                    Image {
                        width: 100%;
                        height: 100%;
                        source: photo;
                        image-fit: cover;
                    }
                }
            }
        }
    }
}

const PHOTOS: usize = 500;
/// Tile size in pixels at 175 % scaling, so the thumbnail matches the screen.
const THUMB: (u32, u32) = (413, 310);
/// A fast flick, in logical pixels per second.
const SPEED: f32 = 2500.0;

/// Builds each row when it scrolls into view, as the real gallery will: every
/// photo is a new image that the renderer has not seen before.
struct Rows {
    columns: usize,
    noise: Vec<u8>,
}

impl Rows {
    fn photo(&self, index: usize) -> Image {
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(THUMB.0, THUMB.1);
        let start = (index * 7919) % (self.noise.len() - pixels.as_bytes().len());
        let length = pixels.as_bytes().len();
        pixels
            .make_mut_bytes()
            .copy_from_slice(&self.noise[start..start + length]);
        Image::from_rgb8(pixels)
    }
}

impl Model for Rows {
    type Data = ModelRc<Image>;

    fn row_count(&self) -> usize {
        PHOTOS.div_ceil(self.columns)
    }

    fn row_data(&self, row: usize) -> Option<Self::Data> {
        let first = row * self.columns;
        let last = (first + self.columns).min(PHOTOS);
        (first < PHOTOS)
            .then(|| ModelRc::new(VecModel::from_iter((first..last).map(|i| self.photo(i)))))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let seconds: u64 = args.next().as_deref().unwrap_or("10").parse()?;
    let maximized = args.next().as_deref() == Some("maximized");

    let bench = Bench::new()?;
    let noise: Vec<u8> = (0..2_000_000_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let noise = Rc::new(noise);
    let columns = if maximized { 6 } else { 5 };
    bench.set_rows(ModelRc::new(Rows {
        columns,
        noise: noise.to_vec(),
    }));
    // Only takes effect once the window exists.
    let maximize = slint::Timer::default();
    if maximized {
        let bench = bench.as_weak();
        maximize.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(300),
            move || {
                if let Some(bench) = bench.upgrade() {
                    bench.window().set_maximized(true);
                }
            },
        );
    }

    let tile = bench.get_tile();
    let distance = PHOTOS.div_ceil(columns) as f32 * (tile * 0.75 + 12.0) - 1000.0;
    let started = Instant::now();
    let frames: Rc<RefCell<Vec<Instant>>> = Rc::default();
    bench.on_drawn({
        let frames = frames.clone();
        move |_| {
            frames.borrow_mut().push(Instant::now());
            slint::Color::from_rgb_u8(0xf2, 0xed, 0xe5)
        }
    });
    bench.on_position(move || {
        // Down to the end, back up, and so on.
        let travelled = started.elapsed().as_secs_f32() * SPEED % (2.0 * distance);
        distance - (travelled - distance).abs()
    });
    slint::Timer::single_shot(Duration::from_secs(seconds), || {
        // Ends the program either way; an error means the loop is already gone.
        let _ = slint::quit_event_loop();
    });
    bench.run()?;

    report(&bench, &frames.borrow());
    Ok(())
}

/// Leaves out the first second, which covers start-up.
fn report(bench: &Bench, frames: &[Instant]) {
    let Some(first) = frames.first() else {
        println!("no frames were drawn");
        return;
    };
    let mut gaps: Vec<f64> = frames
        .windows(2)
        .filter(|pair| pair[0].duration_since(*first) > Duration::from_secs(1))
        .map(|pair| pair[1].duration_since(pair[0]).as_secs_f64() * 1000.0)
        .collect();
    gaps.sort_by(f64::total_cmp);
    if gaps.is_empty() {
        println!("too few frames to measure: {}", frames.len());
        return;
    }
    let at = |share: f64| gaps[((gaps.len() - 1) as f64 * share) as usize];
    let size = bench.window().size();
    println!(
        "{}x{} frames={} fps={:.1} gap_ms p50={:.1} p95={:.1} p99={:.1} max={:.1} over_25ms={}",
        size.width,
        size.height,
        gaps.len(),
        1000.0 * gaps.len() as f64 / gaps.iter().sum::<f64>(),
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0),
        gaps.iter().filter(|gap| **gap > 25.0).count(),
    );
}
