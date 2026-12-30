//! The engine with the real storage and JPEG code, on a temporary library.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of a test may panic"
)]

mod setup;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_adapters::fake::FakeFilters;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_core::app::{App, Command, Event, Outcome, RollSummary};
use flashback_core::film::Film;
use flashback_core::library::{DEVELOPING_TIME, start_waiting};
use flashback_core::messages::{Notice, Problem, Task};
use flashback_core::pictures::{Pictures, Ready, Request, Shape, Source, Zoom};
use flashback_ports::clock::Clock as _;
use flashback_ports::filters::FilterStore as _;
use flashback_ports::image::{ImageCodec as _, Picture};
use flashback_ports::library::{RollFolder, RollId, RollStore as _};
use flashback_ports::notifier::Reminder;
use flashback_ports::settings::Settings;
use setup::{Setup, golden, setup};

fn start(setup: &Setup) -> (App, mpsc::Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    (app, events)
}

/// Waits for the first event that `pick` accepts.
fn wait<T>(events: &mpsc::Receiver<Event>, mut pick: impl FnMut(Event) -> Option<T>) -> T {
    loop {
        let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
        if let Some(found) = pick(event) {
            return found;
        }
    }
}

fn library(events: &mpsc::Receiver<Event>) -> Vec<RollSummary> {
    wait(events, |event| match event {
        Event::Library(rolls) => Some(rolls),
        _ => None,
    })
}

fn outcome(events: &mpsc::Receiver<Event>) -> Outcome {
    wait(events, |event| match event {
        Event::Developed { outcome, .. } => Some(outcome),
        _ => None,
    })
}

fn notice(events: &mpsc::Receiver<Event>) -> Notice {
    wait(events, |event| match event {
        Event::Notice(notice) => Some(notice),
        _ => None,
    })
}

#[test]
fn a_roll_goes_from_the_lab_to_the_gallery() {
    let setup = setup();
    let old = setup.add_roll(1, 1);
    let id = setup.add_roll(2, 5);
    let (app, events) = start(&setup);

    app.send(Command::Refresh);
    let rolls = library(&events);
    assert_eq!(
        rolls.iter().map(|roll| &roll.id).collect::<Vec<_>>(),
        [&id, &old]
    );
    assert_eq!(
        (&*rolls[0].title, rolls[0].film.as_deref()),
        ("#roll-123456789", Some("Gold"))
    );
    let date = rolls[0].date;
    assert_eq!((date.day, date.month, date.year), (2, 8, 2026));
    assert_eq!(rolls[0].photos, 5);
    assert!(!rolls[0].developed && rolls[0].previews.is_empty());

    app.send(Command::Develop(id.clone(), None));
    let mut progress = Vec::new();
    let rolls = wait(&events, |event| match event {
        Event::Developing { done, total } => {
            progress.push((done, total));
            None
        }
        Event::Library(rolls) => Some(rolls),
        _ => None,
    });
    assert_eq!(progress, (0..=5).map(|done| (done, 5)).collect::<Vec<_>>());
    assert!(rolls[0].developed && !rolls[1].developed);
    assert_eq!(rolls[0].developed_with.as_deref(), Some("Gold"));
    assert_eq!(rolls[1].developed_with, None);
    let previews: Vec<_> = rolls[0]
        .previews
        .iter()
        .map(|p| p.file_name().unwrap())
        .collect();
    assert_eq!(previews, ["1.jpg", "2.jpg", "3.jpg"]);
    assert_eq!(outcome(&events), Outcome::Done(Film::Gold));

    let roll = setup.roll(&id);
    assert_eq!(roll.developed_film.as_deref(), Some("#flashbackgold"));
    let path = PathBuf::from(&roll.frames[4].developed["flashbackgold"]);
    assert_eq!(
        path,
        setup
            .store
            .file_path(&id, RollFolder::Dev, "5.jpg")
            .unwrap()
    );
    assert!(path.is_file());
}

#[test]
fn developing_again_replaces_the_photos() {
    let setup = setup();
    let id = setup.add_roll(1, 3);
    let (app, events) = start(&setup);
    app.send(Command::Develop(id.clone(), Some(Film::Cine)));
    assert_eq!(outcome(&events), Outcome::Done(Film::Cine));
    let first = setup
        .store
        .file_path(&id, RollFolder::Dev, "1.jpg")
        .unwrap();
    let (cine, untouched) = (fs::read(&first).unwrap(), "holiday notes.txt");
    fs::write(
        setup.store.roll_dir(&id).join("Developed").join(untouched),
        "mine",
    )
    .unwrap();
    // The original of the second photo gets lost.
    fs::remove_file(setup.jpg(&id, 2)).unwrap();

    app.send(Command::Develop(id.clone(), Some(Film::Mono)));
    assert_eq!(outcome(&events), Outcome::Done(Film::Mono));
    assert!(fs::read(&first).unwrap() != cine);
    assert_eq!(
        setup.developed_files(&id),
        ["1.jpg", "2.jpg", "3.jpg", untouched]
    );
    let roll = setup.roll(&id);
    assert_eq!(
        roll.frames[0].developed.keys().collect::<Vec<_>>(),
        ["flashbackmono"]
    );
    assert_eq!(
        roll.frames[1].developed.keys().collect::<Vec<_>>(),
        ["flashbackcine"]
    );
}

#[test]
fn a_filter_can_be_added_while_the_app_runs() {
    let mut setup = setup();
    let id = setup.add_roll(1, 2);
    let folder = setup.folder.path().join("filters");
    setup.services.filters = Arc::new(FsFilters::new(folder.clone()));
    let (app, events) = start(&setup);
    let develop = |film| {
        app.send(Command::Develop(id.clone(), Some(film)));
        outcome(&events)
    };
    let missing = |film| Outcome::Failed(Problem::FilterMissing(film));
    assert_eq!(develop(Film::Gold), missing(Film::Gold));
    assert!(!setup.roll(&id).developed);
    // Nobody asked for a certain film, so there is something to see at once.
    app.send(Command::Develop(id.clone(), None));
    assert_eq!(outcome(&events), Outcome::DoneWithSample(Film::Gold));
    assert_eq!(setup.roll(&id).developed_film.as_deref(), Some("#sample"));
    assert_eq!(
        setup.roll(&id).film_type_name.as_deref(),
        Some("#flashbackgold")
    );

    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Gold.png"), "not a picture").unwrap();
    let unusable = Outcome::Failed(Problem::FilterUnusable(Film::Gold));
    assert_eq!(develop(Film::Gold), unusable);

    let beta = FakeFilters.find("beta").unwrap().unwrap();
    fs::write(folder.join("Flashback Beta.lut.png"), beta).unwrap();
    assert_eq!(develop(Film::Beta), Outcome::Done(Film::Beta));
    assert_eq!(develop(Film::Mono), Outcome::Done(Film::Mono));
    assert_eq!(develop(Film::Cine), missing(Film::Cine));
    assert_eq!(setup.developed_files(&id), ["1.jpg", "2.jpg"]);
}

#[test]
fn a_damaged_photo_changes_nothing() {
    let setup = setup();
    let id = setup.add_roll(1, 6);
    let (app, events) = start(&setup);
    app.send(Command::Develop(id.clone(), Some(Film::Gold)));
    assert_eq!(outcome(&events), Outcome::Done(Film::Gold));
    let first = setup
        .store
        .file_path(&id, RollFolder::Dev, "1.jpg")
        .unwrap();
    let (gold, roll) = (fs::read(&first).unwrap(), setup.roll(&id));

    fs::write(setup.jpg(&id, 6), "not a photo").unwrap();
    app.send(Command::Develop(id.clone(), Some(Film::Mono)));
    let Outcome::Failed(reason) = outcome(&events) else {
        panic!("it must fail")
    };
    assert!(
        matches!(&reason, Problem::BadPhoto { name, .. } if name == "6.jpg"),
        "{reason:?}"
    );
    assert_eq!(
        setup.developed_files(&id).len(),
        6,
        "nothing unfinished stays behind"
    );
    assert!(fs::read(&first).unwrap() == gold);
    assert_eq!(setup.roll(&id), roll);
}

#[test]
fn cancelling_or_closing_changes_nothing() {
    let setup = setup();
    let id = setup.add_roll(1, 60);
    let before = setup.roll(&id);
    let (app, events) = start(&setup);
    app.send(Command::Develop(id.clone(), None));
    wait(&events, |event| {
        matches!(event, Event::Developing { done: 2, .. }).then_some(())
    });
    app.send(Command::CancelDeveloping);
    assert_eq!(outcome(&events), Outcome::Cancelled);
    assert!(setup.developed_files(&id).is_empty());

    app.send(Command::Develop(id.clone(), None));
    wait(&events, |event| {
        matches!(event, Event::Developing { done: 2, .. }).then_some(())
    });
    drop(app);
    assert!(setup.developed_files(&id).is_empty());
    assert_eq!(setup.roll(&id), before);
}

#[test]
fn a_roll_without_photos_cannot_be_developed() {
    let setup = setup();
    let empty = setup.add_roll(1, 0);
    let missing = setup.add_roll(2, 1);
    fs::remove_file(setup.jpg(&missing, 1)).unwrap();
    let (app, events) = start(&setup);
    for id in [empty, missing] {
        app.send(Command::Develop(id.clone(), None));
        assert!(matches!(outcome(&events), Outcome::Failed(_)));
        assert!(!setup.roll(&id).developed);
    }
}

#[test]
fn renaming_and_deleting() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let other = setup.add_roll(2, 1);
    let (app, events) = start(&setup);
    app.send(Command::Rename(id.clone(), "  Beach ".to_owned()));
    assert_eq!(library(&events)[1].title, "Beach");
    assert_eq!(setup.roll(&id).name.as_deref(), Some("Beach"));

    app.send(Command::Delete(id.clone()));
    assert_eq!(notice(&events), Notice::Recycled);
    let left = library(&events);
    assert_eq!(
        left.iter().map(|roll| &roll.id).collect::<Vec<_>>(),
        [&other]
    );
    assert!(!setup.store.roll_dir(&id).exists());

    app.send(Command::Open(id));
    assert_eq!(notice(&events), Notice::RollGone);
}

#[test]
fn an_open_roll_shows_the_best_version_of_each_photo() {
    let setup = setup();
    let id = setup.add_roll(1, 3);
    let dev = |name: &str| setup.store.file_path(&id, RollFolder::Dev, name).unwrap();
    let mut roll = setup.roll(&id);
    // Recorded on another computer, but the file was copied along.
    let recorded = r"D:\old\rolls\dev\1.jpg".to_owned();
    roll.frames[0]
        .developed
        .insert("flashbackgold".to_owned(), recorded);
    roll.frames[0].dng_downloaded = true;
    setup.store.save(&id, &roll).unwrap();
    fs::write(dev("1.jpg"), "").unwrap();
    fs::remove_file(setup.jpg(&id, 3)).unwrap();

    let (app, events) = start(&setup);
    app.send(Command::Open(id.clone()));
    let details = wait(&events, |event| match event {
        Event::Opened(details) => Some(details),
        _ => None,
    });
    assert_eq!(details.film, Some(Film::Gold));
    let photos: Vec<_> = details
        .photos
        .into_iter()
        .map(|p| (p.path, p.raw))
        .collect();
    let original = setup.jpg(&id, 2);
    assert_eq!(
        photos,
        [
            (Some(dev("1.jpg")), true),
            (Some(original), false),
            (None, false)
        ]
    );
}

#[test]
fn damaged_rolls_are_mentioned_once() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    fs::write(setup.store.roll_dir(&id).join("roll.json"), "{").unwrap();
    let (app, events) = start(&setup);
    app.send(Command::Refresh);
    assert!(library(&events).is_empty());
    assert_eq!(notice(&events), Notice::UnreadableRolls(1));
    app.send(Command::Refresh);
    app.send(Command::Open(id));
    assert!(matches!(
        notice(&events),
        Notice::Failed(Task::ReadRoll, Problem::Damaged { .. })
    ));
}

#[test]
fn pictures_have_exactly_the_requested_size() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let path = setup.jpg(&id, 1);
    let (sender, ready) = mpsc::channel();
    let pictures = Pictures::start(&setup.services, move |picture| {
        let _ = sender.send(picture);
    });
    let get = |path: &Path, shape| {
        let source = Source::Photo {
            path: path.to_owned(),
            version: 0,
        };
        assert_eq!(pictures.request(Request { source, shape }), None);
        match ready.recv_timeout(Duration::from_secs(20)).unwrap() {
            Ready::Picture(request, picture) => {
                assert_eq!(request.shape, shape);
                picture.map(|picture| (picture.width, picture.height))
            }
            Ready::Zoom(..) => panic!("nobody asked to zoom"),
        }
    };
    assert_eq!(get(&path, Shape::Square(90)), Some((90, 90)));
    assert_eq!(
        fs::read_dir(setup.folder.path().join("cache"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(get(&path, Shape::Square(300)), Some((300, 300)));
    // The scene is 215 x 149.
    assert_eq!(get(&path, Shape::Fit(430, 1000)), Some((430, 298)));
    assert_eq!(get(&path, Shape::Fit(1000, 75)), Some((108, 75)));
    assert_eq!(get(Path::new("missing.jpg"), Shape::Square(90)), None);

    pictures.zoom(Some(Zoom {
        path: path.clone(),
        left: 0.5,
        top: 0.5,
        width: 0.25,
        height: 0.25,
        pixels: (400, 300),
    }));
    let Ready::Zoom(_, part) = ready.recv_timeout(Duration::from_secs(20)).unwrap() else {
        panic!("only a zoom was requested")
    };
    assert_eq!((part.width, part.height), (400, 300));
    let whole = JpegCodec.decode(&golden("scene1.jpg"), None).unwrap();
    // The middle of the part is at 62.5 % of the photo.
    let at = |picture: &flashback_ports::image::Picture, x: f64, y: f64| {
        let (x, y) = (x * f64::from(picture.width), y * f64::from(picture.height));
        let start = (y as usize * picture.width as usize + x as usize) * 3;
        [0, 1, 2].map(|channel| i32::from(picture.rgb[start + channel]))
    };
    let (expected, found) = (at(&whole, 0.625, 0.625), at(&part, 0.5, 0.5));
    assert!(
        expected.iter().zip(found).all(|(a, b)| (a - b).abs() < 25),
        "{expected:?} {found:?}"
    );
}

#[test]
fn exporting_a_roll() {
    let setup = setup();
    let id = setup.add_roll(1, 3);
    let (app, events) = start(&setup);
    app.send(Command::Rename(id.clone(), "Beach: day 1".to_owned()));
    app.send(Command::Develop(id.clone(), None));
    assert!(matches!(outcome(&events), Outcome::Done { .. }));
    let files = |folder: &Path| -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let ended = || {
        wait(&events, |event| {
            matches!(event, Event::ExportEnded).then_some(())
        });
    };

    let export = |originals| Command::Export {
        id: id.clone(),
        originals,
        title: String::new(),
    };

    // The dialog was closed without choosing: nothing happens.
    app.send(export(true));
    ended();
    let chosen = setup.folder.path().join("exports");
    fs::create_dir(&chosen).unwrap();
    let target = chosen.join("Beach_day_1");

    app.send(export(false));
    let first = wait(&events, |event| match event {
        Event::Exporting { done, total } => Some((done, total)),
        _ => None,
    });
    assert_eq!(first, (0, 3));
    let exported = |originals| Notice::Exported {
        photos: 3,
        originals,
        folder: target.clone(),
    };
    assert_eq!(notice(&events), exported(0));
    assert_eq!(files(&target), setup.developed_files(&id));
    let developed = setup.store.roll_dir(&id).join("Developed");
    for name in setup.developed_files(&id) {
        assert_eq!(
            fs::read(target.join(&name)).unwrap(),
            fs::read(developed.join(&name)).unwrap()
        );
    }

    app.send(export(true));
    ended();
    assert_eq!(notice(&events), exported(3));
    assert!(files(&target).contains(&"Beach_day_1_originals.zip".to_owned()));
}

#[test]
fn rolls_are_saved_to_the_gallery_of_a_phone() {
    let setup = setup();
    let (first, second) = (setup.add_roll(1, 2), setup.add_roll(2, 1));
    let (app, events) = start(&setup);
    for id in [&first, &second] {
        app.send(Command::Develop(id.clone(), None));
        assert_eq!(outcome(&events), Outcome::Done(Film::Gold));
    }
    let save = |id: &RollId| {
        app.send(Command::SaveToGallery(id.clone()));
        notice(&events)
    };
    assert_eq!(save(&first), Notice::SavedToGallery(2));
    assert_eq!(save(&second), Notice::SavedToGallery(1));
    // The same names again.
    assert_eq!(save(&first), Notice::SavedToGallery(2));

    let gallery = setup.folder.path().join("gallery");
    let mut names: Vec<_> = fs::read_dir(&gallery)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let expected = [(&first, "1.jpg"), (&first, "2.jpg"), (&second, "1.jpg")];
    assert_eq!(names, expected.map(|(id, name)| format!("{id}-{name}")));
    let developed = setup.store.roll_dir(&first).join("Developed");
    assert_eq!(
        fs::read(gallery.join(&names[0])).unwrap(),
        fs::read(developed.join("1.jpg")).unwrap()
    );
}

#[test]
fn photos_get_ready_for_other_apps() {
    let setup = setup();
    let id = setup.add_roll(1, 3);
    let (app, events) = start(&setup);
    app.send(Command::Develop(id.clone(), None));
    assert_eq!(outcome(&events), Outcome::Done(Film::Gold));
    let developed = setup.store.roll_dir(&id).join("Developed");
    let share = |photos: &[usize], zip| {
        app.send(Command::Share {
            id: id.clone(),
            photos: photos.to_vec(),
            zip,
        });
    };
    let shared = || {
        wait(&events, |event| match event {
            Event::Share { title, files } => Some((title, files)),
            _ => None,
        })
    };

    // Single photos stay where they are.
    share(&[0, 2], false);
    let (title, files) = shared();
    assert_eq!(title, "#roll-123456789");
    assert_eq!(files, ["1.jpg", "3.jpg"].map(|name| developed.join(name)));

    share(&[0, 1, 2], true);
    let (_, files) = shared();
    let zip = setup.folder.path().join("shared").join("SN123456789.zip");
    assert_eq!(files, [zip.as_path()]);
    let photos = fs::metadata(developed.join("1.jpg")).unwrap().len();
    assert!(fs::metadata(&zip).unwrap().len() > 3 * photos);

    // A photo that does not exist is no reason to crash.
    share(&[7], true);
    assert_eq!(notice(&events), Notice::PhotosMissing);
}

/// Seconds of a clock in a test until a roll that has just arrived is ready.
const DAY: Duration = Duration::from_secs(DEVELOPING_TIME);

fn let_wait(setup: &Setup, id: &RollId) {
    let mut roll = setup.roll(id);
    start_waiting(&mut roll, setup.clock.unix());
    setup.store.save(id, &roll).unwrap();
}

#[test]
fn a_waiting_roll_cannot_be_developed_yet() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let_wait(&setup, &id);
    let (app, events) = start(&setup);
    app.send(Command::Refresh);
    assert_eq!(library(&events)[0].hours_left, Some(24));
    app.send(Command::Develop(id.clone(), None));
    assert_eq!(notice(&events), Notice::RollWaiting);

    setup.clock.sleep(DAY / 2);
    app.send(Command::Refresh);
    assert_eq!(library(&events)[0].hours_left, Some(12));

    // From here on nobody asks: the engine looks at the clock by itself.
    setup.clock.sleep(DAY / 2 - Duration::from_secs(3));
    app.send(Command::Refresh);
    assert_eq!(library(&events)[0].hours_left, Some(1));
    assert_eq!(library(&events)[0].hours_left, None);
    app.send(Command::Develop(id.clone(), None));
    assert_eq!(outcome(&events), Outcome::Done(Film::Gold));
    assert_eq!(setup.roll(&id).ready_at, None);
}

#[test]
fn waiting_rolls_can_be_released_early() {
    let setup = setup();
    let waiting = [setup.add_roll(1, 1), setup.add_roll(2, 1)];
    setup.add_roll(3, 1);
    waiting.iter().for_each(|id| let_wait(&setup, id));
    let (app, events) = start(&setup);
    app.send(Command::SetReminderText("Ready.".to_owned()));
    app.send(Command::SaveSettings(Settings {
        film_mode: true,
        notify: true,
        ..Settings::default()
    }));
    settle(&app, &events);
    let planned = &setup.notifier.planned;
    let reminders = || planned.lock().unwrap().as_ref().map(Vec::len);
    assert_eq!(reminders(), Some(2));

    app.send(Command::ReleaseRolls);
    assert_eq!(notice(&events), Notice::RollsReleased(2));
    let rolls = library(&events);
    assert!(rolls.iter().all(|roll| roll.hours_left.is_none()));
    assert!(rolls.iter().all(|roll| !roll.developed), "still in the Lab");
    settle(&app, &events);
    assert_eq!(reminders(), Some(0), "nothing is left to remind of");
    for id in &waiting {
        assert_eq!(setup.roll(id).ready_at, None);
    }
    app.send(Command::Develop(waiting[0].clone(), None));
    assert!(matches!(outcome(&events), Outcome::Done(_)));

    app.send(Command::ReleaseRolls);
    let seen = settle(&app, &events);
    let released = |event: &Event| matches!(event, Event::Notice(Notice::RollsReleased(_)));
    assert!(!seen.iter().any(released), "nobody was waiting");
}

/// Every command before this one has been handled.
fn settle(app: &App, events: &mpsc::Receiver<Event>) -> Vec<Event> {
    app.send(Command::Open(RollId::new("no such roll").unwrap()));
    let mut seen = Vec::new();
    wait(events, |event| {
        let last = event == Event::Notice(Notice::RollGone);
        seen.push(event);
        last.then_some(())
    });
    seen
}

#[test]
fn reminders_follow_the_waiting_rolls() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    setup.add_roll(2, 1);
    let_wait(&setup, &id);
    let ready_at = setup.roll(&id).ready_at.unwrap();
    let planned = || setup.notifier.planned.lock().unwrap().clone();
    let (app, events) = start(&setup);
    app.send(Command::SetReminderText("Ready.".to_owned()));
    app.send(Command::Refresh);
    settle(&app, &events);
    assert_eq!(planned(), None, "it is off at first");

    let on = Settings {
        notify: true,
        ..Settings::default()
    };
    let reminder = |title: &str| Reminder {
        at: ready_at,
        title: title.to_owned(),
        text: "Ready.".to_owned(),
    };
    app.send(Command::SaveSettings(on));
    settle(&app, &events);
    assert_eq!(planned(), Some(vec![reminder("#roll-123456789")]));
    app.send(Command::Rename(id.clone(), "Summer".to_owned()));
    settle(&app, &events);
    assert_eq!(planned(), Some(vec![reminder("Summer")]));

    // Windows is showing it right now, so it must not be taken back.
    setup.clock.sleep(DAY);
    app.send(Command::Refresh);
    settle(&app, &events);
    assert_eq!(planned(), Some(vec![reminder("Summer")]));

    let_wait(&setup, &id);
    app.send(Command::Refresh);
    settle(&app, &events);
    assert!(planned().unwrap()[0].at > ready_at);
    app.send(Command::Delete(id));
    settle(&app, &events);
    assert_eq!(planned(), Some(Vec::new()));
    app.send(Command::SaveSettings(Settings::default()));
    settle(&app, &events);
    assert_eq!(planned(), None);
}

#[test]
fn blocked_notifications_are_reported_when_turned_on() {
    let setup = setup();
    setup.notifier.blocked.store(true, Ordering::Relaxed);
    let (app, events) = start(&setup);
    app.send(Command::Refresh);
    let on = Settings {
        notify: true,
        ..Settings::default()
    };
    app.send(Command::SaveSettings(on.clone()));
    app.send(Command::SaveSettings(Settings { dark: true, ..on }));
    let seen = settle(&app, &events);
    let blocked = Notice::Failed(Task::Notify, Problem::NotificationsOff);
    let reports = seen
        .iter()
        .filter(|event| **event == Event::Notice(blocked.clone()));
    assert_eq!(reports.count(), 1);
}

#[test]
fn the_date_is_printed_only_if_wanted() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let grey = Picture {
        width: 1600,
        height: 1200,
        rgb: vec![90; 1600 * 1200 * 3],
    };
    fs::write(setup.jpg(&id, 1), JpegCodec.encode(&grey).unwrap()).unwrap();
    let (app, events) = start(&setup);
    // Pixels that are much redder than the rest, and where they are.
    let printed = |date_stamp| {
        app.send(Command::SaveSettings(Settings {
            date_stamp,
            ..Settings::default()
        }));
        app.send(Command::Develop(id.clone(), Some(Film::Classic)));
        assert_eq!(outcome(&events), Outcome::Done(Film::Classic));
        let path = setup.store.roll_dir(&id).join("Developed").join("1.jpg");
        let photo = JpegCodec.decode(&fs::read(path).unwrap(), None).unwrap();
        let pixels = photo.rgb.chunks(3).enumerate();
        let red = pixels.filter(|(_, pixel)| pixel[0].saturating_sub(pixel[2]) > 90);
        red.map(|(index, _)| (index % 1600, index / 1600))
            .collect::<Vec<_>>()
    };
    assert_eq!(printed(false), []);
    let places = printed(true);
    assert!(places.len() > 100, "{}", places.len());
    let corner = |&(x, y): &(usize, usize)| (1420..1530).contains(&x) && (1135..1170).contains(&y);
    assert!(places.iter().all(corner), "{places:?}");
    assert_eq!(printed(false), []);
}

#[test]
fn another_photo_folder_keeps_the_older_rolls() {
    let setup = setup();
    let id = setup.add_roll(1, 1);
    let old = setup.folder.path().join("rolls");
    let chosen = setup.folder.path().join("exports");
    let folder = |events: &mpsc::Receiver<Event>| {
        wait(events, |event| match event {
            Event::PhotoFolder(folder) => Some(folder),
            _ => None,
        })
    };
    let (app, events) = start(&setup);
    assert_eq!(folder(&events), old);
    app.send(Command::Refresh);
    let before = library(&events);

    // The user closes the question.
    app.send(Command::ChoosePhotoFolder("Where?".to_owned()));
    settle(&app, &events);
    assert_eq!(setup.store.folder(), old);

    fs::create_dir(&chosen).unwrap();
    // Ignored while the first question is still being closed.
    while setup.store.folder() == old {
        app.send(Command::ChoosePhotoFolder("Where?".to_owned()));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(folder(&events), chosen);
    let notice = wait(&events, |event| match event {
        Event::Notice(notice) => Some(notice),
        _ => None,
    });
    assert_eq!(notice, Notice::PhotoFolder(chosen.clone()));
    let new = setup.add_roll(2, 1);
    assert!(setup.store.roll_dir(&new).starts_with(&chosen));
    app.send(Command::Refresh);
    let rolls = library(&events);
    assert_eq!((rolls.len(), &rolls[1]), (2, &before[0]));
    assert!(setup.store.roll_dir(&id).starts_with(&old));

    // Other settings do not touch it, and it is still known the next time.
    app.send(Command::SaveSettings(Settings::default()));
    settle(&app, &events);
    drop(app);
    let store = Arc::new(FsRollStore::new(old.clone()));
    let mut services = setup.services.clone();
    services.store = store.clone();
    let (sender, events) = mpsc::channel();
    let app = App::start(services, move |event| {
        let _ = sender.send(event);
    });
    assert_eq!(folder(&events), chosen);
    app.send(Command::Refresh);
    assert_eq!(library(&events).len(), 2);
}
