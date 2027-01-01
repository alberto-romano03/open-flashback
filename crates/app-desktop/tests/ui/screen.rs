//! Uses the complete app like a person does: with the mouse and the keyboard.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use flashback_adapters::fake::{FakeFilters, FakeTokens};
use flashback_adapters::filters_fs::FsFilters;
use flashback_core::library::start_waiting;
use flashback_platform_windows::clock::SystemClock;
use flashback_ports::camera::BluetoothError;
use flashback_ports::clock::Clock as _;
use flashback_ports::filters::FilterStore as _;
use flashback_ports::library::{RollFolder, RollStore as _};
use flashback_ports::settings::Settings;
use flashback_ui::{
    Camera, CameraSearch, Developing, DialogKind, Editor, Exporting, FilterForm, Library, Owner,
    Picker, Preferences, Roll, SelfTimer, SelfTimerCamera, SelfTimerPhase, Shell, TileState,
    Unload, UnloadStep, Viewer, Wanted,
};
use slint::platform::Key;
use slint::{ComponentHandle as _, Model as _};

use crate::headless::Screen;
use crate::setup::{Setup, jpg_file, raw_file, setup};

const LAB: &str = "2";
const GALLERY: &str = "3";

fn open(setup: &Setup) -> Screen {
    let screen = Screen::open(&setup.services, 440, 720, 1.0);
    screen.until("the library", |app| !app.global::<Library>().get_loading());
    screen
}

/// Marks a roll as developed without developing it.
fn developed(setup: &Setup, day: u8, photos: usize) -> flashback_ports::library::RollId {
    let id = setup.add_roll(day, photos);
    let mut roll = setup.roll(&id);
    roll.developed = true;
    setup.store.save(&id, &roll).unwrap();
    id
}

fn message(screen: &Screen) -> String {
    screen.0.global::<Shell>().get_message().into()
}

fn dialog(screen: &Screen) -> DialogKind {
    screen.0.global::<Shell>().get_dialog()
}

/// Title of the viewer and the number of the photo.
fn photo(screen: &Screen) -> String {
    let viewer = screen.0.global::<Viewer>();
    format!("{}, {}", viewer.get_title(), viewer.get_details())
}

/// Opens the only roll of the gallery with a click on its card.
fn open_roll(screen: &Screen) {
    screen.control(GALLERY);
    screen.settle();
    screen.click(200.0, 165.0);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    screen.settle();
}

#[test]
fn develop_a_roll_and_look_at_it() {
    let setup = setup();
    let id = setup.add_roll(1, 7);
    let screen = open(&setup);
    screen.control(LAB);
    screen.settle();
    // The Develop button of the first card.
    screen.click(343.0, 353.0);
    screen.until("the gallery", |app| app.get_current_section() == 2);
    assert!(setup.roll(&id).developed);
    let developing = screen.0.global::<Developing>();
    assert!(!developing.get_running() && !screen.0.get_busy());
    assert!(developing.get_ending(), "the animation has an end");
    screen.press(Key::Escape);
    assert!(!developing.get_ending(), "nobody has to wait for it");

    open_roll(&screen);
    let roll = screen.0.global::<Roll>();
    assert_eq!((roll.get_count(), roll.get_columns()), (7, 3));
    let first = roll
        .get_rows()
        .row_data(0)
        .unwrap()
        .tiles
        .row_data(0)
        .unwrap();
    assert!(first.state == TileState::Ready);

    // A press leaves no mark on the photo, the keys do.
    screen.settle();
    let unmarked = screen.draw();
    screen.click(60.0, 160.0);
    assert!(screen.0.global::<Viewer>().get_open());
    screen.press(Key::Escape);
    screen.settle();
    assert_eq!(screen.draw().as_bytes(), unmarked.as_bytes());
    screen.press(Key::Home);
    screen.settle();
    assert_ne!(screen.draw().as_bytes(), unmarked.as_bytes());

    // Arrow keys choose a photo and Enter opens it.
    screen.press(Key::DownArrow);
    screen.press(Key::RightArrow);
    screen.press(Key::Return);
    let viewer = screen.0.global::<Viewer>();
    assert_eq!(photo(&screen), "#roll-123456789, 5 / 7");
    screen.press(Key::RightArrow);
    screen.press(Key::RightArrow);
    screen.press(Key::RightArrow);
    assert_eq!(photo(&screen), "#roll-123456789, 7 / 7");
    screen.drag((150.0, 400.0), (300.0, 400.0));
    assert_eq!(
        photo(&screen),
        "#roll-123456789, 6 / 7",
        "swiping goes back"
    );

    screen.press(Key::Escape);
    assert!(!viewer.get_open() && roll.get_open());
    screen.press(Key::Return);
    assert_eq!(
        photo(&screen),
        "#roll-123456789, 5 / 7",
        "the keys work again"
    );
    screen.press(Key::Escape);
    screen.press(Key::Escape);
    assert!(!roll.get_open());
    screen.control("1");
    assert_eq!(screen.0.get_current_section(), 0);
}

#[test]
fn zooming_shows_the_part_that_is_visible() {
    let setup = setup();
    developed(&setup, 1, 2);
    let screen = open(&setup);
    open_roll(&screen);
    screen.click(80.0, 150.0);
    let viewer = screen.0.global::<Viewer>();
    screen.until("the photo", |app| {
        app.global::<Viewer>().get_state() == TileState::Ready
    });
    // The photo fills the width of the window.
    assert_eq!(viewer.get_picture().size().width, 440);

    let sharp = |app: &flashback_ui::AppWindow| app.global::<Viewer>().get_has_detail();
    // The wheel zooms at the pointer: the left edge stays in view.
    for _ in 0..4 {
        screen.scroll(0.0, 412.0, 60.0);
    }
    screen.until("the sharp part", sharp);
    screen.settle();
    assert!(viewer.get_detail_left() < 0.01);
    assert!((viewer.get_detail_width() - 1.0 / 1.2_f32.powi(4)).abs() < 0.01);
    assert_eq!(viewer.get_detail().size().width, 440);

    screen.drag((400.0, 550.0), (100.0, 550.0));
    screen.settle();
    assert!(viewer.get_detail_left() > 0.2, "dragging moves the photo");
    assert_eq!(photo(&screen), "#roll-123456789, 1 / 2");

    screen.press("0");
    assert!(!sharp(&screen.0));
    screen.press(Key::RightArrow);
    assert_eq!(photo(&screen), "#roll-123456789, 2 / 2");
}

#[test]
fn the_film_picker_tells_which_filters_are_missing() {
    let mut setup = setup();
    let id = developed(&setup, 1, 1);
    let folder = setup.folder.path().join("filters");
    std::fs::create_dir(&folder).unwrap();
    let beta = FakeFilters.find("beta").unwrap().unwrap();
    std::fs::write(folder.join("beta.png"), beta).unwrap();
    setup.services.filters = Arc::new(FsFilters::new(folder));
    let screen = open(&setup);
    open_roll(&screen);
    screen.click(120.0, 682.0);
    let picker = screen.0.global::<Picker>();
    let states = || {
        let first = picker.get_films().row_data(0).unwrap();
        first
            .samples
            .iter()
            .map(|tile| tile.state)
            .collect::<Vec<_>>()
    };
    screen.until("all films", |_| {
        states().iter().all(|state| *state != TileState::Loading)
    });
    let (gone, there) = (TileState::Missing, TileState::Ready);
    assert_eq!(states(), [gone, gone, there, there, gone, gone, there]);
    assert!(picker.get_films().row_data(6).unwrap().built_in);
    screen.draw();
    assert_eq!(picker.get_current(), 4);
    screen.press(Key::Return);
    assert!(picker.get_open(), "Gold cannot be chosen");
    screen.press(Key::LeftArrow);
    screen.press(Key::Return);
    assert!(!picker.get_open());
    screen.until("the result", |app| {
        app.global::<Shell>().get_message() != ""
    });
    let roll = setup.roll(&id);
    assert_eq!(roll.developed_film.as_deref(), Some("#flashbackmono"));
}

#[test]
fn develop_again_with_another_film() {
    let setup = setup();
    let id = developed(&setup, 1, 3);
    let screen = open(&setup);
    open_roll(&screen);
    // The button for another film, in the bar above the photos.
    screen.click(120.0, 682.0);
    let picker = screen.0.global::<Picker>();
    assert!(picker.get_open());
    assert_eq!(
        picker.get_current(),
        4,
        "it starts with the roll's film, Gold"
    );
    for _ in 0..4 {
        screen.press(Key::RightArrow);
    }
    assert_eq!(picker.get_current(), 6, "there is no film after the last");
    for _ in 0..3 {
        screen.press(Key::LeftArrow);
    }
    screen.press(Key::Return);
    screen.until("the result", |app| {
        app.global::<Shell>().get_message() != ""
    });
    assert_eq!(message(&screen), "Developed with Mono");
    assert_eq!(
        setup.roll(&id).developed_film.as_deref(),
        Some("#flashbackmono")
    );
    assert!(screen.0.global::<Roll>().get_open());
    screen.until("the new photos", |app| {
        let row = app.global::<Roll>().get_rows().row_data(0);
        let tile = row.and_then(|row| row.tiles.row_data(0));
        tile.is_some_and(|tile| tile.state == TileState::Ready)
    });
}

#[test]
fn cancel_developing_with_the_keyboard() {
    let setup = setup();
    let id = setup.add_roll(1, 80);
    let screen = open(&setup);
    screen.control(LAB);
    screen.settle();
    screen.click(343.0, 353.0);
    screen.until("progress", |app| app.global::<Developing>().get_done() > 0);
    assert!(screen.0.get_busy());
    screen.press(Key::Return);
    screen.until("the end", |app| !app.global::<Developing>().get_running());
    assert_eq!(
        message(&screen),
        "Developing cancelled. Nothing was changed."
    );
    assert!(!setup.roll(&id).developed);
    screen.control(GALLERY);
    assert_eq!(screen.0.get_current_section(), 2, "the keys work again");
}

#[test]
fn rename_a_roll() {
    let setup = setup();
    let id = developed(&setup, 1, 1);
    let screen = open(&setup);
    screen.control(GALLERY);
    screen.settle();
    // The pencil.
    screen.click(382.0, 165.0);
    assert!(dialog(&screen) == DialogKind::RenameRoll);
    screen.write("Beach 1");
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);
    screen.until("the new name", |app| {
        let row = app.global::<Library>().get_gallery().row_data(0).unwrap();
        row.cards
            .row_data(0)
            .is_some_and(|card| card.title == "Beach 1")
    });
    assert_eq!(setup.roll(&id).name.as_deref(), Some("Beach 1"));

    // The old name is selected, so typing replaces it. Escape keeps it.
    screen.click(382.0, 165.0);
    screen.write("x");
    screen.press(Key::Escape);
    assert!(dialog(&screen) == DialogKind::None);
    screen.click(382.0, 165.0);
    screen.press(Key::Backspace);
    screen.press(Key::Return);
    screen.until("the serial number", |app| {
        let row = app.global::<Library>().get_gallery().row_data(0).unwrap();
        row.cards
            .row_data(0)
            .is_some_and(|card| card.title == "#roll-123456789")
    });
    assert_eq!(setup.roll(&id).name, None);
}

#[test]
fn discarding_asks_first() {
    let setup = setup();
    let id = setup.add_roll(1, 2);
    let screen = open(&setup);
    screen.control(LAB);
    screen.settle();
    let discard = || screen.click(150.0, 353.0);
    discard();
    assert!(dialog(&screen) == DialogKind::DiscardRoll);
    // Cancel has the focus.
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);
    screen.settle();
    assert!(setup.store.roll_dir(&id).exists());

    discard();
    screen.press(Key::Tab);
    screen.press(Key::Return);
    screen.until("the empty lab", |app| {
        app.global::<Library>().get_lab_count() == 0
    });
    assert!(!setup.store.roll_dir(&id).exists());
    assert_eq!(message(&screen), "Moved to the Recycle Bin");
}

#[test]
fn export_a_roll_with_the_keyboard() {
    let setup = setup();
    developed(&setup, 1, 2);
    let chosen = setup.folder.path().join("exports");
    std::fs::create_dir(&chosen).unwrap();
    let screen = open(&setup);
    screen.control(GALLERY);
    screen.settle();
    screen.click(349.0, 358.0);
    assert!(dialog(&screen) == DialogKind::ExportRoll);
    // The switch has the focus; then Cancel and "Choose folder" follow.
    screen.press(" ");
    screen.press(Key::Tab);
    screen.press(Key::Tab);
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);
    screen.until("the result", |app| {
        app.global::<Shell>().get_message() != "" && !app.global::<Exporting>().get_running()
    });
    let text = message(&screen);
    assert!(
        text.starts_with("Exported 2 photos and their negatives (.zip) to"),
        "{text}"
    );
    let folder = chosen.join("SN123456789");
    assert!(folder.join("SN123456789_originals.zip").exists());
    assert!(!screen.0.get_busy());
}

#[test]
fn save_an_open_roll_to_the_gallery_of_a_phone() {
    let setup = setup();
    let id = developed(&setup, 1, 2);
    let screen = open(&setup);
    open_roll(&screen);
    screen.0.global::<Roll>().invoke_save_to_gallery();
    screen.until("the result", |app| {
        app.global::<Shell>().get_message() != "" && !app.global::<Exporting>().get_running()
    });
    assert_eq!(
        message(&screen),
        "2 photos are in your phone's gallery, in the album OpenFlashback"
    );
    let gallery = setup.folder.path().join("gallery");
    assert!(gallery.join(format!("{id}-2.jpg")).exists());
}

#[test]
fn pick_and_share_photos() {
    let setup = setup();
    let id = developed(&setup, 1, 5);
    std::fs::remove_file(setup.jpg(&id, 4)).unwrap();
    let screen = open(&setup);
    open_roll(&screen);
    let roll = screen.0.global::<Roll>();
    let shared = || setup.share_sheet.shared.lock().unwrap().take();
    let names = |files: Vec<std::path::PathBuf>| -> Vec<String> {
        let name = |file: &std::path::PathBuf| file.file_name().unwrap().to_owned();
        let names = files.iter().map(|file| name(file).into_string().unwrap());
        names.collect()
    };

    // Everything is chosen at first, except for the photo without a file. A
    // second click right after the first one does nothing.
    screen.click(340.0, 682.0);
    screen.click(400.0, 682.0);
    assert!(roll.get_sharing() && !roll.get_zip());
    screen.press(Key::Escape);
    screen.settle();
    screen.click(340.0, 682.0);
    screen.settle();
    assert!(roll.get_sharing());
    assert_eq!((roll.get_picked_count(), roll.get_shareable()), (4, 4));
    // A click on a photo leaves it out instead of opening it.
    screen.click(80.0, 180.0);
    assert_eq!(roll.get_picked_count(), 3);
    assert!(!screen.0.global::<Viewer>().get_open());
    // So does the keyboard. The photo that is missing cannot be chosen.
    screen.press(Key::RightArrow);
    screen.press(" ");
    assert_eq!(roll.get_picked_count(), 2);
    screen.press(Key::RightArrow);
    screen.press(Key::RightArrow);
    screen.press(" ");
    assert_eq!(roll.get_picked_count(), 2);
    screen.click(200.0, 682.0);
    screen.until("the share window", |app| {
        !app.global::<Roll>().get_sharing()
    });
    screen.settle();
    let (title, files) = shared().unwrap();
    assert_eq!(title, "#roll-123456789");
    assert_eq!(names(files), ["3.JPG", "5.JPG"]);

    // "Select none", then one photo as a zip file.
    screen.click(340.0, 682.0);
    screen.settle();
    screen.click(360.0, 82.0);
    assert_eq!(roll.get_picked_count(), 0);
    screen.click(200.0, 682.0);
    assert!(roll.get_sharing() && shared().is_none(), "nothing to share");
    screen.click(80.0, 180.0);
    screen.click(385.0, 682.0);
    assert!(roll.get_zip());
    screen.click(200.0, 682.0);
    screen.until("the zip file", |app| !app.global::<Roll>().get_sharing());
    screen.settle();
    let (_, files) = shared().unwrap();
    assert!(files[0].is_file());
    assert_eq!(names(files), ["SN123456789.zip"]);
    assert!(!screen.0.get_busy());

    // Escape leaves the choice first, then the roll.
    screen.click(340.0, 682.0);
    screen.settle();
    screen.press(Key::Escape);
    assert!(!roll.get_sharing() && roll.get_open());
    screen.press(Key::Escape);
    assert!(!roll.get_open());
}

#[test]
fn lists_stay_where_they_were() {
    let setup = setup();
    for day in 1..=8 {
        developed(&setup, day, 1);
    }
    let screen = open(&setup);
    screen.control(GALLERY);
    screen.settle();
    screen.scroll(200.0, 400.0, -500.0);
    screen.settle();
    let position = || screen.0.global::<Library>().get_gallery_position();
    let left = position();
    assert!(left < -400.0, "{left}");
    screen.control(LAB);
    screen.settle();
    screen.control(GALLERY);
    screen.settle();
    assert_eq!(position(), left);
}

#[test]
fn the_splash_blocks_clicks_and_goes_away() {
    let setup = setup();
    let screen = open(&setup);
    screen.0.set_splash(true);
    // The sun is in the middle, where the page is empty.
    let sun = |screen: &Screen| {
        let picture = screen.draw();
        let middle = &picture.as_slice()[440 * 260..440 * 460];
        let is_sun = |pixel: &&slint::Rgba8Pixel| (pixel.r, pixel.g, pixel.b) == (0xf5, 0xb8, 0x45);
        middle.iter().filter(is_sun).count()
    };
    screen.until("the sun", |app| {
        if !app.get_splash() {
            // A busy computer missed it. Show it again.
            app.set_splash(true);
        }
        sun(&screen) > 3000
    });
    // Gallery in the navigation bar.
    screen.click(265.0, 675.0);
    assert_eq!(screen.0.get_current_section(), 0);
    screen.until("the app", |app| !app.get_splash());
    screen.click(265.0, 675.0);
    assert_eq!(screen.0.get_current_section(), 2);
}

#[test]
fn the_chip_glides_to_the_section_that_is_clicked() {
    let setup = setup();
    let screen = open(&setup);
    // Where the orange begins, in a line above the icons.
    let chip = || {
        let picture = screen.draw();
        let line = &picture.as_slice()[440 * 650..440 * 651];
        let is_orange = |pixel: &slint::Rgba8Pixel| pixel.r > 200 && pixel.g < 150;
        line.iter().position(is_orange).unwrap()
    };
    // Settings, and Camera again if a busy computer missed what is between.
    let (first, last) = (chip(), chip() + 300);
    screen.click(367.0, 675.0);
    screen.until("the chip between two sections", |app| {
        let place = chip();
        assert!((first..=last).contains(&place), "{place}");
        if place == last {
            app.set_current_section(0);
        } else if place == first {
            app.set_current_section(3);
        }
        place > first + 5 && place < last - 5
    });
    screen.0.set_current_section(3);
    screen.until("the end of the way", |_| chip() == last);
}

#[test]
fn only_the_dialog_reacts_to_keys_and_clicks() {
    let setup = setup();
    developed(&setup, 1, 1);
    let screen = open(&setup);
    screen.control(GALLERY);
    screen.settle();
    screen.click(382.0, 165.0);
    for _ in 0..6 {
        screen.press(Key::Tab);
    }
    screen.control("1");
    screen.click(67.0, 675.0);
    screen.click(200.0, 165.0);
    assert!(dialog(&screen) == DialogKind::RenameRoll);
    assert_eq!(screen.0.get_current_section(), 2);
    assert!(!screen.0.global::<Roll>().get_open());
}

#[test]
fn photos_without_a_file_cannot_be_opened() {
    let setup = setup();
    let id = developed(&setup, 1, 3);
    for number in [1, 2] {
        std::fs::remove_file(setup.jpg(&id, number)).unwrap();
    }
    let screen = open(&setup);
    open_roll(&screen);
    let tiles = screen
        .0
        .global::<Roll>()
        .get_rows()
        .row_data(0)
        .unwrap()
        .tiles;
    assert!(tiles.row_data(0).unwrap().state == TileState::Missing);
    screen.press(Key::Return);
    screen.click(80.0, 150.0);
    let viewer = screen.0.global::<Viewer>();
    assert!(!viewer.get_open());
    screen.click(350.0, 150.0);
    assert_eq!(photo(&screen), "#roll-123456789, 1 / 1");
}

#[test]
fn only_visible_photos_are_loaded() {
    let setup = setup();
    let id = developed(&setup, 1, 120);
    let screen = open(&setup);
    open_roll(&screen);
    let thumbnails = || {
        std::fs::read_dir(setup.folder.path().join("cache"))
            .unwrap()
            .count()
    };
    // Rows of 126 + 10 px in 616 px, three photos each, and a few spare rows.
    screen.until("the visible photos", |_| thumbnails() >= 15);
    screen.settle();
    assert!((15..=30).contains(&thumbnails()), "{}", thumbnails());
    screen.press(Key::End);
    // The list glides there, and a fast computer sees more photos go by. Without
    // drawing, none does.
    thread::sleep(Duration::from_millis(400));
    let last = setup
        .store
        .file_path(&id, RollFolder::Jpg, "120.JPG")
        .unwrap();
    screen.until("the last photo", |_| {
        setup.services.thumbnails.load(&last).is_some()
    });
    screen.settle();
    assert!(thumbnails() < 60, "the photos in between were skipped");
    screen.press(Key::Return);
    assert_eq!(photo(&screen), "#roll-123456789, 120 / 120");
}

#[test]
fn an_unreadable_library_can_be_tried_again() {
    let setup = setup();
    let rolls = setup.folder.path().join("rolls");
    std::fs::write(&rolls, "a file, not a folder").unwrap();
    let screen = open(&setup);
    assert!(!screen.0.global::<Library>().get_error().is_empty());
    std::fs::remove_file(&rolls).unwrap();
    developed(&setup, 1, 1);
    screen.press(Key::F5);
    screen.until("the roll", |app| {
        app.global::<Library>().get_gallery_count() == 1
    });
    assert!(screen.0.global::<Library>().get_error().is_empty());
}

fn step(screen: &Screen) -> UnloadStep {
    screen.0.global::<Unload>().get_step()
}

/// From the first start to photos in the Lab, with the keyboard only.
#[test]
fn own_a_camera_and_unload_with_the_keyboard() {
    let setup = setup();
    setup.camera.change(|camera| {
        camera.raw = vec![raw_file(1), raw_file(2)];
        camera.jpg = vec![jpg_file(1), jpg_file(2)];
        // Somebody else loaded the roll.
        camera.owner = Some([7; 16]);
        camera.wifi_password = Some("home password".to_owned());
    });
    let screen = open(&setup);
    let camera = screen.0.global::<Camera>();
    screen.until("the camera", |_| camera.get_cameras().row_count() == 1);

    camera.invoke_unload(0);
    screen.settle();
    // The recommended way has the focus.
    screen.press(Key::Return);
    screen.settle();
    assert!(step(&screen) == UnloadStep::Form);
    let unload = screen.0.global::<Unload>();
    unload.set_wanted(Wanted::Both);
    unload.set_delete_after(false);
    screen.write("Home");
    screen.press(Key::Return);
    screen.press(Key::Return);
    assert_eq!(
        unload.get_mistake(),
        "Wi-Fi name and password are required."
    );
    screen.write("bad password");
    screen.press(Key::Return);

    // The camera does not know the key. "Cancel" has the focus.
    let refused = || {
        screen.until("the refusal", |_| dialog(&screen) == DialogKind::NotOwner);
        assert!(step(&screen) == UnloadStep::Failed);
        screen.settle();
    };
    refused();
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);
    assert!(unload.get_open() && step(&screen) == UnloadStep::Failed);
    screen.settle();
    // "Try again", and the form is still filled in.
    screen.press(Key::Return);
    screen.settle();
    unload.invoke_start();
    refused();
    // Not reset yet, so it tries and asks again.
    setup.camera.take_log();
    screen.press(Key::Tab);
    screen.press(Key::Return);
    let mut log = Vec::new();
    screen.until("another try", |_| {
        log.extend(setup.camera.take_log());
        log.iter().any(|line| line == "write fb00")
    });
    refused();
    setup.camera.change(|camera| camera.owner = None);
    screen.press(Key::Tab);
    screen.press(Key::Return);
    screen.until("the failure", |screen| {
        screen.global::<Unload>().get_step() == UnloadStep::Failed
    });
    assert!(unload.get_message().contains("password is wrong"));

    // "Try again" keeps what was typed.
    screen.settle();
    screen.press(Key::Return);
    screen.settle();
    assert_eq!(unload.get_network(), "Home");
    screen.press(Key::Tab);
    screen.control("a");
    screen.write("home password");
    screen.press(Key::Return);
    screen.until("the photos", |screen| {
        screen.global::<Unload>().get_step() == UnloadStep::Done
    });
    assert_eq!(unload.get_message(), "4 files downloaded.");
    assert_eq!((unload.get_files_done(), unload.get_files_total()), (4, 4));
    screen.settle();
    screen.press(Key::Return);
    assert!(!unload.get_open() && unload.get_password().is_empty());
    assert_eq!(screen.0.get_current_section(), 1);
    screen.until("the roll", |screen| {
        screen.global::<Library>().get_lab_count() == 1
    });

    // Next time, the network is on the list and Enter is enough.
    assert_eq!(unload.get_saved().row_data(0).unwrap(), "Home");
    camera.invoke_unload(0);
    screen.settle();
    screen.press(Key::Return);
    screen.settle();
    assert_eq!(unload.get_picked(), 0);
    assert!(unload.get_network().is_empty());
    unload.set_wanted(Wanted::Both);
    unload.set_delete_after(false);
    screen.press(Key::Return);
    screen.until("the end", |_| step(&screen) == UnloadStep::Done);
    assert_eq!(
        unload.get_message(),
        "0 files downloaded. 4 files already here."
    );

    screen.press(Key::Escape);
    assert!(!unload.get_open());

    unload.invoke_forget(0);
    screen.until("the empty list", |_| unload.get_saved().row_count() == 0);
    assert_eq!(unload.get_picked(), -1);
}

#[test]
fn a_one75_is_a_beta_and_keeps_its_photos() {
    let setup = setup();
    setup.camera.change(|camera| {
        camera.model = 373;
        camera.variant = 1;
        camera.firmware = (9, 9);
    });
    let screen = open(&setup);
    let camera = screen.0.global::<Camera>();
    let unload = screen.0.global::<Unload>();
    let card = || camera.get_cameras().row_data(0);
    screen.until("the camera", |_| card().is_some());
    let shown = card().unwrap();
    assert_eq!(shown.name, "Flashback ONE75");
    assert!(shown.one75 && shown.black && shown.self_timer);
    let fields: Vec<_> = shown.fields.iter().map(|field| field.value).collect();
    assert!(fields.iter().any(|value| value == "27 of 27"), "{fields:?}");
    camera.invoke_unload(0);
    assert!(camera.get_beta() && unload.get_open());
    assert!(!unload.get_delete_after(), "only if the user wants it");
    screen.press(Key::Escape);

    // The other model is as it was.
    setup.camera.change(|camera| camera.model = 310);
    screen.until("the ONE35 V2", |_| card().is_some_and(|card| !card.one75));
    camera.invoke_unload(0);
    assert!(!camera.get_beta() && unload.get_delete_after());
}

/// The self-timer page of the only camera.
fn open_self_timer(screen: &Screen) {
    let camera = screen.0.global::<Camera>();
    screen.until("the camera", |_| camera.get_cameras().row_count() == 1);
    assert!(camera.get_cameras().row_data(0).unwrap().self_timer);
    camera.invoke_self_timer(0);
    screen.settle();
    assert!(screen.0.global::<SelfTimer>().get_open());
}

#[test]
fn take_photos_with_the_self_timer_and_the_keyboard() {
    let setup = setup();
    setup.camera.change(|camera| camera.raw = vec![raw_file(1)]);
    let screen = open(&setup);
    open_self_timer(&screen);
    let timer = screen.0.global::<SelfTimer>();
    let state = |wanted| screen.until("the state", |_| timer.get_state() == wanted);
    let photos = |count| {
        screen.until("the photo", |_| setup.camera.files().len() == count);
        screen.until("the end", |_| timer.get_phase() == SelfTimerPhase::Idle);
    };
    assert!(timer.get_state() == SelfTimerCamera::Ready);
    assert_eq!(timer.get_delays().row_data(1), Some(5));
    assert_eq!(timer.get_picked(), 1, "five seconds");

    // "Start" has the focus.
    screen.press(Key::Return);
    photos(2);
    state(SelfTimerCamera::NotWound);
    screen.settle();
    // Nothing to press before the camera is wound.
    screen.press(Key::Return);
    screen.settle();
    assert!(timer.get_phase() == SelfTimerPhase::Idle && timer.get_problem().is_empty());

    // Then "Start" has the focus again.
    let wind = |owner| {
        setup.camera.change(|camera| {
            camera.wound = true;
            camera.owner = owner;
        });
        state(SelfTimerCamera::Ready);
        screen.settle();
    };
    wind(None);
    screen.press(Key::Return);
    photos(3);
    state(SelfTimerCamera::NotWound);

    // A camera of somebody else. "Retry" must not begin a transfer.
    wind(Some([7; 16]));
    screen.press(Key::Return);
    screen.until("the refusal", |_| dialog(&screen) == DialogKind::NotOwner);
    assert!(!timer.get_problem().is_empty());
    screen.until("the end", |_| timer.get_phase() == SelfTimerPhase::Idle);
    screen.settle();
    setup.camera.change(|camera| camera.owner = None);
    screen.press(Key::Tab);
    screen.press(Key::Return);
    photos(4);
    assert!(dialog(&screen) == DialogKind::None);
    assert!(!screen.0.global::<Unload>().get_open());
    state(SelfTimerCamera::NotWound);
    assert!(timer.get_problem().is_empty());

    screen.settle();
    screen.press(Key::Escape);
    assert!(!timer.get_open());
    // The keys work again.
    screen.control(GALLERY);
    assert_eq!(screen.0.get_current_section(), 2);
}

#[test]
fn cancel_the_self_timer() {
    let mut setup = setup();
    setup.services.camera.clock = Arc::new(SystemClock::new().unwrap());
    let screen = open(&setup);
    open_self_timer(&screen);
    let timer = screen.0.global::<SelfTimer>();
    let phase = |wanted| screen.until("the phase", |_| timer.get_phase() == wanted);
    setup.camera.take_log();
    screen.press(Key::Return);
    phase(SelfTimerPhase::Counting);
    assert_eq!(timer.get_left(), 5);
    screen.until("the next second", |_| timer.get_left() == 4);
    // The same button cancels now.
    screen.press(Key::Return);
    phase(SelfTimerPhase::Idle);
    assert!(timer.get_problem().is_empty());

    screen.settle();
    screen.press(Key::Return);
    phase(SelfTimerPhase::Counting);
    screen.press(Key::Escape);
    assert!(!timer.get_open());
    phase(SelfTimerPhase::Idle);
    let log = setup.camera.take_log();
    assert!(!log.iter().any(|line| line == "connect"), "{log:?}");
}

#[test]
fn a_roll_with_only_dngs_opens_its_folder() {
    let setup = setup();
    setup.camera.change(|camera| {
        camera.raw = vec![raw_file(1), raw_file(2)];
        camera.jpg = vec![jpg_file(1), jpg_file(2)];
    });
    let screen = open(&setup);
    let camera = screen.0.global::<Camera>();
    screen.until("the camera", |_| camera.get_cameras().row_count() == 1);
    camera.invoke_unload(0);
    let unload = screen.0.global::<Unload>();
    assert!(unload.get_wanted() == Wanted::Jpg && unload.get_delete_after());
    unload.invoke_choose(true);
    screen.settle();
    // "Only DNG", with the name and the password folded away.
    screen.click(220.0, 350.0);
    assert!(unload.get_wanted() == Wanted::Raw);
    unload.invoke_start();
    screen.until("the end", |_| step(&screen) == UnloadStep::Done);
    assert_eq!(
        unload.get_message(),
        "2 files downloaded. 4 files deleted from the camera."
    );
    unload.invoke_go_to_lab();
    screen.until("the roll", |app| {
        app.global::<Library>().get_lab_count() == 1
    });
    screen.settle();
    // Where "Develop" would be.
    screen.click(343.0, 353.0);
    let note = setup.folder.path().join("shown.txt");
    screen.until("the folder", |_| note.exists());
    assert!(!screen.0.global::<Developing>().get_running());
}

#[test]
fn cancel_a_transfer() {
    let setup = setup();
    setup.camera.change(|camera| {
        camera.jpg = (1..=20).map(jpg_file).collect();
        camera.slowness = std::time::Duration::from_millis(300);
    });
    let screen = open(&setup);
    let camera = screen.0.global::<Camera>();
    screen.until("the camera", |_| camera.get_cameras().row_count() == 1);
    camera.invoke_unload(0);
    let unload = screen.0.global::<Unload>();
    unload.invoke_choose(true);
    assert_eq!(unload.get_network(), "FlashbackCam");
    unload.invoke_start();
    screen.until("the first file", |_| unload.get_files_done() > 0);
    assert!(screen.0.get_busy());
    // Leaving by accident is not possible.
    screen.press(Key::Escape);
    assert!(unload.get_open() && !unload.get_cancelling());
    // "Cancel" has the focus.
    screen.press(Key::Return);
    // It may have stopped already.
    assert!(unload.get_cancelling() || unload.get_step() == UnloadStep::Failed);
    screen.until("the end", |_| unload.get_step() == UnloadStep::Failed);
    assert!(unload.get_message().starts_with("You cancelled"));
    assert!(!screen.0.get_busy());
    screen.press(Key::Escape);
    assert!(!unload.get_open());
}

#[test]
fn the_search_runs_only_while_it_is_visible() {
    let setup = setup();
    let screen = open(&setup);
    let camera = screen.0.global::<Camera>();
    screen.until("the camera", |_| camera.get_cameras().row_count() == 1);
    screen
        .0
        .global::<Shell>()
        .set_dialog(DialogKind::CameraInfo);
    screen.settle();
    let fields = camera.get_cameras().row_data(0).unwrap().fields;
    assert_eq!(fields.row_data(0).unwrap().value, "123456789");
    screen.press(Key::Escape);
    setup.camera.take_log();

    // Nobody notices that Bluetooth is off until the page is shown again.
    screen.control(LAB);
    screen.settle();
    setup
        .camera
        .change(|camera| camera.bluetooth = Some(BluetoothError::Off));
    screen.settle();
    assert!(camera.get_search() == CameraSearch::Looking);
    screen.control("1");
    screen.until("the problem", |_| {
        camera.get_search() == CameraSearch::Failed
    });
    assert_eq!(camera.get_cameras().row_count(), 0);

    setup.camera.change(|camera| camera.bluetooth = None);
    camera.invoke_retry();
    screen.until("the camera again", |_| {
        camera.get_cameras().row_count() == 1
    });
    assert_eq!(setup.camera.take_log(), ["scan"]);
}

#[test]
fn the_new_settings_are_off_until_somebody_wants_them() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let mut roll = setup.roll(&id);
    start_waiting(&mut roll, setup.clock.unix());
    setup.store.save(&id, &roll).unwrap();
    let screen = open(&setup);
    assert_eq!(setup.services.settings.load(), Settings::default());
    screen.resize(440, 1620);
    screen.control("4");
    screen.settle();
    // A long one takes several lines, and then everything is further down.
    screen
        .0
        .global::<Preferences>()
        .set_photo_folder("Photos".into());
    screen.settle();
    let saved = || {
        let settings = setup.services.settings.load();
        (settings.film_mode, settings.notify, settings.date_stamp)
    };
    // The second mode, then the two switches.
    screen.click(200.0, 1016.0);
    screen.until("film mode", |_| saved() == (true, false, false));
    screen.click(370.0, 1311.0);
    screen.until("notifications", |_| saved() == (true, true, false));
    let planned = || setup.notifier.planned.lock().unwrap().clone();
    screen.until("the reminder", |_| planned().is_some());
    assert_eq!(
        planned().unwrap()[0].text,
        "Your roll is ready. Develop it in the Lab."
    );
    screen.click(370.0, 1403.0);
    screen.until("the date", |_| saved() == (true, true, true));
    let preferences = screen.0.global::<Preferences>();
    assert!(preferences.get_film_mode() && preferences.get_notify());

    // The roll that waits has no button to press.
    screen.resize(440, 720);
    screen.control(LAB);
    screen.settle();
    let card = screen.0.global::<Library>().get_lab().row_data(0).unwrap();
    assert_eq!(card.cards.row_data(0).unwrap().hours_left, 24);
    screen.click(343.0, 353.0);
    screen.settle();
    assert!(!screen.0.global::<Developing>().get_running());

    // Coffee for the lab, above the switches.
    let library = screen.0.global::<Library>();
    assert_eq!(library.get_waiting_count(), 1);
    screen.resize(440, 1620);
    screen.control("4");
    screen.settle();
    screen.click(200.0, 1206.0);
    screen.until("the release", |_| library.get_waiting_count() == 0);
    assert_eq!(
        message(&screen),
        "The coffee worked: 1 roll is ready in the Lab."
    );
    assert_eq!(library.get_lab_count(), 1);
    assert_eq!(setup.roll(&id).ready_at, None);
    assert_eq!(planned(), Some(Vec::new()));

    // Everything is as it was left after a new start.
    drop(screen);
    let services = setup.services.clone();
    // A thread can have only one window in its life.
    let again = std::thread::spawn(move || {
        let screen = Screen::open(&services, 440, 720, 1.0);
        let preferences = screen.0.global::<Preferences>();
        [
            preferences.get_film_mode(),
            preferences.get_notify(),
            preferences.get_date_stamp(),
        ]
    });
    assert_eq!(again.join().unwrap(), [true; 3]);
}

#[test]
fn another_photo_folder_can_be_chosen() {
    let setup = setup();
    let chosen = setup.folder.path().join("exports");
    std::fs::create_dir(&chosen).unwrap();
    let screen = open(&setup);
    let preferences = screen.0.global::<Preferences>();
    let shown = || std::path::PathBuf::from(preferences.get_photo_folder().as_str());
    screen.until("the first folder", |_| shown() == setup.store.folder());
    preferences.invoke_choose_photo_folder();
    screen.until("the other folder", |_| shown() == chosen);
    screen.until("the message", |_| {
        message(&screen).starts_with("New photos are saved in")
    });
    assert_eq!(setup.store.folder(), chosen);
    preferences.invoke_show_photo_folder();
    let note = setup.folder.path().join("shown.txt");
    screen.until("the folder", |_| {
        std::fs::read_to_string(&note).is_ok_and(|note| note == chosen.to_string_lossy())
    });
}

#[test]
fn another_filter_folder_can_be_chosen() {
    let mut setup = setup();
    let chosen = setup.folder.path().join("exports");
    std::fs::create_dir(&chosen).unwrap();
    let first = setup.folder.path().join("documents").join("filters");
    setup.services.filters = Arc::new(FsFilters::new(first.clone()));
    let screen = open(&setup);
    let preferences = screen.0.global::<Preferences>();
    let shown = || std::path::PathBuf::from(preferences.get_filter_folder().as_str());
    screen.until("the first folder", |_| shown() == first);
    let note = setup.folder.path().join("shown.txt");
    let opened = |folder: &std::path::Path| {
        preferences.invoke_show_filter_folder();
        screen.until("the folder", |_| {
            std::fs::read_to_string(&note).is_ok_and(|note| note == folder.to_string_lossy())
        });
    };
    opened(&first);
    assert!(first.is_dir(), "it is created for the user");

    preferences.invoke_choose_filter_folder();
    screen.until("the other folder", |_| shown() == chosen);
    assert_eq!(
        message(&screen),
        format!("Filters are read from {}.", chosen.display())
    );
    opened(&chosen);
    assert_eq!(setup.services.filters.folder(), chosen);
    // Other choices do not touch it.
    preferences.set_date_stamp(true);
    preferences.invoke_changed();
    screen.until("the settings", |_| {
        setup.services.settings.load().date_stamp
    });
    assert_eq!(setup.services.settings.load().filter_folder, Some(chosen));
}

#[test]
fn a_new_filter_becomes_a_film() {
    let mut setup = setup();
    let id = developed(&setup, 1, 1);
    let folder = setup.folder.path().join("filters");
    setup.services.filters = Arc::new(FsFilters::new(folder.clone()));
    let picture = FakeFilters.find("haze").unwrap().unwrap();
    let file = setup.folder.path().join("warm_light.png");
    std::fs::write(&file, &picture).unwrap();
    let note = setup.folder.path().join("picked.txt");
    std::fs::write(&note, file.to_str().unwrap()).unwrap();

    let screen = open(&setup);
    open_roll(&screen);
    screen.click(120.0, 682.0);
    let picker = screen.0.global::<Picker>();
    let form = screen.0.global::<FilterForm>();
    assert!(picker.get_open());
    // The button in the corner. The first thing to do is choosing a file.
    screen.click(380.0, 84.0);
    assert_eq!(dialog(&screen), DialogKind::EditFilter);
    assert!(form.get_file().is_empty());
    screen.press(Key::Return);
    screen.until("the file", |_| form.get_file() == "warm_light.png");
    screen.until("the preview", |_| {
        form.get_preview().state == TileState::Ready
    });
    assert_eq!(form.get_filter_name(), "Warm light");
    let first = form.get_preview().picture.to_rgb8().unwrap();

    // The name is selected, so typing replaces it.
    screen.write("Sera");
    screen.press(Key::Tab);
    screen.write("Soft");
    screen.press(Key::Tab);
    screen.press(Key::Tab);
    for _ in 0..8 {
        screen.press(Key::LeftArrow);
    }
    assert_eq!(form.get_strength(), 60);
    let changed = || form.get_preview().picture.to_rgb8().unwrap();
    screen.until("the weaker preview", |_| {
        changed().as_bytes() != first.as_bytes()
    });
    // Another file keeps what was typed.
    form.invoke_choose_file();
    screen.settle();
    assert_eq!(
        (&*form.get_filter_name(), form.get_strength()),
        ("Sera", 60)
    );
    form.invoke_save();
    screen.until("the new film", |_| picker.get_films().row_count() == 8);
    screen.settle();
    assert_eq!(dialog(&screen), DialogKind::None);
    assert_eq!(message(&screen), "Sera is among your films now.");
    assert!(folder.join("Sera.png").exists() && folder.join("Sera.json").exists());
    assert_eq!(picker.get_current(), 7, "it is chosen at once");
    let card = picker.get_films().row_data(7).unwrap();
    assert!(card.own && card.description == "Soft");

    // The keys work again, and the film develops the roll.
    screen.press(Key::Return);
    screen.until("the result", |_| message(&screen) == "Developed with Sera");
    assert_eq!(setup.roll(&id).developed_film.as_deref(), Some("own:Sera"));
    screen.until("the name of the film", |app| {
        app.global::<Roll>().get_film() == "Sera"
    });

    // The next time it is the suggestion. Its dialog has no file to choose.
    screen.until("the end of the animation", |app| {
        !app.global::<Developing>().get_ending()
    });
    screen.settle();
    screen.click(120.0, 682.0);
    assert!(picker.get_open());
    screen.settle();
    assert_eq!(picker.get_current(), 7);
    form.invoke_edit(7);
    screen.until("the dialog", |_| dialog(&screen) == DialogKind::EditFilter);
    assert!(form.get_editing() && form.get_description() == "Soft");
    screen.press(Key::Escape);
    assert_eq!(dialog(&screen), DialogKind::None);

    form.invoke_ask_to_remove(7);
    screen.draw();
    assert_eq!(dialog(&screen), DialogKind::RemoveFilter);
    assert_eq!(form.get_doomed(), "Sera");
    screen.press(Key::Tab);
    screen.press(Key::Return);
    screen.until("the shorter list", |_| picker.get_films().row_count() == 7);
    assert_eq!(picker.get_current(), 6);
    assert!(!folder.join("Sera.json").exists());
}

#[test]
fn the_filter_dialog_works_in_a_low_window() {
    let setup = setup();
    let screen = Screen::open(&setup.services, 360, 600, 1.0);
    let form = screen.0.global::<FilterForm>();
    form.invoke_add();
    screen.settle();
    // From the button to the switch, which is below the edge at first.
    for _ in 0..5 {
        screen.press(Key::Tab);
    }
    screen.settle();
    screen.press(Key::Space);
    assert!(form.get_black_and_white());
    screen.click(305.0, 480.0);
    assert!(!form.get_black_and_white(), "it is in sight now");
}

#[test]
fn a_file_put_into_the_folder_appears_by_itself() {
    let mut setup = setup();
    developed(&setup, 1, 1);
    let folder = setup.folder.path().join("filters");
    std::fs::create_dir(&folder).unwrap();
    setup.services.filters = Arc::new(FsFilters::new(folder.clone()));
    let screen = open(&setup);
    open_roll(&screen);
    screen.click(120.0, 682.0);
    let picker = screen.0.global::<Picker>();
    screen.press(Key::LeftArrow);
    assert_eq!(picker.get_current(), 3);
    let picture = FakeFilters.find("haze").unwrap().unwrap();
    std::fs::write(folder.join("neutral.png"), picture).unwrap();
    std::fs::write(folder.join("holiday.png"), "no filter").unwrap();
    screen.until("both files", |_| picker.get_films().row_count() == 9);
    assert_eq!(picker.get_current(), 3, "the choice stays");
    let state = |index| {
        let card = picker.get_films().row_data(index).unwrap();
        (card.label, card.samples.row_data(index).unwrap().state)
    };
    screen.until("the samples", |_| {
        state(7).1 != TileState::Loading && state(8).1 != TileState::Loading
    });
    assert_eq!(state(7), ("Holiday".into(), TileState::Missing));
    assert_eq!(state(8), ("Neutral".into(), TileState::Ready));
    screen.press(Key::End);
    assert_eq!(picker.get_current(), 8);
}

#[test]
fn everything_fits_into_a_phone() {
    let setup = setup();
    let id = setup.add_roll(1, 7);
    let screen = Screen::open(&setup.services, 360, 640, 1.0);
    screen.until("the library", |app| !app.global::<Library>().get_loading());
    screen.control(LAB);
    screen.settle();
    // Develop is in the right corner of the card, and Export takes its place.
    screen.click(300.0, 353.0);
    screen.until("the gallery", |app| app.get_current_section() == 2);
    assert!(setup.roll(&id).developed);
    screen.until("the end of the animation", |app| {
        !app.global::<Developing>().get_ending()
    });
    screen.settle();
    let side = screen.0.global::<Library>().get_preview_size();
    assert!(
        3.0 * (side + 10.0) + 2.0 * 8.0 <= 320.0 - 2.0 * 16.0,
        "{side}"
    );
    screen.click(290.0, 127.0 + 124.0 + side);
    assert!(dialog(&screen) == DialogKind::ExportRoll);
}

#[test]
fn the_key_can_be_shared_and_replaced() {
    let setup = setup();
    let screen = open(&setup);
    let stored = || setup.services.camera.tokens.load().unwrap();
    let owner = screen.0.global::<Owner>();
    let first = Some(FakeTokens::FIRST);
    screen.until("the first key", |_| stored() == first);
    screen.until("the interface", |_| !owner.invoke_read_key().is_empty());
    screen.control("4");
    screen.settle();
    let share = || {
        screen.0.global::<Shell>().set_dialog(DialogKind::ShareKey);
        screen.settle();
    };

    // The key is selected, so typing replaces it.
    share();
    screen.write("not a key");
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::ShareKey, "it stays open");
    assert_eq!(stored(), first);
    screen.control("a");
    screen.write("6B65792D6F662D746869732D74657374");
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);
    screen.until("the key of the other PC", |_| {
        stored() == Some(*b"key-of-this-test")
    });
    screen.until("the message", |_| {
        message(&screen) == "This app uses the other key from now on."
    });
    assert_eq!(
        owner.invoke_read_key(),
        "6b65 792d 6f66 2d74 6869 732d 7465 7374"
    );

    // Saving it unchanged does nothing.
    share();
    screen.press(Key::Return);
    assert!(dialog(&screen) == DialogKind::None);

    // "Cancel" has the focus.
    let replace = || {
        screen.0.global::<Shell>().set_dialog(DialogKind::NewKey);
        screen.settle();
    };
    replace();
    screen.press(Key::Return);
    screen.settle();
    assert_eq!(stored(), Some(*b"key-of-this-test"));
    replace();
    screen.press(Key::Tab);
    screen.press(Key::Return);
    screen.until("a new key", |_| {
        stored().is_some_and(|key| key != *b"key-of-this-test")
    });
}

/// A filter folder like that of the user, instead of the fake filters.
fn real_filters(setup: &mut Setup) -> std::path::PathBuf {
    let folder = setup.folder.path().join("filters");
    std::fs::create_dir(&folder).unwrap();
    let gold = FakeFilters.find("gold").unwrap().unwrap();
    std::fs::write(folder.join("gold.png"), gold).unwrap();
    setup.services.filters = Arc::new(FsFilters::new(folder.clone()));
    folder
}

fn picture(image: &slint::Image) -> Vec<u8> {
    image.to_rgb8().unwrap().as_bytes().to_vec()
}

fn preview(screen: &Screen) -> Vec<u8> {
    let editor = screen.0.global::<Editor>();
    screen.until("the preview", |_| editor.get_state() == TileState::Ready);
    screen.settle();
    picture(&editor.get_picture())
}

#[test]
fn make_a_filter_from_the_lab() {
    let mut setup = setup();
    let folder = real_filters(&mut setup);
    developed(&setup, 1, 4);
    let screen = open(&setup);
    let editor = screen.0.global::<Editor>();
    screen.control(LAB);
    screen.settle();
    // The box below the title.
    screen.click(300.0, 180.0);
    assert!(editor.get_open() && editor.get_choosing());
    screen.until("the photos", |_| !editor.get_photos_loading());
    // The roll with its two rows, and the photo that comes with the app.
    assert_eq!(editor.get_photo_rows().row_count(), 5);
    // Without a photo there is nothing to do here.
    screen.press(Key::Escape);
    assert!(!editor.get_open());

    screen.click(300.0, 180.0);
    screen.until("the photos", |_| !editor.get_photos_loading());
    screen.settle();
    screen.click(80.0, 220.0);
    assert!(!editor.get_choosing());
    let before = preview(&screen);
    screen.until("the films", |_| editor.get_start_names().row_count() == 3);
    let names: Vec<_> = editor.get_start_names().iter().collect();
    assert_eq!(names, ["No film", "Gold", "Sample"], "only what is there");
    assert_eq!(editor.get_start(), 1, "like the photo in the gallery");

    // The first slider. It starts in the middle.
    editor.get_light().set_row_data(0, 40);
    editor.invoke_adjusted();
    screen.until("the brighter preview", |_| {
        picture(&editor.get_picture()) != before
    });
    assert!(editor.get_can_reset());
    screen.press(Key::Escape);
    assert_eq!(dialog(&screen), DialogKind::DiscardFilter);
    screen.press(Key::Escape);
    assert!(editor.get_open(), "nothing is lost");

    // Save asks only for the name.
    screen.click(385.0, 82.0);
    screen.until("the dialog", |_| dialog(&screen) == DialogKind::EditFilter);
    let form = screen.0.global::<FilterForm>();
    assert!(form.get_made_here());
    assert_eq!(form.get_filter_name(), "My filter");
    screen.write("Evening");
    screen.press(Key::Return);
    screen.until("the end", |_| !editor.get_open());
    assert_eq!(message(&screen), "Evening is among your films now.");
    let details = std::fs::read_to_string(folder.join("Evening.json")).unwrap();
    assert!(details.contains("\"exposure\": 40"), "{details}");
}

#[test]
fn make_a_filter_from_an_open_photo_and_change_it() {
    let mut setup = setup();
    real_filters(&mut setup);
    let id = developed(&setup, 1, 2);
    let screen = open(&setup);
    let editor = screen.0.global::<Editor>();
    let viewer = screen.0.global::<Viewer>();
    let picker = screen.0.global::<Picker>();
    open_roll(&screen);
    screen.0.global::<Roll>().invoke_show_photo(0);
    screen.until("the photo", |_| viewer.get_state() == TileState::Ready);
    assert!(viewer.get_can_edit());
    // The button at the bottom of the photo.
    screen.click(220.0, 678.0);
    screen.until("the editor", |_| editor.get_open());
    assert!(!editor.get_choosing() && editor.get_in_roll());
    let start = preview(&screen);
    let size = editor.get_picture().size();
    assert_eq!(size, editor.get_original().size());

    // Nothing was changed, so it closes at once, and the keys work in the viewer.
    screen.press(Key::Escape);
    assert!(!editor.get_open() && viewer.get_open());
    screen.press(Key::RightArrow);
    assert_eq!(viewer.get_details(), "2 / 2");
    viewer.invoke_edit();
    screen.until("the editor", |_| editor.get_open());
    assert_eq!(editor.get_photo(), 1, "the one that was open");
    preview(&screen);

    // With the keyboard to the first slider.
    editor.invoke_pick_tab(0);
    while editor.get_light().row_data(0).unwrap() == 0 {
        screen.press(Key::Tab);
        screen.press(Key::LeftArrow);
    }
    assert_eq!(editor.get_light().row_data(0).unwrap(), -5);
    screen.press(Key::Home);
    assert_eq!(editor.get_light().row_data(0).unwrap(), -100);
    screen.press(Key::Delete);
    assert_eq!(editor.get_light().row_data(0).unwrap(), 0);
    editor.get_colour().set_row_data(0, -100);
    editor.get_film().set_row_data(1, true);
    editor.invoke_adjusted();
    screen.until("the new preview", |_| {
        picture(&editor.get_picture()) != start
    });
    editor.invoke_save_as_filter();
    screen.until("the dialog", |_| dialog(&screen) == DialogKind::EditFilter);
    screen.press(Key::Return);
    screen.until("the message", |_| {
        message(&screen) == "My filter is among your films now."
    });
    assert!(editor.get_open(), "the photos are still to be saved");
    editor.invoke_close();
    viewer.invoke_close();

    // It develops the roll, and its pencil leads back to the sliders.
    screen.0.global::<Roll>().invoke_choose_film();
    screen.until("the films", |_| picker.get_films().row_count() == 8);
    screen.0.global::<FilterForm>().invoke_edit(7);
    screen.until("the editor", |_| editor.get_open());
    assert_eq!(editor.get_title(), "My filter");
    assert_eq!(editor.get_colour().row_data(0).unwrap(), -100);
    assert!(editor.get_film().row_data(1).unwrap() && !editor.get_lens().row_data(0).unwrap());
    assert_eq!(editor.get_start(), 1);
    preview(&screen);
    let sample = || {
        let card = picker.get_films().row_data(7).unwrap();
        card.samples.row_data(7).unwrap()
    };
    screen.until("the sample", |_| sample().state == TileState::Ready);
    let old = picture(&sample().picture);
    editor.get_light().set_row_data(0, 80);
    editor.invoke_adjusted();
    editor.invoke_save();
    screen.until("the dialog", |_| dialog(&screen) == DialogKind::EditFilter);
    let form = screen.0.global::<FilterForm>();
    assert!(form.get_editing() && form.get_made_here());
    form.invoke_save();
    screen.until("the end", |_| !editor.get_open());
    screen.until("the new sample", |_| {
        sample().state == TileState::Ready && picture(&sample().picture) != old
    });
    screen.press(Key::End);
    screen.press(Key::Return);
    screen.until("the result", |_| {
        message(&screen) == "Developed with My filter"
    });
    assert_eq!(
        setup.roll(&id).developed_film.as_deref(),
        Some("own:My filter")
    );
}

/// Opens the first photo of the only roll in the editor.
fn edit_first_photo(screen: &Screen) {
    let editor = screen.0.global::<Editor>();
    let viewer = screen.0.global::<Viewer>();
    open_roll(screen);
    screen.0.global::<Roll>().invoke_show_photo(0);
    screen.until("the photo", |_| viewer.get_can_edit());
    viewer.invoke_edit();
    screen.until("the editor", |_| editor.get_open());
    preview(screen);
}

#[test]
fn crop_a_photo_and_paste_it_onto_another() {
    let setup = setup();
    let id = developed(&setup, 1, 3);
    let screen = open(&setup);
    let editor = screen.0.global::<Editor>();
    edit_first_photo(&screen);
    let crop = || {
        let (left, top) = (editor.get_crop_left(), editor.get_crop_top());
        [left, top, editor.get_crop_width(), editor.get_crop_height()]
    };
    let has = |shape: [f32; 4]| {
        let mut sides = crop().into_iter().zip(shape);
        sides.all(|(is, wanted)| (is - wanted).abs() < 0.02)
    };

    // The second tab, at the bottom of a small window.
    screen.click(165.0, 675.0);
    assert_eq!(editor.get_tab(), 1);
    screen.until("the whole photo", |_| editor.get_whole());
    assert!(has([0.0, 0.0, 1.0, 1.0]) && !editor.get_can_reset());
    editor.invoke_pick_shape(1);
    assert!(editor.get_crop_is_free());
    // From the left edge to the right.
    editor.invoke_hold_crop();
    editor.invoke_pull_crop(-1, 0, 0.1, 0.0);
    editor.invoke_pull_crop(-1, 0, 0.5, 0.0);
    assert!(has([0.5, 0.0, 0.5, 1.0]), "{:?}", crop());
    // It cannot leave the photo.
    editor.invoke_hold_crop();
    editor.invoke_pull_crop(0, 0, 0.4, 0.4);
    assert!(has([0.5, 0.0, 0.5, 1.0]), "{:?}", crop());
    editor.invoke_nudge_crop(-0.1, 0.0);
    assert!(has([0.4, 0.0, 0.5, 1.0]), "{:?}", crop());
    assert!(editor.get_can_reset());
    editor.invoke_reset();
    assert!(has([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(editor.get_unsaved_count(), 0, "as it was");

    // Upright, and a little to the left.
    assert!(editor.get_photo_width() > editor.get_photo_height());
    editor.invoke_turn_photo();
    assert!(!editor.get_whole(), "the picture is still the old one");
    screen.until("the turned photo", |_| editor.get_whole());
    assert!(editor.get_photo_width() < editor.get_photo_height());
    let picture = editor.get_picture().size();
    assert!(picture.width < picture.height);
    editor.invoke_pick_shape(2);
    let square = crop();
    for tenths in [-10, -200, -450, -33] {
        editor.invoke_tilt_photo(tenths);
        assert_eq!(editor.get_tilt(), tenths);
        let [_, _, width, height] = crop();
        let (wide, high) = (editor.get_photo_width(), editor.get_photo_height());
        assert!((width * wide / (height * high) - 1.0).abs() < 0.01);
        assert!(width < square[2]);
    }
    editor.invoke_tilt_photo(0);
    assert!(has(square), "{:?}", crop());
    editor.invoke_reset();
    assert!(editor.get_photo_width() > editor.get_photo_height());
    assert_eq!(editor.get_unsaved_count(), 0);

    // A frame, and the same for the last photo.
    editor.invoke_pick_tab(2);
    editor.set_frame_size(10);
    editor.invoke_adjusted();
    assert_eq!(editor.get_unsaved_count(), 1);
    editor.invoke_copy_edits();
    assert!(editor.get_pasting());
    let parts: Vec<_> = editor.get_paste_parts().iter().collect();
    assert_eq!(parts, [false, false, true, false], "only what was changed");
    let numbers: Vec<_> = editor.get_paste_numbers().iter().collect();
    assert_eq!(numbers, [2, 3]);
    editor.invoke_paste_pick(1);
    assert_eq!(editor.get_paste_count(), 1);
    screen.settle();
    editor.invoke_paste();
    assert!(!editor.get_pasting());
    assert_eq!(editor.get_unsaved_count(), 2);
    let unsaved: Vec<_> = editor.get_unsaved().iter().collect();
    assert_eq!(unsaved, [true, false, true]);

    // Going back asks first.
    screen.press(Key::Escape);
    assert_eq!(dialog(&screen), DialogKind::SaveEdits);
    screen.press(Key::Escape);
    assert!(editor.get_open(), "nothing is lost");
    screen.press(Key::Escape);
    screen.press(Key::Return);
    screen.until("the end", |_| !editor.get_open());
    assert_eq!(message(&screen), "2 photos saved in the roll.");
    let roll = screen.0.global::<Roll>();
    let edited = |index: usize| {
        let row = roll.get_rows().row_data(0).unwrap();
        row.tiles.row_data(index).unwrap().edited
    };
    screen.until("the marks", |_| edited(0) && edited(2));
    assert!(!edited(1));
    let viewer = screen.0.global::<Viewer>();
    assert!(viewer.get_open());
    assert_eq!(viewer.get_details(), "1 / 3 · edited");
    let frames = setup.roll(&id).frames;
    assert!(frames[0].edits.border.is_some() && frames[0].edits.crop.is_none());
    assert_eq!(frames[2].edits, frames[0].edits);
}

#[test]
fn the_date_is_shown_in_all_orders() {
    let setup = setup();
    developed(&setup, 1, 1);
    let screen = open(&setup);
    let editor = screen.0.global::<Editor>();
    edit_first_photo(&screen);
    editor.invoke_pick_tab(3);
    screen.until("the fonts", |_| editor.get_font_names().row_count() == 1);
    assert!(!editor.get_date_on());
    editor.set_date_on(true);
    editor.invoke_adjusted();
    screen.until("the close-up", |_| editor.get_close_up().size().width > 0);
    let samples = editor.get_date_samples();
    assert_eq!(samples.row_count(), 4);
    screen.until("the digits", |_| {
        samples.iter().all(|tile| tile.state == TileState::Ready)
    });
    let texts: Vec<_> = editor.get_date_texts().iter().collect();
    assert!(texts[1].len() > texts[0].len(), "{texts:?}");
    editor.invoke_pick_date_order(1);
    assert_eq!(editor.get_date_order(), 1);
    assert!(editor.get_date_on(), "the rest stays");
    // Colours as people write them.
    assert_eq!(
        editor.invoke_colour_text(editor.invoke_read_colour("3b7B80".into())),
        "#3B7B80"
    );
    assert_eq!(editor.invoke_read_colour("blue".into()).alpha(), 0);
}

#[test]
fn the_editor_works_in_a_phone() {
    let mut setup = setup();
    real_filters(&mut setup);
    let screen = Screen::open(&setup.services, 360, 600, 1.0);
    let editor = screen.0.global::<Editor>();
    editor.invoke_create();
    screen.until("the photos", |_| !editor.get_photos_loading());
    screen.settle();
    // Only the sample photo is there.
    assert_eq!(editor.get_photo_rows().row_count(), 2);
    screen.press(Key::Tab);
    screen.press(Key::Return);
    let before = preview(&screen);
    screen.until("the films", |_| editor.get_start_names().row_count() == 3);
    // To the last button, which is far below the edge.
    editor.get_colour().set_row_data(2, 30);
    editor.invoke_adjusted();
    screen.until("the new preview", |_| {
        picture(&editor.get_picture()) != before
    });
    for _ in 0..24 {
        screen.press(Key::Tab);
    }
    screen.settle();
    screen.press(Key::Return);
    assert_eq!(
        editor.get_colour().row_data(2).unwrap(),
        0,
        "everything is reset"
    );
}

/// The time of the old message ends in the moment when a new one comes.
#[test]
fn a_message_does_not_disappear_with_the_one_before() {
    let screen = open(&setup());
    let shell = screen.0.global::<Shell>();
    let say = |text: &str| {
        shell.set_message(text.into());
        shell.set_message_number(shell.get_message_number() + 1);
    };
    say("First");
    screen.draw();
    std::thread::sleep(std::time::Duration::from_millis(4100));
    say("Second");
    screen.draw();
    screen.draw();
    assert_eq!(message(&screen), "Second");
    screen.until("the end", |_| message(&screen).is_empty());
}
