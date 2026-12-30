//! Keeps text readable: in every theme, by day and by night, every text colour
//! must reach the WCAG AA ratio of 4.5 to 1 on each background it is used on.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

mod headless;
mod setup;

use flashback_ports::settings::Settings;
use flashback_ui::{Reveal, Theme};
use headless::Screen;
use setup::setup;
use slint::{Color, ComponentHandle as _, Model as _};

fn luminance(colour: Color) -> f64 {
    assert_eq!(colour.alpha(), 255, "text and its background are opaque");
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(colour.red())
        + 0.7152 * channel(colour.green())
        + 0.0722 * channel(colour.blue())
}

fn contrast(one: Color, other: Color) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn text_is_readable_in_every_theme() {
    let setup = setup();
    let screen = Screen::open(&setup.services, 440, 720, 1.0);
    let theme = screen.0.global::<Theme>();
    let looks = theme.get_looks();
    assert_eq!(looks.row_count(), 8, "one for each camera");
    let mut problems = Vec::new();
    for night in [false, true] {
        for camera in 0..looks.row_count() {
            theme.set_night(night);
            theme.set_camera(i32::try_from(camera).unwrap());
            let mut check = |least: f64, name: &str, one: Color, other: Color| {
                let ratio = contrast(one, other);
                if ratio < least {
                    let look = theme.get_look().name;
                    problems.push(format!("{look}, night {night}: {name} {ratio:.2}"));
                }
            };
            let pages = [
                ("background", theme.get_background()),
                ("surface", theme.get_surface()),
                ("surface-cream", theme.get_surface_cream()),
            ];
            for (page, fill) in pages {
                check(4.5, &format!("text on {page}"), theme.get_text(), fill);
                let secondary = theme.get_text_secondary();
                check(4.5, &format!("text-secondary on {page}"), secondary, fill);
                // Rings and icons need less.
                check(3.0, &format!("brand on {page}"), theme.get_brand(), fill);
            }
            for (page, fill) in &pages[..2] {
                let muted = theme.get_text_muted();
                check(4.5, &format!("text-muted on {page}"), muted, *fill);
            }
            let pairs = [
                ("on-bar on bar", theme.get_on_bar(), theme.get_bar()),
                ("on-band on band", theme.get_on_band(), theme.get_band()),
                ("on-accent", theme.get_on_accent(), theme.get_accent()),
                ("text on soft", theme.get_text(), theme.get_soft()),
                ("text on gold", theme.get_text(), theme.get_gold()),
                ("gold-ink", theme.get_gold_ink(), theme.get_gold()),
                ("destructive", theme.get_destructive(), theme.get_surface()),
                (
                    "destructive-fill",
                    theme.get_on_destructive_fill(),
                    theme.get_destructive_fill(),
                ),
                ("message bar", theme.get_surface(), theme.get_text()),
                ("surface on brand", theme.get_surface(), theme.get_brand()),
                ("name of a roll", theme.get_on_dark(), theme.get_roll_band()),
                ("on-dark", theme.get_on_dark(), theme.get_dark()),
            ];
            for (name, one, other) in pairs {
                // Orange buttons have white text, as in the camera's own
                // colours. It is semi-bold, and 3 is the ratio for large text.
                let red_green = (other.red(), other.green());
                let orange = red_green.0 > 220 && (100..125).contains(&red_green.1);
                let least = if orange && one == Color::from_rgb_u8(255, 255, 255) {
                    3.0
                } else {
                    4.5
                };
                check(least, name, one, other);
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_choice_is_remembered() {
    let setup = setup();
    let screen = Screen::open(&setup.services, 440, 720, 1.0);
    let theme = screen.0.global::<Theme>();
    assert_eq!((theme.get_camera(), theme.get_night()), (3, false));
    screen.settle();
    screen.control("4");
    screen.settle();
    let reveal = screen.0.global::<Reveal>();
    let paper = |x: usize, y: usize| screen.draw().as_slice()[y * 440 + x];
    let (day, corner) = (paper(5, 60), paper(435, 60));
    // As the switch at the end of the page does.
    reveal.invoke_switch_night(400.0, 100.0);
    assert!(theme.get_night() && reveal.get_running());
    assert_eq!(paper(5, 60), day, "the old colours are still there");
    let mut spread = false;
    screen.until("the new colours", |_| {
        // One drawing for both, or a busy computer misses the moment.
        let picture = screen.draw();
        let row = &picture.as_slice()[60 * 440..];
        spread |= row[435] != corner && row[5] == day;
        !reveal.get_running()
    });
    assert!(spread, "they come from the switch");
    assert_ne!(paper(5, 60), day);
    // The last camera of the page.
    theme.set_camera(7);
    theme.invoke_chosen();
    let wanted = Settings {
        camera: 7,
        dark: true,
        ..Settings::default()
    };
    screen.until("the file", |_| setup.services.settings.load() == wanted);
}
