//! Changes the colours of a film, to make a filter of one's own.
//!
//! Everything except saturation treats red, green and blue on their own, so it
//! is worked out once for the 256 values that a table can hold.

use flashback_ports::filters::Adjustments;

use super::look::grey;
use super::table::Table;

/// Brighter or darker by this many stops at most.
const STOPS: f32 = 2.0;
/// The same for red against blue, and for green against both.
const WARMTH: f32 = 0.45;
const TINT: f32 = 0.35;
/// How far lights and shadows move, in the direction that has more room and in
/// the other one. More would turn some tones around.
const FAR: f32 = 0.18;
const NEAR: f32 = 0.1;
/// Lights above this value are compressed instead of cut off.
const KNEE: f32 = 0.7;

/// The table of a film with these changes.
pub fn grade(film: &Table, adjustments: &Adjustments) -> Table {
    if *adjustments == Adjustments::default() {
        return film.clone();
    }
    let curves = curves(adjustments);
    let saturation = share(adjustments.saturation);
    let saturation = 1.0 + saturation * if saturation > 0.0 { 1.2 } else { 1.0 };
    film.map(|_, colour| {
        // The table holds whole numbers up to 255.
        let changed: [f32; 3] = std::array::from_fn(|c| curves[c][colour[c] as usize & 255]);
        let [brightness, ..] = grey(changed);
        changed.map(|value| (brightness + (value - brightness) * saturation) * 255.0)
    })
}

fn share(amount: i8) -> f32 {
    f32::from(amount) / 100.0
}

/// What becomes of each value of red, green and blue.
fn curves(adjustments: &Adjustments) -> [[f32; 256]; 3] {
    let warmth = share(adjustments.temperature) * WARMTH;
    let tint = share(adjustments.tint) * TINT;
    // Magenta is the opposite of green.
    let balance = [warmth, -tint, -warmth].map(f32::exp2);
    // Another colour of the light must not make the photo brighter.
    let [brightness, ..] = grey(balance);
    let light = (share(adjustments.exposure) * STOPS).exp2() / brightness;
    balance.map(|gain| {
        let gain = gain * light;
        std::array::from_fn(|value| {
            let value = value as f32 / 255.0;
            // Without this, rounding would change photos that nobody touched.
            let value = if gain == 1.0 {
                value
            } else {
                encode(expose(decode(value), gain))
            };
            let value = contrast(value, share(adjustments.contrast));
            let value = tones(value, adjustments);
            black_point(value, share(adjustments.black_point))
        })
    })
}

/// From the value in a photo to the amount of light.
fn decode(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

/// More light, with white staying white. What gets brighter than white bends
/// back smoothly from [`KNEE`] on.
fn expose(light: f32, gain: f32) -> f32 {
    let light = light * gain;
    if gain <= 1.0 || light <= KNEE {
        return light;
    }
    let above = (light - KNEE) / (1.0 - KNEE);
    let most = (gain - KNEE) / (1.0 - KNEE);
    KNEE + (1.0 - KNEE) * above * (1.0 + above / (most * most)) / (1.0 + above)
}

/// Black, white and the middle stay where they are.
fn contrast(value: f32, amount: f32) -> f32 {
    let bend = amount.abs() * 4.0;
    if bend < 0.01 {
        return value;
    }
    let from_middle = value - 0.5;
    let edge = (bend / 2.0).tanh();
    if amount > 0.0 {
        0.5 + (bend * from_middle).tanh() / (2.0 * edge)
    } else {
        0.5 + (2.0 * edge * from_middle).atanh() / bend
    }
}

/// Moves the dark and the bright tones, but not black and white.
fn tones(value: f32, adjustments: &Adjustments) -> f32 {
    /// The largest value of `x * (1 - x)^3`.
    const PEAK: f32 = 27.0 / 256.0;
    let room = |amount: f32, far: bool| amount * if far { FAR } else { NEAR };
    let (shadows, lights) = (share(adjustments.shadows), share(adjustments.highlights));
    let rest = 1.0 - value;
    value
        + room(shadows, shadows > 0.0) * value * rest.powi(3) / PEAK
        + room(lights, lights < 0.0) * value.powi(3) * rest / PEAK
}

/// Up: black becomes grey, like on an old print. Down: dark tones become black.
fn black_point(value: f32, amount: f32) -> f32 {
    let black = amount * 0.15;
    if black >= 0.0 {
        black + value * (1.0 - black)
    } else {
        ((value + black) / (1.0 + black)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(change: impl FnOnce(&mut Adjustments)) -> Adjustments {
        let mut adjustments = Adjustments::default();
        change(&mut adjustments);
        adjustments
    }

    /// A colour with red, green and blue from 0 to 63.
    fn graded(adjustments: Adjustments, colour: [usize; 3]) -> [f32; 3] {
        grade(&Table::neutral(), &adjustments).entry(colour)
    }

    const MIDDLE: [usize; 3] = [32; 3];

    #[test]
    fn zero_changes_nothing() {
        let film = Table::new(|[red, green, blue]| [red * red, blue, green]);
        assert_eq!(grade(&film, &Adjustments::default()), film);
        // Not only because of the shortcut.
        for curve in curves(&Adjustments::default()) {
            for (value, curve) in curve.iter().enumerate() {
                assert_eq!((curve * 255.0).round() as usize, value);
            }
        }
    }

    #[test]
    fn every_control_does_what_it_says() {
        let grey = Table::neutral().entry(MIDDLE)[0];
        let light = |change: fn(&mut Adjustments), tone: usize| graded(one(change), [tone; 3])[0];
        assert!(light(|a| a.exposure = 50, 32) > grey + 30.0);
        assert!(light(|a| a.exposure = -50, 32) < grey - 30.0);
        let tone = |value: usize| Table::neutral().entry([value; 3])[0];
        for (change, dark, bright) in [
            (
                (|a| a.contrast = 60) as fn(&mut Adjustments),
                -5.0_f32,
                5.0_f32,
            ),
            (|a| a.contrast = -60, 5.0, -5.0),
            (|a| a.shadows = 100, 30.0, 0.0),
            (|a| a.shadows = -100, -20.0, 0.0),
            (|a| a.highlights = 100, 0.0, 20.0),
            (|a| a.highlights = -100, 0.0, -30.0),
        ] {
            for (value, wanted) in [(14, dark), (49, bright)] {
                let moved = light(change, value) - tone(value);
                let right = if wanted == 0.0 {
                    moved.abs() < 12.0
                } else {
                    moved * wanted.signum() >= wanted.abs()
                };
                assert!(right, "{:?}: {value} moved {moved}", one(change));
            }
        }
        assert!(light(|a| a.black_point = 100, 0) > 35.0);
        assert!(light(|a| a.black_point = -100, 8) < 1.0);

        let [red, _, blue] = graded(one(|a| a.temperature = 100), MIDDLE);
        assert!(red > grey && grey > blue);
        let [red, green, blue] = graded(one(|a| a.tint = 100), MIDDLE);
        assert!(red > green && blue > green);
        let [red, green, blue] = graded(one(|a| a.saturation = -100), [50, 20, 10]);
        assert!(red == green && green == blue);
        let [red, ..] = graded(one(|a| a.saturation = 50), [50, 20, 20]);
        assert!(red > tone(50));
    }

    #[test]
    fn the_light_changes_its_colour_and_not_its_brightness() {
        for change in [
            one(|a| a.temperature = 100),
            one(|a| a.temperature = -100),
            one(|a| a.tint = 100),
            one(|a| a.tint = -100),
        ] {
            let [before, ..] = grey(Table::neutral().entry(MIDDLE));
            let [after, ..] = grey(graded(change, MIDDLE));
            assert!((before - after).abs() < 6.0, "{change:?}: {before} {after}");
        }
    }

    /// Whatever the sliders say, a brighter tone never becomes darker than a
    /// darker one, and nothing is above white.
    #[test]
    fn tones_keep_their_order() {
        let steps = [-100, -40, 0, 60, 100];
        for exposure in steps {
            for contrast in steps {
                for highlights in steps {
                    for shadows in steps {
                        let adjustments = Adjustments {
                            exposure,
                            contrast,
                            highlights,
                            shadows,
                            black_point: shadows,
                            temperature: highlights,
                            ..Adjustments::default()
                        };
                        for curve in curves(&adjustments) {
                            assert!(curve.is_sorted_by(|a, b| *b > a - 1e-4), "{adjustments:?}");
                            assert!(curve[0] >= 0.0 && curve[255] <= 1.001, "{adjustments:?}");
                        }
                    }
                }
            }
        }
    }
}
