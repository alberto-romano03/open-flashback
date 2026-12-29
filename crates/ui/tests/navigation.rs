//! Drives the real window with simulated input, without showing anything.

// The helpers below are test code too, which clippy only recognises inside tests.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use flashback_ui::{AppWindow, Date, Developing, DialogKind, Shell, Texts, Theme, main_window};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError, SharedString};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn open(width: u32, height: u32) -> AppWindow {
    let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(adapter))).unwrap();
    let window = main_window().unwrap();
    // The language of this computer must not matter. Fails without translations.
    let _ = slint::select_bundled_translation("");
    window.show().unwrap();
    window.window().set_size(PhysicalSize::new(width, height));
    window
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    window
}

fn press(window: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn click(window: &AppWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    window
        .window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
}

#[test]
fn back_on_a_phone_goes_to_the_first_page() {
    let window = open(411, 891);
    window.set_current_section(3);
    press(&window, Key::Back);
    assert_eq!(window.get_current_section(), 3, "only phones have this key");
    window.global::<Theme>().set_mobile(true);
    let shell = window.global::<Shell>();
    shell.set_dialog(DialogKind::About);
    press(&window, Key::Back);
    assert_eq!(shell.get_dialog(), DialogKind::None, "covers the section");
    assert_eq!(window.get_current_section(), 3);
    let left = Rc::new(Cell::new(0));
    window.on_left({
        let left = left.clone();
        move || left.set(left.get() + 1)
    });
    press(&window, Key::Back);
    assert_eq!((window.get_current_section(), left.get()), (0, 0));
    press(&window, Key::Back);
    assert_eq!(left.get(), 1);
    let texts = window.global::<Texts>();
    assert!(!texts.invoke_recycled().contains("Recycle Bin"));
}

#[test]
fn control_and_a_digit_switch_section() {
    let window = open(1280, 720);
    for (digit, section) in [("3", 2), ("1", 0), ("4", 3), ("2", 1)] {
        let control = SharedString::from(Key::Control);
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: control.clone(),
        });
        press(&window, digit);
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: control });
        assert_eq!(window.get_current_section(), section, "Ctrl+{digit}");
    }
    press(&window, "3");
    assert_eq!(
        window.get_current_section(),
        1,
        "a digit alone does nothing"
    );
}

#[test]
fn tab_and_enter_reach_every_section() {
    let window = open(440, 720);
    for section in 0..4 {
        press(&window, Key::Tab);
        press(&window, Key::Return);
        assert_eq!(window.get_current_section(), section);
    }
}

#[test]
fn clicking_the_bottom_bar_works_in_a_narrow_window() {
    let window = open(440, 720);
    for section in [3_u8, 1, 2, 0] {
        // Four equal items across the 408 px pill, which starts at x = 16.
        click(&window, 16.0 + 102.0 * (f32::from(section) + 0.5), 675.0);
        assert_eq!(window.get_current_section(), i32::from(section));
    }
}

#[test]
fn clicking_the_top_bar_works_in_a_wide_window() {
    let window = open(1280, 720);
    for section in [2_u8, 0, 3, 1] {
        // Four equal items across the 560 px pill, centred under the title bar.
        click(&window, 360.0 + 140.0 * (f32::from(section) + 0.5), 84.0);
        assert_eq!(window.get_current_section(), i32::from(section));
    }
}

#[test]
fn double_clicking_the_title_bar_toggles_maximize() {
    let window = open(1280, 720);
    let toggles = Rc::new(Cell::new(0));
    window.on_toggle_maximize({
        let toggles = toggles.clone();
        move || toggles.set(toggles.get() + 1)
    });
    click(&window, 700.0, 24.0);
    assert_eq!(toggles.get(), 0, "one click does nothing");
    click(&window, 700.0, 24.0);
    assert_eq!(toggles.get(), 1);
}

#[test]
fn the_sunburst_turns_and_rests() {
    let window = open(440, 720);
    let after_a_moment = || {
        std::thread::sleep(Duration::from_millis(60));
        slint::platform::update_timers_and_animations();
        window.window().take_snapshot().unwrap()
    };
    after_a_moment();
    // The settings have nothing else that moves.
    window.set_current_section(3);
    after_a_moment();
    // It starts slowly, and looks the same after every twelfth of a turn.
    let turns = || {
        let start = after_a_moment();
        (0..8).any(|_| after_a_moment().as_bytes() != start.as_bytes())
    };
    assert!(turns(), "another section makes it turn once");
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!turns(), "idle means no redraw");
    window.global::<Developing>().set_running(true);
    assert!(turns(), "busy means turning");
}

#[test]
fn texts_with_numbers() {
    let window = open(440, 720);
    let texts = window.global::<Texts>();
    assert_eq!(
        texts.invoke_summary(1, 0, 0, 0, 0, false),
        "1 file downloaded."
    );
    assert_eq!(
        texts.invoke_summary(4, 2, 5, 0, 1, false),
        "4 files downloaded. 2 files already here. 5 files deleted from the camera. \
         1 file could not be deleted from the camera."
    );
    assert_eq!(
        texts.invoke_summary(4, 0, 0, 2, 0, true),
        "4 files downloaded. 2 files failed and stayed on the camera. Transfer again to retry. \
         Nothing was deleted from the camera."
    );
    let date = Date {
        weekday: 3,
        day: "02".into(),
        month: 12,
        year: "2026".into(),
    };
    assert_eq!(texts.invoke_date(date), "Wed Dec 02 2026");
    assert_eq!(
        texts.invoke_roll_details(1, false, "".into()),
        "1 DNG · Unknown film"
    );
}
