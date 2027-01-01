//! Filters of the user, from a file in the folder to developed photos.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of a test may panic"
)]

mod setup;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_adapters::fake::FakeFilters;
use flashback_adapters::filters_fs::FsFilters;
use flashback_core::app::{App, Command, Event, FilterDraft, Outcome, RollDetails};
use flashback_core::edit::Draft;
use flashback_core::film::{Film, Look, Table};
use flashback_core::messages::{Notice, Problem, Task};
use flashback_core::studio::{Studio, Subject, Wish};
use flashback_ports::filters::{Adjustments, Effects, FilterDetails, FilterStore as _, Recipe};
use flashback_ports::library::{RollFolder, RollStore as _};
use setup::{Setup, setup};

struct Running {
    setup: Setup,
    folder: PathBuf,
    app: App,
    events: mpsc::Receiver<Event>,
}

/// An app with these files in its filter folder. All of them are the same
/// filter.
fn start(names: &[&str]) -> Running {
    let mut setup = setup();
    let folder = setup.folder.path().join("filters");
    fs::create_dir(&folder).unwrap();
    for name in names {
        fs::write(folder.join(name), png()).unwrap();
    }
    setup.services.filters = Arc::new(FsFilters::new(folder.clone()));
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    Running {
        setup,
        folder,
        app,
        events,
    }
}

fn png() -> Vec<u8> {
    FakeFilters.find("haze").unwrap().unwrap()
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

    /// Names of the user's own films in the next list.
    fn own(&self) -> Vec<String> {
        let films = self.wait(|event| match event {
            Event::Films(films) => Some(films),
            _ => None,
        });
        assert!(films.starts_with(&Film::ALL));
        let own = films.iter().skip(Film::ALL.len());
        own.map(|film| film.label().to_owned()).collect()
    }

    fn film(&self, label: &str) -> Film {
        self.app.send(Command::ListFilms);
        let films = self.wait(|event| match event {
            Event::Films(films) => Some(films),
            _ => None,
        });
        films
            .into_iter()
            .find(|film| film.label() == label)
            .unwrap()
    }

    fn draft(&self) -> FilterDraft {
        self.wait(|event| match event {
            Event::Filter(draft) => Some(draft),
            _ => None,
        })
    }

    fn notice(&self) -> Notice {
        self.wait(|event| match event {
            Event::Notice(notice) => Some(notice),
            _ => None,
        })
    }

    fn outcome(&self) -> Outcome {
        self.wait(|event| match event {
            Event::Developed { outcome, .. } => Some(outcome),
            _ => None,
        })
    }

    fn opened(&self) -> RollDetails {
        self.wait(|event| match event {
            Event::Opened(details) => Some(details),
            _ => None,
        })
    }

    /// What the user chooses next in the window of the system.
    fn choose(&self, file: &std::path::Path) {
        let note = self.setup.folder.path().join("picked.txt");
        fs::write(note, file.to_str().unwrap()).unwrap();
        self.app.send(Command::ChooseFilter(String::new()));
    }
}

#[test]
fn a_file_in_the_folder_is_a_film() {
    let run = start(&["gold.png", "neutral.png"]);
    assert_eq!(run.own(), ["Neutral"]);
    fs::write(run.folder.join("sera_calda.lut.png"), png()).unwrap();
    run.app.send(Command::ListFilms);
    assert_eq!(run.own(), ["Neutral", "Sera calda"]);
    fs::write(run.folder.join("neutral.json"), r#"{"name":"Plain"}"#).unwrap();
    run.app.send(Command::ListFilms);
    assert_eq!(run.own(), ["Plain", "Sera calda"]);
    // Nothing new is no news.
    run.app.send(Command::ListFilms);
    run.app.send(Command::EditFilter("own:neutral".to_owned()));
    let next = run.wait(|event| match event {
        Event::Films(_) => Some(false),
        Event::Filter(_) => Some(true),
        _ => None,
    });
    assert!(next);
}

#[test]
fn a_roll_keeps_its_film_when_the_filter_is_removed() {
    let run = start(&[]);
    let id = run.setup.add_roll(1, 2);
    assert_eq!(run.own(), [""; 0]);
    fs::write(run.folder.join("neutral.png"), png()).unwrap();
    fs::write(
        run.folder.join("neutral.json"),
        r#"{"name":"Plain","strength":50}"#,
    )
    .unwrap();
    let film = run.film("Plain");
    run.app
        .send(Command::Develop(id.clone(), Some(film.clone())));
    assert_eq!(run.outcome(), Outcome::Done(film.clone()));
    run.app.send(Command::Open(id.clone()));
    let details = run.opened();
    assert_eq!(details.film, Some(film.clone()));
    assert_eq!(details.developed_with.as_deref(), Some("Plain"));
    let photo = details.photos[0].path.clone().unwrap();
    assert!(photo.ends_with("Developed/1.jpg"), "{photo:?}");

    run.app.send(Command::RemoveFilter(film.key().to_owned()));
    assert_eq!(run.notice(), Notice::Recycled);
    assert_eq!(run.own(), [""; 0]);
    assert_eq!(fs::read_dir(&run.folder).unwrap().count(), 0, "details too");
    run.app.send(Command::Open(id.clone()));
    let details = run.opened();
    assert_eq!(details.film, Some(Film::Gold), "the one in the camera");
    assert_eq!(details.developed_with.as_deref(), Some("Plain"));
    assert_eq!(details.photos[0].path.as_ref(), Some(&photo));

    // Nobody can develop with it any more, and nothing is lost by trying.
    run.app
        .send(Command::Develop(id.clone(), Some(film.clone())));
    let missing = Outcome::Failed(Problem::FilterMissing(film));
    assert_eq!(run.outcome(), missing);
    assert!(photo.exists());
    // Another film leaves no trace of the old one.
    run.app
        .send(Command::Develop(id.clone(), Some(Film::Sample)));
    assert_eq!(run.outcome(), Outcome::Done(Film::Sample));
    assert_eq!(run.setup.roll(&id).developed_film_label, None);
}

#[test]
fn strength_changes_the_photos() {
    let run = start(&["a.png", "b.png", "c.png"]);
    for (name, strength) in [("a", 0), ("b", 50), ("c", 100)] {
        let text = format!("{{\"strength\":{strength}}}");
        fs::write(run.folder.join(format!("{name}.json")), text).unwrap();
    }
    let id = run.setup.add_roll(1, 1);
    let store = &run.setup.store;
    let file = store.file_path(&id, RollFolder::Dev, "1.jpg").unwrap();
    // The first list was sent before the details were there.
    let mut photos = Vec::new();
    run.app.send(Command::ListFilms);
    let films = run.wait(|event| match event {
        Event::Films(films)
            if films.iter().any(
                |film| matches!(film, Film::Own(own) if own.filter().details.strength == 50),
            ) =>
        {
            Some(films)
        }
        _ => None,
    });
    for film in films.into_iter().skip(Film::ALL.len()) {
        run.app
            .send(Command::Develop(id.clone(), Some(film.clone())));
        assert_eq!(run.outcome(), Outcome::Done(film));
        photos.push(fs::read(&file).unwrap());
    }
    photos.dedup();
    assert_eq!(photos.len(), 3);
}

#[test]
fn a_new_filter_is_copied_into_the_folder() {
    let run = start(&["gold.png"]);
    assert_eq!(run.own(), [""; 0]);
    let outside = run.setup.folder.path().join("golden_hour.png");
    fs::write(&outside, png()).unwrap();
    run.choose(&outside);
    let mut draft = run.draft();
    assert_eq!(draft.film, None);
    assert_eq!(
        (&*draft.file_name, &*draft.details.name),
        ("golden_hour.png", "Golden hour")
    );

    draft.details.name = " Gold: evening ".to_owned();
    draft.details.author = "Me".to_owned();
    draft.details.strength = 70;
    run.app.send(Command::SaveFilter(draft.clone()));
    assert_eq!(run.own(), ["Gold: evening"]);
    assert_eq!(
        run.notice(),
        Notice::FilterAdded("Gold: evening".to_owned())
    );
    assert_eq!(
        fs::read(run.folder.join("Gold evening.png")).unwrap(),
        png()
    );
    let details = fs::read_to_string(run.folder.join("Gold evening.json")).unwrap();
    assert!(details.contains(r#""strength": 70"#), "{details}");
    assert!(outside.exists(), "the original stays");
    // Gold still has its own.
    assert!(run.setup.services.filters.find("gold").unwrap().is_some());

    // The same again gets another file.
    run.app.send(Command::SaveFilter(draft));
    assert_eq!(run.own().len(), 2);
    assert!(run.folder.join("Gold evening 2.png").exists());

    let key = "own:Gold evening";
    run.app.send(Command::EditFilter(key.to_owned()));
    let mut draft = run.draft();
    assert_eq!(draft.film.as_deref(), Some(key));
    assert_eq!(draft.details.name, "Gold: evening");
    draft.details.name = "Sera".to_owned();
    run.app.send(Command::SaveFilter(draft.clone()));
    assert_eq!(run.own(), ["Sera", "Gold: evening"]);
    let saved = run.wait(|event| match event {
        Event::FilterSaved(key) => Some(key),
        _ => None,
    });
    assert_eq!(saved, key);

    // Somebody else removes it while the dialog is open.
    fs::remove_file(run.folder.join("Gold evening.png")).unwrap();
    run.app.send(Command::SaveFilter(draft));
    assert_eq!(run.notice(), Notice::FilterGone);
}

#[test]
fn choosing_a_file_in_the_folder_edits_it() {
    let run = start(&["gold.png", "neutral.png"]);
    run.choose(&run.folder.join("neutral.png"));
    let mut draft = run.draft();
    assert_eq!(draft.film.as_deref(), Some("own:neutral"));
    draft.details.black_and_white = true;
    run.app.send(Command::SaveFilter(draft));
    run.wait(|event| matches!(event, Event::FilterSaved(_)).then_some(()));
    assert!(run.folder.join("neutral.json").exists());
    assert_eq!(fs::read_dir(&run.folder).unwrap().count(), 3, "no copy");
}

#[test]
fn other_pictures_are_refused() {
    let run = start(&[]);
    let photo = run.setup.folder.path().join("photo.png");
    fs::write(&photo, setup::golden("scene1.jpg")).unwrap();
    run.choose(&photo);
    let refused = Notice::Failed(Task::OpenFilter, Problem::NotAFilter);
    assert_eq!(run.notice(), refused);
    run.choose(&run.folder.join("gone.png"));
    let Notice::Failed(Task::OpenFilter, Problem::Other(_)) = run.notice() else {
        panic!("a missing file cannot be opened");
    };
}

fn made(from: Option<&str>, exposure: i8) -> FilterDetails {
    FilterDetails {
        name: "Mine".to_owned(),
        recipe: Some(Recipe {
            from: from.map(str::to_owned),
            adjustments: Adjustments {
                exposure,
                ..Adjustments::default()
            },
        }),
        ..FilterDetails::default()
    }
}

#[test]
fn a_filter_made_here_can_be_adjusted_again() {
    let run = start(&["gold.png"]);
    let make = |film: Option<&str>, details: &FilterDetails| {
        run.app.send(Command::MakeFilter {
            film: film.map(str::to_owned),
            details: details.clone(),
        });
        run.draft()
    };
    let first = make(None, &made(Some("flashbackgold"), 30));
    run.app.send(Command::SaveFilter(first.clone()));
    let film = run.film("Mine");
    assert!(run.folder.join("Mine.png").exists());

    run.app.send(Command::EditFilter(film.key().to_owned()));
    let details = run.wait(|event| match event {
        Event::Recipe { film, details } => {
            assert_eq!(film, "own:Mine");
            Some(details)
        }
        _ => None,
    });
    assert_eq!(details, made(Some("flashbackgold"), 30));

    // Other colours replace the picture, in the same file.
    let second = make(Some(film.key()), &made(None, -30));
    assert_ne!(first.picture, second.picture);
    run.app.send(Command::SaveFilter(second.clone()));
    run.wait(|event| matches!(event, Event::FilterSaved(_)).then_some(()));
    let file = fs::read(run.folder.join("Mine.png")).unwrap();
    assert_eq!(file, *second.picture);
    assert_eq!(fs::read_dir(&run.folder).unwrap().count(), 3);

    // Somebody puts another picture there. The recipe would undo that.
    fs::write(run.folder.join("Mine.png"), png()).unwrap();
    run.app.send(Command::EditFilter(film.key().to_owned()));
    let draft = run.draft();
    assert_eq!(*draft.picture, *png());

    // Its film is gone.
    run.app.send(Command::MakeFilter {
        film: None,
        details: made(Some("own:nobody"), 0),
    });
    assert_eq!(
        run.wait(|event| match event {
            Event::Notice(notice) => Some(notice),
            _ => None,
        }),
        Notice::FilterGone
    );
}

#[test]
fn an_exported_filter_needs_no_details() {
    let run = start(&[]);
    let exports = run.setup.folder.path().join("exports");
    fs::create_dir(&exports).unwrap();
    let details = FilterDetails {
        strength: 50,
        black_and_white: true,
        effects: Effects {
            grain: true,
            ..Effects::default()
        },
        ..made(None, 100)
    };
    run.app.send(Command::ExportFilter {
        details: details.clone(),
        title: String::new(),
    });
    let file = exports.join("Mine.png");
    let exported = Notice::FilterExported {
        file: file.clone(),
        colours_only: true,
    };
    assert_eq!(run.notice(), exported);
    let table = Table::decode(&fs::read(file).unwrap()).unwrap();
    let look = Look::of_table(&table, &FilterDetails::default());
    let mut pixels = [128, 128, 128, 250, 20, 20];
    look.apply(&mut pixels);
    assert!(pixels[0] > 145 && pixels[0] < 215, "{pixels:?}");
    assert!(pixels[3] == pixels[4] && pixels[4] == pixels[5]);
}

#[test]
fn only_developed_photos_can_become_a_filter() {
    let run = start(&["gold.png"]);
    let (waiting, done) = (run.setup.add_roll(1, 1), run.setup.add_roll(2, 3));
    fs::remove_file(run.setup.jpg(&done, 2)).unwrap();
    run.app
        .send(Command::Develop(done.clone(), Some(Film::Gold)));
    run.outcome();
    run.app.send(Command::ListOriginals);
    let rolls = run.wait(|event| match event {
        Event::Originals(rolls) => Some(rolls),
        _ => None,
    });
    assert_eq!(rolls.len(), 1, "not {waiting}");
    assert_eq!(rolls[0].film, Some(Film::Gold));
    let photos = [1, 3].map(|number| run.setup.jpg(&done, number));
    assert_eq!(rolls[0].photos, photos, "the camera's own");
}

/// What the editor shows is what developing makes.
#[test]
fn the_preview_looks_like_the_developed_photo() {
    let run = start(&["gold.png"]);
    let id = run.setup.add_roll(1, 1);
    let details = FilterDetails {
        strength: 80,
        effects: Effects {
            bloom: true,
            aberration: true,
            vignette: true,
            halation: true,
            grain: true,
        },
        ..made(Some("flashbackgold"), 40)
    };
    run.app.send(Command::MakeFilter {
        film: None,
        details: details.clone(),
    });
    run.app.send(Command::SaveFilter(run.draft()));
    let film = run.film("Mine");
    run.app.send(Command::Develop(id.clone(), Some(film)));
    assert!(matches!(run.outcome(), Outcome::Done(_)));
    let services = &run.setup.services;
    let store = &run.setup.store;
    let file = store.file_path(&id, RollFolder::Dev, "1.jpg").unwrap();
    let developed = services
        .codec
        .decode(&fs::read(file).unwrap(), None)
        .unwrap();

    let (sender, previews) = mpsc::channel();
    let studio = Studio::start(services, move |_, preview| {
        let _ = sender.send(preview);
    });
    let mut wish = Wish {
        subject: Subject::File(run.setup.jpg(&id, 1)),
        space: (developed.width, developed.height),
        film: Some(Film::Gold),
        draft: Draft::of_filter(&details, (1, 1)),
        whole: false,
        close_up: None,
        otherwise: None,
    };
    studio.show(wish.clone());
    let wait = || previews.recv_timeout(Duration::from_secs(20)).unwrap();
    let preview = wait().unwrap();
    assert!(preview.photo.is_some());
    let apart = |a: &[u8], b: &[u8]| {
        let sum: u32 = a
            .iter()
            .zip(b)
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum();
        f64::from(sum) / a.len() as f64
    };
    let difference = apart(&preview.developed.rgb, &developed.rgb);
    assert!(difference < 4.0, "{difference}");
    let untouched = apart(&preview.photo.unwrap().rgb, &developed.rgb);
    assert!(untouched > 3.0 * difference, "{untouched} {difference}");

    // Only the colours are new.
    wish.draft.look.strength = 0;
    studio.show(wish.clone());
    assert!(wait().unwrap().photo.is_none());
    wish.subject = Subject::Scene;
    wish.space = (300, 300);
    studio.show(wish.clone());
    let preview = wait().unwrap().developed;
    assert_eq!((preview.width, preview.height), (300, 225));
    wish.film = Some(Film::Beta);
    studio.show(wish);
    assert!(wait().is_err(), "there is no filter for Beta");
}
