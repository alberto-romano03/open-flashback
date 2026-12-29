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
use flashback_core::film::Film;
use flashback_core::messages::{Notice, Problem, Task};
use flashback_ports::filters::FilterStore as _;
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
