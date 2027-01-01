//! Photos of a roll with a look, a crop, a frame and a date of their own.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of a test may panic"
)]

mod setup;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_adapters::fake::FakeFilters;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::jpeg::JpegCodec;
use flashback_core::app::{App, Command, Event, Outcome, Photo, Workspace};
use flashback_core::edit::crop::{shaped, tilted};
use flashback_core::edit::turned;
use flashback_core::film::Film;
use flashback_core::messages::{Notice, Problem, Task};
use flashback_ports::edits::{
    Border, Colour, Corner, Crop, CropShape, DateFormat, DateStamp, DateStyle, Edits, Ratio, Turn,
};
use flashback_ports::filters::FilterStore as _;
use flashback_ports::image::ImageCodec as _;
use flashback_ports::library::{RollId, RollStore as _};
use setup::{Setup, setup};

const SQUARES: &[u8] = include_bytes!("../../core/tests/data/squares.ttf");

struct Running {
    setup: Setup,
    id: RollId,
    app: App,
    events: mpsc::Receiver<Event>,
}

/// A developed roll with two photos.
fn start() -> Running {
    let mut setup = setup();
    let filters = setup.folder.path().join("filters");
    fs::create_dir(&filters).unwrap();
    for name in ["gold", "classic"] {
        let filter = FakeFilters.find(name).unwrap().unwrap();
        fs::write(filters.join(format!("{name}.png")), filter).unwrap();
    }
    setup.services.filters = Arc::new(FsFilters::new(filters));
    let id = setup.add_roll(1, 2);
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    let running = Running {
        setup,
        id,
        app,
        events,
    };
    running.develop(None);
    running
}

fn frame() -> Border {
    Border {
        size: 10,
        bottom: 20,
        colour: Colour([0xf3, 0xea, 0xd9]),
    }
}

impl Running {
    /// Waits for the first event that `pick` accepts.
    fn wait<T>(&self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(20)).unwrap();
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    fn develop(&self, film: Option<Film>) {
        self.app.send(Command::Develop(self.id.clone(), film));
        let outcome = self.wait(|event| match event {
            Event::Developed { outcome, .. } => Some(outcome),
            _ => None,
        });
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    }

    fn workspace(&self) -> Workspace {
        self.app.send(Command::Edit(self.id.clone()));
        self.wait(|event| match event {
            Event::Editing(workspace) => Some(workspace),
            _ => None,
        })
    }

    fn save(&self, photos: Vec<(usize, Edits)>) -> Outcome {
        let id = self.id.clone();
        self.app.send(Command::SaveEdits { id, photos });
        self.wait(|event| match event {
            Event::EditsSaved { outcome, .. } => Some(outcome),
            _ => None,
        })
    }

    fn notice(&self) -> Notice {
        self.wait(|event| match event {
            Event::Notice(notice) => Some(notice),
            _ => None,
        })
    }

    fn photos(&self) -> Vec<Photo> {
        self.app.send(Command::Open(self.id.clone()));
        self.wait(|event| match event {
            Event::Opened(details) => Some(details.photos),
            _ => None,
        })
    }

    /// The developed file of a photo.
    fn file(&self, number: usize) -> Vec<u8> {
        fs::read(self.photos()[number].path.clone().unwrap()).unwrap()
    }

    fn originals(&self) -> [Vec<u8>; 2] {
        [1, 2].map(|number| fs::read(self.setup.jpg(&self.id, number)).unwrap())
    }
}

fn size(photo: &[u8]) -> (u32, u32) {
    JpegCodec.size(photo).unwrap()
}

/// A square in the middle.
fn square(photo: (u32, u32)) -> Crop {
    let shape = CropShape::Ratio(Ratio(1, 1));
    shaped(&Crop::default(), shape, None, photo)
}

#[test]
fn a_photo_can_be_turned_and_tilted() {
    let running = start();
    let originals = running.originals();
    let before = JpegCodec.decode(&running.file(0), None).unwrap();
    let (width, height) = (before.width, before.height);
    let upright = Crop {
        turn: Turn {
            quarters: 1,
            tilt: 0,
        },
        ..Crop::default()
    };
    let save = |crop: Crop| {
        let edits = Edits {
            crop: Some(crop),
            ..Edits::default()
        };
        let outcome = running.save(vec![(0, edits.clone())]);
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
        let photo = &running.workspace().photos[0];
        assert_eq!(photo.saved.edits(&photo.plain), edits);
        JpegCodec.decode(&running.file(0), None).unwrap()
    };

    let once = save(upright);
    assert_eq!((once.width, once.height), (height, width));
    let wanted = turned(&before, upright.turn);
    let pairs = once.rgb.iter().zip(&wanted.rgb);
    let apart: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let apart = apart / once.rgb.len() as u64;
    assert!(apart < 8, "another photo: {apart}");

    // The same shape, without its corners.
    let level = save(tilted(&upright, -100, (width, height)));
    let shape = |width: u32, height: u32| f64::from(width) / f64::from(height);
    let change = shape(level.width, level.height) / shape(height, width);
    assert!((change - 1.0).abs() < 0.02, "{change}");
    assert!(level.width < once.width * 9 / 10 && level.width > once.width / 2);
    assert_eq!(running.originals(), originals);
}

#[test]
fn a_photo_keeps_its_edits_and_can_go_back() {
    let running = start();
    let originals = running.originals();
    let before = [running.file(0), running.file(1)];
    let workspace = running.workspace();
    assert_eq!(workspace.photos.len(), 2);
    let photo = &workspace.photos[0];
    assert_eq!(photo.plain, photo.saved, "nobody edited it");
    let (width, height) = photo.size;
    let side = width.min(height);

    let edits = Edits {
        crop: Some(square(photo.size)),
        border: Some(frame()),
        ..Edits::default()
    };
    let outcome = running.save(vec![(0, edits.clone())]);
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");

    let edited = running.file(0);
    let (new_width, new_height) = size(&edited);
    // 10 percent on each side, and 20 more at the bottom.
    assert!(new_width.abs_diff(side * 12 / 10) <= 2, "{new_width}");
    assert!(new_height.abs_diff(side * 14 / 10) <= 2, "{new_height}");
    assert_eq!(running.file(1), before[1], "nobody touched it");
    assert_eq!(running.originals(), originals);
    let marks: Vec<_> = running
        .photos()
        .iter()
        .map(|photo| (photo.edited, photo.framed))
        .collect();
    assert_eq!(marks, [(true, true), (false, false)]);

    // The edits are there the next time, and after developing the roll again.
    let again = running.workspace();
    assert_eq!(again.photos[0].saved.border, frame());
    assert_eq!(again.photos[0].saved.edits(&again.photos[0].plain), edits);
    running.develop(None);
    assert_eq!(running.file(0), edited);

    let outcome = running.save(vec![(0, Edits::default())]);
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    assert_eq!(running.file(0), before[0], "as the film made it");
    assert!(!running.photos()[0].edited);
}

#[test]
fn a_filter_brings_crop_frame_and_date_for_all_photos() {
    let running = start();
    let workspace = running.workspace();
    let photo = &workspace.photos[0];
    let mut draft = photo.saved.clone();
    draft.crop = square(photo.size);
    draft.border = frame();
    draft.date = DateStamp {
        printed: true,
        style: DateStyle {
            format: DateFormat::DayMonthYear,
            corner: Corner::BottomLeft,
            on_border: true,
            ..DateStyle::default()
        },
    };
    let mut details = draft.filter();
    details.name = "Instant".to_owned();
    running.app.send(Command::MakeFilter {
        film: None,
        details,
    });
    let form = running.wait(|event| match event {
        Event::Filter(form) => Some(form),
        _ => None,
    });
    running.app.send(Command::SaveFilter(form));
    // The list with the new film comes first.
    let film = running.wait(|event| match event {
        Event::Films(films) => films.into_iter().find(|film| film.label() == "Instant"),
        _ => None,
    });
    let json = running.setup.folder.path().join("filters/Instant.json");
    let json = fs::read_to_string(json).unwrap();
    for part in [
        "\"ratio\": \"1:1\"",
        "\"#f3ead9\"",
        "\"dd mm yy\"",
        "\"bl\"",
    ] {
        assert!(json.contains(part), "{part} in {json}");
    }

    running.develop(Some(film));
    let side = photo.size.0.min(photo.size.1);
    for number in 0..2 {
        let (width, height) = size(&running.file(number));
        assert!(width.abs_diff(side * 12 / 10) <= 2);
        assert!(height.abs_diff(side * 14 / 10) <= 2);
    }
    let marks = running.photos();
    assert!(marks.iter().all(|photo| photo.framed && !photo.edited));

    // One photo goes its own way, and keeps the rest.
    let workspace = running.workspace();
    let photo = &workspace.photos[1];
    assert_eq!(photo.plain.border, frame());
    let mut draft = photo.saved.clone();
    draft.border = Border::default();
    let edits = draft.edits(&photo.plain);
    assert!(edits.crop.is_none() && edits.look.is_none() && edits.date.is_none());
    running.save(vec![(1, edits)]);
    let (width, height) = size(&running.file(1));
    assert!(
        width.abs_diff(height) <= 1,
        "still a square, without a frame"
    );
}

#[test]
fn export_one_photo_as_it_is_in_the_editor() {
    let mut running = start();
    let before = running.file(0);
    let workspace = running.workspace();
    let photo = &workspace.photos[0];
    let edits = Edits {
        crop: Some(square(photo.size)),
        ..Edits::default()
    };
    let export = |running: &Running| {
        running.app.send(Command::ExportPhoto {
            id: running.id.clone(),
            photo: 0,
            edits: edits.clone(),
            title: "Export photo".to_owned(),
        });
        running.notice()
    };
    let only_file = |folder: PathBuf| {
        let mut files = fs::read_dir(folder).unwrap();
        let file = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none());
        fs::read(file).unwrap()
    };
    let is_square = |photo: &[u8]| size(photo).0.abs_diff(size(photo).1) <= 1;

    assert_eq!(export(&running), Notice::SavedToGallery(1));
    let folder = running.setup.folder.path().to_owned();
    assert!(is_square(&only_file(folder.join("gallery"))));
    assert_eq!(running.file(0), before, "the roll stays as it is");

    // Without a gallery, the user chooses a file.
    running.setup.services.gallery = None;
    fs::create_dir(folder.join("exports")).unwrap();
    let (sender, events) = mpsc::channel();
    running.app = App::start(running.setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    running.events = events;
    let notice = export(&running);
    assert!(matches!(notice, Notice::PhotoExported(_)), "{notice:?}");
    assert!(is_square(&only_file(folder.join("exports"))));
}

#[test]
fn a_date_in_a_font_of_the_user() {
    let running = start();
    let folder = running.setup.folder.path().to_owned();
    let choose = |file: &Path| {
        // The dialog of the test answers with this file.
        fs::write(folder.join("picked.txt"), file.to_string_lossy().as_bytes()).unwrap();
        running.app.send(Command::ChooseFont("Font".to_owned()));
    };
    let broken = folder.join("broken.ttf");
    fs::write(&broken, "not a font").unwrap();
    choose(&broken);
    assert_eq!(
        running.notice(),
        Notice::Failed(Task::AddFont, Problem::NotAFont)
    );
    let font = folder.join("Squares.ttf");
    fs::write(&font, SQUARES).unwrap();
    choose(&font);
    let added = running.wait(|event| match event {
        Event::FontAdded(font) => Some(font),
        _ => None,
    });
    assert_eq!(added, "Squares.ttf");

    let plain = running.file(0);
    let dated = |font: &str| Edits {
        date: Some(DateStamp {
            printed: true,
            style: DateStyle {
                font: font.to_owned(),
                ..DateStyle::default()
            },
        }),
        ..Edits::default()
    };
    let print = |font: &str| {
        let outcome = running.save(vec![(0, dated(font))]);
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
        running.file(0)
    };
    let (usual, own) = (print(""), print("Squares.ttf"));
    assert!(usual != plain && own != plain && usual != own);
    // A font that is gone is no reason to lose the date.
    assert_eq!(print("Gone.ttf"), usual);
}

#[test]
fn a_look_without_its_filter_changes_nothing() {
    let running = start();
    let before = running.file(0);
    let workspace = running.workspace();
    let photo = &workspace.photos[0];
    let mut draft = photo.saved.clone();
    if let Some(recipe) = &mut draft.look.recipe {
        recipe.from = Some("own:Gone".to_owned());
    }
    let outcome = running.save(vec![(0, draft.edits(&photo.plain))]);
    assert_eq!(outcome, Outcome::Failed(Problem::FilmGone));
    assert_eq!(running.file(0), before);
    let roll = running.setup.store.load(&running.id).unwrap().unwrap();
    assert_eq!(roll.frames[0].edits, Edits::default());
}
