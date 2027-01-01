//! Drives the real window with simulated input, without showing anything.

// The helpers below are test code too, which clippy only recognises inside tests.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use flashback_ui::{
    AppWindow, CardRow, Date, Developing, DialogKind, Library, RollCard, Shell, Texts, Theme,
    Viewer, main_window,
};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{
    ComponentHandle, Image, LogicalPosition, ModelRc, PhysicalSize, PlatformError, Rgb8Pixel,
    SharedPixelBuffer, SharedString, VecModel,
};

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
fn an_iphone_is_told_what_to_do_there() {
    let window = open(390, 844);
    let theme = window.global::<Theme>();
    theme.set_mobile(true);
    let texts = window.global::<Texts>();
    let all = || {
        [
            texts.invoke_camera_network_missing(),
            texts.invoke_camera_unreachable(),
            texts.invoke_joining_camera(),
            texts.invoke_saved_to_gallery(2),
        ]
    };
    let android = all();
    theme.set_iphone(true);
    for (other, text) in android.iter().zip(all()) {
        assert_ne!(*other, text);
        assert!(!text.contains("Android"), "{text}");
    }
    assert!(all()[2].contains("FlashbackCam"), "the user must join it");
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

const RED: [u8; 3] = [200, 0, 0];
const GREEN: [u8; 3] = [0, 200, 0];
const BLUE: [u8; 3] = [0, 0, 200];

fn photo([red, green, blue]: [u8; 3]) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(400, 300);
    pixels
        .make_mut_slice()
        .fill(Rgb8Pixel::new(red, green, blue));
    Image::from_rgb8(pixels)
}

/// The colours in a line through the photo, 60 pixels from both edges, away
/// from the buttons.
fn seen(window: &AppWindow) -> [[u8; 3]; 2] {
    slint::platform::update_timers_and_animations();
    let picture = window.window().take_snapshot().unwrap();
    let line = 340 * picture.width() as usize;
    let at = |x: usize| {
        let pixel = picture.as_slice()[line + x];
        [pixel.r, pixel.g, pixel.b]
    };
    [at(20), at(379)]
}

fn finger(
    window: &AppWindow,
    event: fn(LogicalPosition, PointerEventButton) -> WindowEvent,
    x: f32,
) {
    slint::platform::update_timers_and_animations();
    let position = LogicalPosition::new(x, 340.0);
    window
        .window()
        .dispatch_event(event(position, PointerEventButton::Left));
}

#[test]
fn photos_follow_the_finger_and_glide() {
    let down = |position, button| WindowEvent::PointerPressed { position, button };
    let to = |position, _| WindowEvent::PointerMoved { position };
    let up = |position, button| WindowEvent::PointerReleased { position, button };
    let window = open(400, 700);
    let viewer = window.global::<Viewer>();
    viewer.set_index(1);
    viewer.set_has_previous(true);
    viewer.set_has_next(true);
    viewer.set_previous(photo(GREEN));
    viewer.set_picture(photo(RED));
    viewer.set_next(photo(BLUE));
    let steps = Rc::new(Cell::new(0));
    viewer.on_step({
        let (steps, window) = (steps.clone(), window.as_weak());
        move |by| {
            steps.set(steps.get() + by);
            let window = window.unwrap();
            let viewer = window.global::<Viewer>();
            viewer.set_index(viewer.get_index() + by);
            viewer.set_previous(photo(RED));
            viewer.set_picture(photo(BLUE));
            viewer.set_next(Image::default());
        }
    });
    viewer.set_open(true);
    assert_eq!(seen(&window), [RED, RED]);

    // A little way and a rest: nothing happens.
    finger(&window, down, 300.0);
    finger(&window, to, 200.0);
    assert_eq!(seen(&window), [RED, BLUE], "the next photo comes along");
    thread::sleep(Duration::from_millis(120));
    finger(&window, up, 200.0);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(seen(&window), [RED, BLUE], "it does not jump back");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(seen(&window), [RED, RED]);
    assert_eq!(steps.get(), 0);

    // The same without a rest. Drawing in between could be one.
    finger(&window, down, 300.0);
    finger(&window, to, 200.0);
    finger(&window, up, 200.0);
    assert_eq!(steps.get(), 1);
    assert_eq!(seen(&window), [RED, BLUE], "it does not jump forward");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(seen(&window), [BLUE, BLUE]);
    assert!(!window.window().has_active_animations(), "nothing goes on");
}

#[test]
fn keys_scroll_a_list_without_a_jump() {
    let window = open(411, 891);
    let library = window.global::<Library>();
    let row = || CardRow {
        cards: ModelRc::new(VecModel::from(vec![RollCard::default()])),
        end: false,
    };
    let rows: Vec<_> = (0..30).map(|_| row()).collect();
    library.set_lab(ModelRc::new(VecModel::from(rows)));
    library.set_lab_count(30);
    window.set_current_section(1);
    let place = || {
        seen(&window);
        library.get_lab_position()
    };
    place();
    // To a button in the list.
    for _ in 0..12 {
        press(&window, Key::Tab);
        press(&window, Key::Home);
        press(&window, Key::DownArrow);
        thread::sleep(Duration::from_millis(250));
        if place() < 0.0 {
            break;
        }
    }
    assert_eq!(place(), -80.0);
    // Drawing in between could take longer than the whole way.
    let look = || {
        slint::platform::update_timers_and_animations();
        library.get_lab_position()
    };
    look();
    press(&window, Key::DownArrow);
    press(&window, Key::DownArrow);
    look();
    thread::sleep(Duration::from_millis(50));
    let on_the_way = look();
    assert!(on_the_way < -80.0 && on_the_way > -240.0, "{on_the_way}");
    thread::sleep(Duration::from_millis(250));
    assert_eq!(place(), -240.0, "both keys count");
}
