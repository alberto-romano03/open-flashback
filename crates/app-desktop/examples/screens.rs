//! Saves pictures of the app with a copy of a library, to review the design.
//! It renames and develops rolls, so never use the real library.
//!
//! `cargo run -p app-desktop --example screens -- <library copy> <folder> [scale]`

#[path = "../tests/headless/mod.rs"]
mod headless;

use std::error::Error;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::fake::{
    Behaviour, FakeCamera, FakeFile, FakeFilters, FakeNotifier, FakeTokens, MemoryNetworks,
    MemoryTokens,
};
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::fonts_fs::FsFonts;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::{CameraServices, Services};
use flashback_core::library::start_waiting;
use flashback_platform_windows::clock::SystemClock;
use flashback_platform_windows::folder_picker::WindowsFolderPicker;
use flashback_platform_windows::recycle_bin::RecycleBin;
use flashback_platform_windows::share_sheet::WindowsShareSheet;
use flashback_ports::camera::BluetoothError;
use flashback_ports::clock::Clock as _;
use flashback_ports::filters::FilterStore;
use flashback_ports::image::{ImageCodec as _, Picture};
use flashback_ports::library::RollStore as _;
use flashback_ui::{
    AppWindow, Camera, CameraSearch, Developing, DialogKind, Editor, FilterForm, Library, Picker,
    Preferences, Reveal, Roll, SelfTimer, SelfTimerCamera, SelfTimerPhase, Shell, Theme, TileState,
    Unload, UnloadStep, Viewer, Wanted,
};
use headless::Screen;
use slint::platform::Key;
use slint::{ComponentHandle as _, Model as _};

type Saver<'a> = &'a dyn Fn(&str) -> Result<(), Box<dyn Error>>;

/// Everything from the search to a finished transfer.
fn camera_pages(screen: &Screen, camera: &FakeCamera, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let sizes = [
        ("phone", 360, 640),
        ("narrow", 440, 720),
        ("wide", 1280, 720),
    ];
    let everywhere = |name: &str| {
        for (size, width, height) in sizes {
            screen.resize(width, height);
            screen.settle();
            save(&format!("{size}-{name}"))?;
        }
        Ok::<(), Box<dyn Error>>(())
    };
    let search = || app.global::<Camera>().get_search();
    camera.change(|camera| camera.bluetooth = Some(BluetoothError::Off));
    screen.until("no Bluetooth", |_| search() == CameraSearch::Failed);
    everywhere("camera-off")?;
    camera.change(|camera| camera.bluetooth = None);
    app.global::<Camera>().invoke_retry();
    everywhere("camera")?;

    app.set_current_section(3);
    for (kind, name) in [
        (DialogKind::ShareKey, "share-key"),
        (DialogKind::NewKey, "new-key"),
    ] {
        app.global::<Shell>().set_dialog(kind);
        everywhere(name)?;
    }
    app.set_current_section(0);
    app.global::<Shell>().set_dialog(DialogKind::CameraInfo);
    everywhere("camera-info")?;
    app.global::<Shell>().set_dialog(DialogKind::None);

    let timer = app.global::<SelfTimer>();
    let state = |wanted| screen.until("the camera", |_| timer.get_state() == wanted);
    app.global::<Camera>().invoke_self_timer(0);
    everywhere("timer-ready")?;
    camera.change(|camera| camera.wound = false);
    state(SelfTimerCamera::NotWound);
    everywhere("timer-not-wound")?;
    camera.change(|camera| camera.wound = true);
    state(SelfTimerCamera::Ready);
    timer.invoke_start();
    for (name, width, height) in [("phone", 360, 640), ("wide", 1280, 720)] {
        screen.resize(width, height);
        wait(screen, 1.2);
        save(&format!("{name}-timer-counting"))?;
    }
    screen.until("the photo", |_| timer.get_phase() == SelfTimerPhase::Taken);
    for (name, seconds) in [("flash", 0.1), ("taken", 1.5)] {
        wait(screen, seconds);
        save(&format!("wide-timer-{name}"))?;
    }
    screen.until("the end", |_| timer.get_phase() == SelfTimerPhase::Idle);
    // Somebody else owns the camera.
    camera.change(|camera| {
        camera.wound = true;
        camera.owner = Some([7; 16]);
    });
    state(SelfTimerCamera::Ready);
    timer.set_picked(0);
    timer.invoke_start();
    screen.until("the refusal", |app| {
        app.global::<Shell>().get_dialog() == DialogKind::NotOwner
    });
    everywhere("timer-not-owner")?;
    app.global::<Shell>().set_dialog(DialogKind::None);
    everywhere("timer-failed")?;
    timer.invoke_close();
    camera.change(|camera| camera.owner = None);

    let picture = Picture {
        width: 1200,
        height: 900,
        rgb: vec![150; 1200 * 900 * 3],
    };
    let jpg = JpegCodec.encode(&picture)?;
    camera.change(|camera| {
        camera.slowness = std::time::Duration::from_millis(100);
        let file = |name: &str, start: &[u8]| FakeFile {
            name: name.to_owned(),
            bytes: [start, &vec![0; 3_000_000]].concat().into(),
        };
        camera.raw = vec![file("SN123456789_00001.dng", b"II*\0")];
        camera.jpg = vec![FakeFile {
            name: "SN123456789_00001.jpg".to_owned(),
            bytes: jpg.into(),
        }];
    });
    let unload = app.global::<Unload>();
    app.global::<Camera>().invoke_unload(0);
    everywhere("unload-choose")?;
    unload.invoke_choose(true);
    everywhere("unload-form")?;
    unload.invoke_choose(false);
    unload.set_network("Home Wi-Fi".into());
    unload.set_password("password".into());
    // Somebody else loaded the roll.
    camera.change(|camera| camera.owner = Some([7; 16]));
    unload.invoke_start();
    screen.until("the refusal", |app| {
        app.global::<Shell>().get_dialog() == DialogKind::NotOwner
    });
    everywhere("not-owner")?;
    app.global::<Shell>().set_dialog(DialogKind::None);
    everywhere("not-owner-after")?;
    camera.change(|camera| camera.owner = None);
    unload.invoke_start();
    for (name, seconds) in [("connecting", 0.7), ("wifi", 0.8)] {
        wait(screen, seconds);
        save(&format!("wide-unload-{name}"))?;
    }
    screen.until("the download", |_| unload.get_progress() > 0.05);
    screen.resize(440, 720);
    // The icon changes during these pictures.
    for number in 1..=8 {
        wait(screen, 0.25);
        save(&format!("narrow-unload-running{number}"))?;
    }
    screen.until("the end", |_| unload.get_step() == UnloadStep::Done);
    wait(screen, 0.4);
    save("narrow-unload-burst")?;
    unload.invoke_choose(false);
    unload.set_wanted(Wanted::Raw);
    everywhere("unload-saved")?;
    unload.set_step(UnloadStep::Done);
    everywhere("unload-done")?;
    unload.invoke_close();
    Ok(())
}

/// What looks different with a ONE75, silver and black.
fn one75(screen: &Screen, camera: &FakeCamera, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let shell = app.global::<Shell>();
    app.set_current_section(0);
    for (variant, colour) in [(0, "silver"), (1, "black")] {
        camera.change(|camera| {
            camera.model = 373;
            camera.variant = variant;
            camera.firmware = (9, 9);
        });
        screen.until("the ONE75", |app| {
            let cameras = app.global::<Camera>().get_cameras();
            cameras
                .iter()
                .any(|card| card.one75 && card.black == (variant == 1))
        });
        for (size, width, height) in [("phone", 360, 640), ("wide", 1280, 720)] {
            screen.resize(width, height);
            for night in [false, true] {
                app.global::<Theme>().set_night(night);
                screen.settle();
                let time = if night { "night" } else { "day" };
                save(&format!("{size}-one75-{colour}-{time}"))?;
            }
            app.global::<Theme>().set_night(false);
        }
    }
    for (size, width, height) in [("phone", 360, 640), ("wide", 1280, 720)] {
        screen.resize(width, height);
        app.global::<Camera>().invoke_unload(0);
        app.global::<Unload>().invoke_choose(false);
        screen.settle();
        save(&format!("{size}-one75-form"))?;
        for (kind, name) in [
            (DialogKind::NotOwner, "not-owner"),
            (DialogKind::CameraInfo, "info"),
        ] {
            shell.set_dialog(kind);
            screen.settle();
            save(&format!("{size}-one75-{name}"))?;
            shell.set_dialog(DialogKind::None);
        }
        app.global::<Unload>().invoke_close();
    }
    camera.change(|camera| *camera = Behaviour::default());
    Ok(())
}

fn wait(screen: &Screen, seconds: f32) {
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f32() < seconds {
        screen.draw();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// The opening, then the chip on its way from the first section to the last, and how long each
/// picture took.
fn navigation(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    for (name, width) in [("narrow", 440), ("wide", 1280)] {
        screen.resize(width, 720);
        screen.0.set_splash(true);
        for frame in 0..4 {
            wait(screen, 0.25);
            save(&format!("{name}-opening{frame}"))?;
        }
        screen.until("the app", |app| !app.get_splash());
        screen.0.set_current_section(0);
        wait(screen, 0.6);
        let start = std::time::Instant::now();
        screen.0.set_current_section(3);
        for frame in 0..6 {
            let before = start.elapsed();
            save(&format!("{name}-chip{frame}"))?;
            println!("{name} chip {frame}: {before:?} to {:?}", start.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }
    Ok(())
}

/// Draws as often as possible while something moves, and tells how long that takes.
fn smoothness(name: &str, screen: &Screen, moves: impl Fn(&AppWindow) -> bool) {
    let mut times = Vec::new();
    while moves(&screen.0) {
        let start = std::time::Instant::now();
        screen.draw();
        times.push(start.elapsed());
    }
    times.sort_unstable();
    if let (Some(middle), Some(longest)) = (times.get(times.len() / 2), times.last()) {
        println!(
            "{name}: {} pictures, usually {middle:?}, at most {longest:?}",
            times.len()
        );
    }
}

/// The logo, the change to dark mode, and a roll that is developed.
fn motion(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let start = std::time::Instant::now();
    let several = |name: &str, count: u8, pause: f32| {
        for number in 0..count {
            let before = start.elapsed();
            save(&format!("{name}{number}"))?;
            println!("{name}{number}: {:?}", start.elapsed() - before);
            wait(screen, pause);
        }
        Ok::<(), Box<dyn Error>>(())
    };
    for (size, width, height) in [("narrow", 440, 720), ("wide", 1280, 720)] {
        screen.resize(width, height);
        app.set_current_section(3);
        wait(screen, 1.5);
        for night in ["night", "day"] {
            let (x, y) = (width as f32 - 80.0, height as f32 - 120.0);
            app.global::<Reveal>().invoke_switch_night(x, y);
            several(&format!("{size}-reveal-{night}"), 5, 0.06)?;
            wait(screen, 1.0);
            // Without saving, to see how smooth it is.
            app.global::<Reveal>().invoke_switch_night(x, y);
            smoothness(&format!("{size} reveal"), screen, |app| {
                app.global::<Reveal>().get_running()
            });
            app.global::<Reveal>().invoke_switch_night(x, y);
            wait(screen, 1.5);
        }
        app.set_current_section(1);
        wait(screen, 1.5);
        let lab = app.global::<Library>().get_lab();
        let card = lab
            .iter()
            .flat_map(|row| row.cards.iter().collect::<Vec<_>>())
            .find(|card| card.can_develop)
            .ok_or("the library needs a roll in the Lab")?;
        app.global::<Library>().invoke_develop(card.id);
        let developing = app.global::<Developing>();
        screen.until("developing", |_| developing.get_running());
        if size == "narrow" {
            smoothness("darkroom", screen, |app| {
                let developing = app.global::<Developing>();
                developing.get_running() && developing.get_done() < 8
            });
        }
        several(
            &format!("{size}-darkroom"),
            if size == "narrow" { 2 } else { 5 },
            0.25,
        )?;
        if size == "narrow" {
            developing.invoke_cancel();
            several("narrow-darkroom-back", 2, 0.1)?;
            screen.until("cancelling", |_| !developing.get_running());
        } else {
            screen.until("the end", |_| developing.get_ending());
            several("wide-darkroom-ready", 5, 0.2)?;
        }
        screen.until("the page", |_| !developing.get_ending());
    }
    Ok(())
}

/// Every theme by day and by night.
fn themes(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let theme = screen.0.global::<Theme>();
    screen.resize(440, 720);
    for night in [false, true] {
        for camera in 0..theme.get_looks().row_count() {
            theme.set_night(night);
            theme.set_camera(i32::try_from(camera)?);
            let time = if night { "night" } else { "day" };
            for (section, name) in ["camera", "lab", "gallery", "settings"].iter().enumerate() {
                screen.0.set_current_section(i32::try_from(section)?);
                wait(screen, 0.35);
                save(&format!("theme-{name}-{time}{camera}"))?;
            }
        }
    }
    theme.set_night(false);
    theme.set_camera(3);
    screen.resize(1280, 1100);
    screen.settle();
    save("tall-settings")?;
    screen.resize(440, 720);
    screen.0.global::<Shell>().set_dialog(DialogKind::About);
    screen.settle();
    save("narrow-about")?;
    screen.0.global::<Shell>().set_dialog(DialogKind::None);
    Ok(())
}

/// The settings, and a roll that waits in the Lab.
fn settings(screen: &Screen, store: &FsRollStore, save: Saver) -> Result<(), Box<dyn Error>> {
    let waiting = store
        .list()?
        .rolls
        .into_iter()
        .find(|(_, roll)| !roll.developed);
    let (id, mut roll) = waiting.ok_or("the library needs a roll in the Lab")?;
    start_waiting(&mut roll, SystemClock::new().ok_or("no clock")?.unix());
    store.save(&id, &roll)?;
    let app = &screen.0;
    let (preferences, theme) = (app.global::<Preferences>(), app.global::<Theme>());
    app.global::<Library>().invoke_refresh();
    screen.until("the waiting roll", |app| {
        let first = app.global::<Library>().get_lab().row_data(0);
        first.is_some_and(|row| row.cards.iter().any(|card| card.hours_left > 0))
    });
    for (name, on) in [("off", false), ("on", true)] {
        preferences.set_film_mode(on);
        preferences.set_notify(on);
        preferences.set_date_stamp(on);
        theme.set_night(on);
        app.set_current_section(3);
        for (size, width, height) in [
            ("phone", 360, 1560),
            ("narrow", 440, 1560),
            ("wide", 1280, 1560),
        ] {
            screen.resize(width, height);
            screen.settle();
            save(&format!("{size}-settings-{name}"))?;
        }
        app.set_current_section(1);
        for (size, width) in [("phone", 360), ("wide", 1280)] {
            screen.resize(width, 460);
            screen.settle();
            save(&format!("{size}-waiting-{name}"))?;
        }
    }
    theme.set_night(false);
    Ok(())
}

/// A filter of the user, and the dialog for it.
fn own_filters(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let (form, picker) = (app.global::<FilterForm>(), app.global::<Picker>());
    app.set_current_section(2);
    screen.settle();
    let rows = app.global::<Library>().get_gallery();
    let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
    let card = card.ok_or("the library needs a developed roll")?;
    app.global::<Library>().invoke_open(card.id);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    app.global::<Roll>().invoke_choose_film();
    screen.until("the films", |_| picker.get_films().row_count() == 9);
    for (size, width, height) in [
        ("phone", 360, 600),
        ("narrow", 440, 720),
        ("wide", 1280, 720),
    ] {
        screen.resize(width, height);
        for (night, light) in [(false, "light"), (true, "dark")] {
            app.global::<Theme>().set_night(night);
            for (film, name) in [(7, "own"), (8, "not-a-filter")] {
                picker.set_current(film);
                wait(screen, 1.0);
                save(&format!("{size}-{light}-{name}"))?;
            }
            form.invoke_add();
            screen.settle();
            save(&format!("{size}-{light}-add"))?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            form.invoke_edit(7);
            wait(screen, 1.0);
            save(&format!("{size}-{light}-edit"))?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            form.invoke_ask_to_remove(7);
            screen.settle();
            save(&format!("{size}-{light}-remove"))?;
            app.global::<Shell>().set_dialog(DialogKind::None);
        }
    }
    Ok(())
}

/// Makes a filter out of a photo of the gallery and out of the sample photo.
fn filter_editor(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let editor = app.global::<Editor>();
    let ready = || {
        screen.until("the preview", |_| editor.get_state() == TileState::Ready);
        wait(screen, 0.6);
    };
    for (size, width, height) in [
        ("phone", 360, 640),
        ("narrow", 440, 720),
        ("medium", 900, 720),
        ("wide", 1280, 720),
    ] {
        screen.resize(width, height);
        for (night, light) in [(false, "light"), (true, "dark")] {
            app.global::<Theme>().set_night(night);
            app.set_current_section(1);
            screen.settle();
            save(&format!("{size}-{light}-lab"))?;
            editor.invoke_create();
            screen.until("the photos", |_| !editor.get_photos_loading());
            wait(screen, 1.0);
            save(&format!("{size}-{light}-photos"))?;
            editor.invoke_pick_photo(-1, 0);
            ready();
            save(&format!("{size}-{light}-editor"))?;
            editor.get_light().set_row_data(0, 20);
            editor.get_light().set_row_data(1, 35);
            editor.get_light().set_row_data(3, 40);
            editor.get_colour().set_row_data(1, 45);
            editor.get_film().set_row_data(0, true);
            editor.get_lens().set_row_data(2, true);
            editor.invoke_adjusted();
            wait(screen, 0.8);
            save(&format!("{size}-{light}-adjusted"))?;
            for _ in 0..20 {
                screen.scroll(width as f32 - 60.0, height as f32 - 100.0, -120.0);
            }
            wait(screen, 0.5);
            save(&format!("{size}-{light}-end"))?;
            editor.invoke_leave();
            screen.settle();
            save(&format!("{size}-{light}-discard"))?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            editor.invoke_save();
            screen.until("the dialog", |app| {
                app.global::<Shell>().get_dialog() == DialogKind::EditFilter
            });
            wait(screen, 0.6);
            save(&format!("{size}-{light}-name"))?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            editor.invoke_close();
        }
    }
    app.global::<Theme>().set_night(false);
    app.set_current_section(2);
    screen.settle();
    let rows = app.global::<Library>().get_gallery();
    let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
    let card = card.ok_or("the library needs a developed roll")?;
    app.global::<Library>().invoke_open(card.id);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    for (size, width, height) in [("phone", 360, 640), ("wide", 1280, 720)] {
        screen.resize(width, height);
        app.global::<Roll>().invoke_show_photo(1);
        wait(screen, 1.0);
        save(&format!("{size}-viewer"))?;
        app.global::<Viewer>().invoke_close();
    }
    Ok(())
}

/// Edits the photos of a roll in all four parts of the editor.
fn photo_editor(screen: &Screen, only: Option<&str>, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let (editor, viewer) = (app.global::<Editor>(), app.global::<Viewer>());
    app.set_current_section(2);
    screen.settle();
    let rows = app.global::<Library>().get_gallery();
    let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
    let card = card.ok_or("the library needs a developed roll")?;
    app.global::<Library>().invoke_open(card.id);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    for (size, width, height) in [
        ("phone", 360, 640),
        ("narrow", 440, 720),
        ("medium", 900, 720),
        ("wide", 1280, 720),
    ] {
        if only.is_some_and(|only| only != size) {
            continue;
        }
        screen.resize(width, height);
        for (night, light) in [(false, "light"), (true, "dark")] {
            app.global::<Theme>().set_night(night);
            let shot = |name: &str| {
                wait(screen, 0.9);
                save(&format!("{size}-{light}-{name}"))
            };
            app.global::<Roll>().invoke_show_photo(1);
            shot("viewer")?;
            viewer.invoke_edit();
            screen.until("the editor", |_| editor.get_open());
            screen.until("the preview", |_| editor.get_state() == TileState::Ready);
            shot("look")?;
            editor.invoke_pick_tab(1);
            shot("crop-none")?;
            editor.invoke_pick_shape(4);
            shot("crop")?;
            editor.invoke_tilt_photo(-74);
            for _ in 0..8 {
                screen.scroll(width as f32 - 60.0, height as f32 - 130.0, -120.0);
            }
            shot("tilted")?;
            editor.invoke_turn_photo();
            shot("turned")?;
            editor.invoke_reset();
            editor.invoke_pick_shape(4);
            editor.invoke_pick_tab(2);
            editor.set_frame_size(6);
            editor.set_frame_bottom(16);
            editor.invoke_adjusted();
            shot("frame")?;
            editor.invoke_pick_tab(3);
            editor.set_date_on(true);
            editor.set_date_on_frame(true);
            editor.invoke_adjusted();
            shot("date")?;
            for _ in 0..20 {
                screen.scroll(width as f32 - 60.0, height as f32 - 130.0, -120.0);
            }
            shot("date-end")?;
            editor.invoke_copy_edits();
            editor.invoke_paste_pick(0);
            editor.invoke_paste_pick(2);
            shot("paste")?;
            editor.invoke_paste();
            shot("pasted")?;
            editor.invoke_leave();
            shot("leave")?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            editor.invoke_save_as_filter();
            screen.until("the dialog", |app| {
                app.global::<Shell>().get_dialog() == DialogKind::EditFilter
            });
            shot("filter")?;
            app.global::<Shell>().set_dialog(DialogKind::None);
            if size == "wide" && night {
                editor.invoke_save();
                screen.until("the end", |_| !editor.get_open());
                shot("saved")?;
                viewer.invoke_close();
                shot("roll")?;
            } else {
                editor.invoke_close();
                viewer.invoke_close();
            }
        }
    }
    Ok(())
}

/// The picture for the README.
fn editor_cover(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    let editor = app.global::<Editor>();
    screen.resize(1280, 810);
    app.set_current_section(2);
    screen.settle();
    let rows = app.global::<Library>().get_gallery();
    let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
    let card = card.ok_or("the library needs a developed roll")?;
    app.global::<Library>().invoke_open(card.id);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    app.global::<Roll>().invoke_show_photo(1);
    screen.until("the photo", |app| app.global::<Viewer>().get_can_edit());
    app.global::<Viewer>().invoke_edit();
    screen.until("the editor", |_| editor.get_open());
    editor.invoke_pick_tab(1);
    editor.invoke_pick_shape(2);
    wait(screen, 3.0);
    save("editor-crop")?;
    editor.invoke_pick_shape(4);
    editor.set_date_on(true);
    editor.set_date_on_frame(true);
    editor.set_date_size(220);
    editor.set_frame_size(6);
    editor.set_frame_bottom(16);
    editor.set_frame_colour(slint::Color::from_rgb_u8(0xf3, 0xea, 0xd9));
    editor.invoke_adjusted();
    editor.invoke_copy_edits();
    editor.invoke_paste_pick(3);
    editor.invoke_paste();
    app.global::<Shell>().set_message("".into());
    editor.invoke_pick_tab(3);
    wait(screen, 5.0);
    save("editor-date")?;
    editor.invoke_pick_tab(2);
    wait(screen, 2.0);
    save("editor")?;
    editor.invoke_copy_edits();
    wait(screen, 2.0);
    save("editor-paste")
}

/// Before the user adds the filters.
fn without_filters(screen: &Screen, save: Saver) -> Result<(), Box<dyn Error>> {
    let app = &screen.0;
    app.set_current_section(2);
    screen.settle();
    let rows = app.global::<Library>().get_gallery();
    let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
    let card = card.ok_or("the library needs a developed roll")?;
    app.global::<Library>().invoke_open(card.id);
    screen.until("the roll", |app| app.global::<Roll>().get_open());
    app.global::<Roll>().invoke_choose_film();
    for (size, width) in [("narrow", 440), ("wide", 1280)] {
        screen.resize(width, 720);
        wait(screen, 4.0);
        save(&format!("{size}-no-filter"))?;
    }
    let sample = app.global::<Picker>().get_films().row_count() - 1;
    app.global::<Picker>().set_current(i32::try_from(sample)?);
    wait(screen, 1.0);
    save("wide-sample")?;
    app.global::<Picker>().invoke_close();
    app.global::<Roll>().invoke_close();
    app.set_current_section(1);
    screen.settle();
    let waiting = app.global::<Library>().get_lab();
    let mut cards = waiting
        .iter()
        .flat_map(|row| row.cards.iter().collect::<Vec<_>>());
    let card = cards.find(|card| card.can_develop);
    let card = card.ok_or("the library needs a roll in the Lab")?;
    app.global::<Library>().invoke_develop(card.id);
    for (size, width) in [("narrow", 440), ("wide", 1280)] {
        screen.resize(width, 720);
        wait(screen, 0.5);
        save(&format!("{size}-no-filter-lab"))?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let usage = "usage: screens <library copy> <folder> [scale] [camera|one75|chip|motion|themes|settings|pages|no-filters|own-filters|editor|editor-cover|photo-editor [size]]";
    let library = PathBuf::from(arguments.next().ok_or(usage)?);
    let folder = PathBuf::from(arguments.next().ok_or(usage)?);
    let scale: f32 = arguments.next().map_or(Ok(1.0), |scale| scale.parse())?;
    // Parts can run at the same time, each with its own copy of the library.
    let part = arguments.next();
    let size = arguments.next();
    let wanted = |name: &str| part.as_deref().is_none_or(|part| part == name);
    fs::create_dir_all(&folder)?;
    let filters: Arc<dyn FilterStore> = if part.as_deref() == Some("no-filters") {
        Arc::new(FsFilters::new(folder.join("filters")))
    } else if part.as_deref() == Some("own-filters") {
        let filters = FsFilters::new(folder.join("own"));
        if filters.own(&[])?.is_empty() {
            for (file, word) in [
                ("classic", "classic"),
                ("gold", "gold"),
                ("golden_hour", "gold"),
            ] {
                filters.create_folder()?;
                let picture = FakeFilters.find(word)?.ok_or("no such filter")?;
                fs::write(folder.join(format!("own/{file}.png")), picture)?;
            }
            fs::write(
                folder.join("own/golden_hour.json"),
                r#"{"name":"Golden Hour","description":"Warm evenings, soft shadows","author":"Ada","strength":80}"#,
            )?;
            fs::write(folder.join("own/holiday.png"), "not a filter")?;
        }
        Arc::new(filters)
    } else {
        Arc::new(FakeFilters)
    };
    let camera = FakeCamera::start(Behaviour::default())?;
    let store = Arc::new(FsRollStore::new(library));
    let services = Services {
        store: store.clone(),
        codec: Arc::new(JpegCodec),
        filters,
        fonts: Arc::new(FsFonts::new(folder.join("fonts"))),
        thumbnails: Arc::new(FsThumbnailCache::new(folder.join("cache"))),
        trash: Arc::new(RecycleBin),
        folders: Arc::new(WindowsFolderPicker),
        exporter: Arc::new(FsExporter),
        gallery: None,
        share_sheet: Arc::new(WindowsShareSheet::new(folder.join("shared"))),
        settings: Arc::new(FsSettings::new(folder.join("settings.json"))),
        notifier: Arc::new(FakeNotifier::default()),
        camera: CameraServices {
            bluetooth: Arc::new(camera.clone()),
            web: Arc::new(HttpCamera::at(camera.address())),
            wifi: Some(Arc::new(camera.clone())),
            clock: Arc::new(SystemClock::new().ok_or("no clock")?),
            tokens: Arc::new(MemoryTokens::default()),
            new_tokens: Arc::new(FakeTokens::default()),
            networks: Arc::new(MemoryNetworks::default()),
        },
    };

    let screen = Screen::open(&services, 1280, 720, scale);
    let app = &screen.0;
    let save = |name: &str| save(&screen, &folder.join(format!("{name}.png")));
    screen.until("the library", |app| !app.global::<Library>().get_loading());
    // The real one may contain the name of the user.
    app.global::<Preferences>()
        .set_photo_folder(r"C:\Users\You\Pictures\OpenFlashback".into());
    app.global::<Preferences>()
        .set_filter_folder(r"C:\Users\You\Documents\OpenFlashback\filters".into());
    if wanted("camera") {
        camera_pages(&screen, &camera, &save)?;
    }
    if wanted("one75") {
        one75(&screen, &camera, &save)?;
    }
    if wanted("chip") {
        navigation(&screen, &save)?;
    }
    if wanted("motion") {
        motion(&screen, &save)?;
    }
    if wanted("themes") {
        themes(&screen, &save)?;
    }
    if wanted("settings") {
        settings(&screen, &store, &save)?;
    }
    if part.as_deref() == Some("no-filters") {
        return without_filters(&screen, &save);
    }
    if part.as_deref() == Some("own-filters") {
        return own_filters(&screen, &save);
    }
    if part.as_deref() == Some("editor") {
        return filter_editor(&screen, &save);
    }
    if part.as_deref() == Some("editor-cover") {
        return editor_cover(&screen, &save);
    }
    if part.as_deref() == Some("photo-editor") {
        return photo_editor(&screen, size.as_deref(), &save);
    }
    if !wanted("pages") {
        return Ok(());
    }

    for (size, width, height) in [
        ("phone", 360, 640),
        ("narrow", 440, 720),
        ("medium", 900, 720),
        ("wide", 1280, 720),
    ] {
        screen.resize(width, height);
        for (section, name) in ["camera", "lab", "gallery", "settings"].iter().enumerate() {
            app.set_current_section(i32::try_from(section)?);
            screen.settle();
            save(&format!("{size}-{name}"))?;
        }

        app.set_current_section(2);
        screen.settle();
        let rows = app.global::<Library>().get_gallery();
        let card = rows.row_data(0).and_then(|row| row.cards.row_data(0));
        let card = card.ok_or("the library needs a developed roll")?;
        let shell = app.global::<Shell>();
        shell.set_dialog_roll(card.clone());
        for (kind, name) in [
            (DialogKind::DeleteRoll, "delete"),
            (DialogKind::RenameRoll, "rename"),
            (DialogKind::ExportRoll, "export"),
        ] {
            shell.set_dialog(kind);
            screen.settle();
            save(&format!("{size}-{name}"))?;
            screen.press(Key::Escape);
        }

        app.global::<Library>().invoke_open(card.id);
        screen.until("the roll", |app| app.global::<Roll>().get_open());
        screen.settle();
        screen.press(Key::RightArrow);
        save(&format!("{size}-roll"))?;
        let roll = app.global::<Roll>();
        roll.invoke_start_sharing();
        for photo in [1, 2, 4] {
            roll.invoke_pick(photo);
        }
        roll.set_zip(size == "wide");
        for step in 1..=5 {
            wait(&screen, 0.03);
            save(&format!("{size}-morph{step}"))?;
        }
        screen.settle();
        save(&format!("{size}-share"))?;
        roll.invoke_stop_sharing();
        screen.press(Key::End);
        screen.settle();
        save(&format!("{size}-roll-end"))?;
        app.global::<Roll>().invoke_choose_film();
        screen.settle();
        save(&format!("{size}-picker"))?;
        app.global::<Picker>().invoke_close();
        app.global::<Roll>().invoke_show_photo(1);
        screen.settle();
        save(&format!("{size}-viewer"))?;
        screen.press("+");
        screen.press("+");
        screen.press("+");
        screen.press("+");
        save(&format!("{size}-zoom-first"))?;
        screen.settle();
        save(&format!("{size}-zoom"))?;
        app.global::<Viewer>().invoke_close();
        app.global::<Roll>().invoke_close();
    }

    app.set_current_section(1);
    screen.settle();
    let waiting = app.global::<Library>().get_lab();
    let mut cards = waiting
        .iter()
        .flat_map(|row| row.cards.iter().collect::<Vec<_>>());
    if let Some(card) = cards.find(|card| card.can_develop) {
        app.global::<Library>().invoke_develop(card.id);
        screen.until("developing", |app| {
            app.global::<Developing>().get_done() > 0
        });
        save("wide-developing")?;
        app.global::<Developing>().invoke_cancel();
        screen.until("cancelling", |app| {
            !app.global::<Developing>().get_running()
        });
        save("wide-cancelled")?;
    }
    Ok(())
}

fn save(screen: &Screen, path: &Path) -> Result<(), Box<dyn Error>> {
    let pixels = screen.draw();
    let file = BufWriter::new(File::create(path)?);
    let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(pixels.as_bytes())?;
    Ok(())
}
