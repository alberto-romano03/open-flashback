//! The films to choose from, and the filters that the user adds.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use flashback_ports::filters::{Effects, FilterDetails, Recipe};
use flashback_ports::library::Roll;
use flashback_ports::sharing::ShareError;
use flashback_ports::trash::TrashError;

use super::folder::Answer;
use super::{Engine, Event, Message};
use crate::film::{
    Film, LookError, OwnFilm, Table, colours_of, file_name, finished, grade, readable_name,
};
use crate::library::{sort_newest_first, title};
use crate::messages::{Notice, Problem, Task};

/// A filter with its details, before they are saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterDraft {
    /// The key of the film that is changed; `None` for a new one.
    pub film: Option<String>,
    /// Where the picture comes from, to show it.
    pub file_name: String,
    /// The PNG file.
    pub picture: Arc<[u8]>,
    pub details: FilterDetails,
}

/// The photos of a roll as they came from the camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Originals {
    pub title: String,
    /// The film of the roll.
    pub film: Option<Film>,
    pub photos: Vec<PathBuf>,
}

/// A filter that waits for the user to choose a file.
pub(super) struct Finished {
    png: Vec<u8>,
    has_effects: bool,
}

/// Why a filter could not be made.
enum MakeError {
    Film(LookError),
    /// The film to start from is gone.
    Gone,
    Encode(png::EncodingError),
}

impl From<LookError> for MakeError {
    fn from(error: LookError) -> Self {
        Self::Film(error)
    }
}

impl Engine {
    /// The films that every app has, then those of the user.
    fn films(&self) -> Vec<Film> {
        let words: Vec<_> = Film::ALL
            .iter()
            .flat_map(|film| film.filters())
            .copied()
            .collect();
        let own = self.services.filters.own(&words).unwrap_or_else(|error| {
            tracing::warn!(%error, "the filter folder cannot be read");
            Vec::new()
        });
        Film::ALL
            .into_iter()
            .chain(own.into_iter().map(Film::own))
            .collect()
    }

    /// Looks into the folder again, and tells if there is something new.
    pub(super) fn list_films(&mut self) {
        let films = self.films();
        if films != self.films {
            self.films = films;
            self.emit(Event::Films(self.films.clone()));
        }
    }

    /// Finds a film by what is written in a roll.
    pub(super) fn find_film(&self, name: &str) -> Option<Film> {
        Film::by_name(name).or_else(|| self.films().into_iter().find(|film| film.key() == name))
    }

    /// The film to suggest for a roll: the one it was developed with, or else
    /// the one in the camera.
    pub(super) fn film_of(&self, roll: &Roll) -> Option<Film> {
        let developed = roll.developed_film.as_deref();
        developed
            .and_then(|name| self.find_film(name))
            .or_else(|| roll.film_type_name.as_deref().and_then(Film::by_name))
    }

    /// The name of the film that a roll was developed with. Its filter may be
    /// gone.
    pub(super) fn developed_with(&self, roll: &Roll) -> Option<String> {
        let name = roll.developed_film.as_deref()?;
        self.find_film(name)
            .map(|film| film.label().to_owned())
            .or_else(|| roll.developed_film_label.clone())
    }

    /// The same for a list of rolls, which must not look into the folder for
    /// each of them: with the films as they were when last listed.
    pub(super) fn listed_with(&self, roll: &Roll) -> Option<String> {
        let name = roll.developed_film.as_deref()?;
        Film::by_name(name)
            .or_else(|| self.films.iter().find(|film| film.key() == name).cloned())
            .map(|film| film.label().to_owned())
            .or_else(|| roll.developed_film_label.clone())
    }

    fn own_film(&self, key: &str) -> Option<Arc<OwnFilm>> {
        self.films().into_iter().find_map(|film| match film {
            Film::Own(own) if own.key() == key => Some(own),
            _ => None,
        })
    }

    /// Asks for the picture of a new filter.
    pub(super) fn choose_filter(&mut self, title: String) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (services, messages) = (self.services.clone(), self.messages.clone());
        // The dialog waits for the user, and the engine must not.
        thread::spawn(move || {
            let _ = messages.send(Message::Filter(services.folders.pick_filter(&title)));
        });
    }

    pub(super) fn take_filter(&mut self, chosen: Answer) {
        self.choosing = false;
        let file = match chosen {
            Ok(Some(file)) => file,
            Ok(None) => return,
            Err(error) => return self.report(Task::OpenFilter, &error),
        };
        // It is in the folder already, so it needs only details.
        let known = self.films().into_iter().find_map(|film| match film {
            Film::Own(own) if own.filter().file == file => Some(own),
            _ => None,
        });
        match known {
            Some(own) => self.open_filter(&own),
            None => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let details = FilterDetails {
                    name: readable_name(&name),
                    ..FilterDetails::default()
                };
                self.draft(&file, None, details);
            }
        }
    }

    pub(super) fn edit_filter(&mut self, key: &str) {
        match self.own_film(key) {
            Some(own) if self.can_adjust(&own) => {
                let mut details = own.filter().details.clone();
                own.label().clone_into(&mut details.name);
                self.emit(Event::Recipe {
                    film: own.key().to_owned(),
                    details,
                });
            }
            Some(own) => self.open_filter(&own),
            None => self.filter_gone(),
        }
    }

    /// Whether the recipe of a filter still leads to its picture. The user may
    /// have put another picture there, or changed the film it came from.
    fn can_adjust(&self, own: &OwnFilm) -> bool {
        let Some(recipe) = &own.filter().details.recipe else {
            return false;
        };
        let picture = self.services.filters.read(&own.filter().file).ok();
        let table = picture.and_then(|png| Table::decode(&png));
        table.is_some() && self.cook(recipe).ok() == table
    }

    fn cook(&self, recipe: &Recipe) -> Result<Table, MakeError> {
        let film = match &recipe.from {
            Some(key) => {
                let film = self.find_film(key).ok_or(MakeError::Gone)?;
                colours_of(&film, &*self.services.filters)?
            }
            None => Table::neutral(),
        };
        Ok(grade(&film, &recipe.adjustments))
    }

    pub(super) fn make_filter(&mut self, film: Option<String>, details: FilterDetails) {
        let recipe = details.recipe.clone().unwrap_or_default();
        let made = self.cook(&recipe);
        let picture = made.and_then(|table| table.encode().map_err(MakeError::Encode));
        match picture {
            Ok(picture) => self.emit(Event::Filter(FilterDraft {
                film,
                file_name: String::new(),
                picture: picture.into(),
                details,
            })),
            Err(error) => self.cannot_make(Task::SaveFilter, &error),
        }
    }

    pub(super) fn export_filter(&mut self, details: &FilterDetails, title: String) {
        if self.choosing {
            return;
        }
        let recipe = details.recipe.clone().unwrap_or_default();
        let table = self.cook(&recipe).map(|table| finished(&table, details));
        let filter = match table.and_then(|table| table.encode().map_err(MakeError::Encode)) {
            Ok(png) => Finished {
                png,
                has_effects: details.effects != Effects::default(),
            },
            Err(error) => return self.cannot_make(Task::ExportFilter, &error),
        };
        let name = format!("{}.png", file_name(&details.name));
        self.choosing = true;
        let (services, messages) = (self.services.clone(), self.messages.clone());
        // The dialog waits for the user, and the engine must not.
        thread::spawn(move || {
            let chosen = services.folders.save_filter(&title, &name);
            let _ = messages.send(Message::FilterFile(chosen, filter));
        });
    }

    pub(super) fn write_filter(&mut self, chosen: Answer, filter: &Finished) {
        self.choosing = false;
        let file = match chosen {
            Ok(Some(file)) => file,
            Ok(None) => return,
            Err(error) => return self.report(Task::ExportFilter, &error),
        };
        if let Err(error) = self.services.filters.write(&file, &filter.png) {
            return self.filter_failed(Task::ExportFilter, &error);
        }
        self.emit(Event::Notice(Notice::FilterExported {
            file,
            without_effects: filter.has_effects,
        }));
        // It may be in the folder of the filters.
        self.list_films();
    }

    fn cannot_make(&mut self, task: Task, error: &MakeError) {
        match error {
            MakeError::Gone => self.filter_gone(),
            MakeError::Film(error) => self.report(task, error),
            MakeError::Encode(error) => {
                self.report(task, &ShareError::Failed(error.to_string()));
            }
        }
    }

    pub(super) fn list_starts(&self) {
        let films = self.films().into_iter();
        let usable = films.filter(|film| colours_of(film, &*self.services.filters).is_ok());
        self.emit(Event::Starts(usable.collect()));
    }

    /// The photos of all developed rolls. What still waits in the Lab stays a
    /// surprise.
    pub(super) fn list_originals(&self) {
        let mut listing = match self.services.store.list() {
            Ok(listing) => listing,
            Err(error) => return self.report(Task::ReadRoll, &error),
        };
        sort_newest_first(&mut listing.rolls);
        let rolls = listing.rolls.iter().filter(|(_, roll)| roll.developed);
        let originals = rolls.map(|(id, roll)| Originals {
            title: title(roll),
            film: self.film_of(roll),
            photos: roll
                .frames
                .iter()
                .filter_map(|frame| self.original(id, frame))
                .collect(),
        });
        let originals = originals.filter(|roll| !roll.photos.is_empty());
        self.emit(Event::Originals(originals.collect()));
    }

    fn open_filter(&self, own: &OwnFilm) {
        let mut details = own.filter().details.clone();
        own.label().clone_into(&mut details.name);
        self.draft(&own.filter().file, Some(own.key().to_owned()), details);
    }

    fn draft(&self, file: &Path, film: Option<String>, details: FilterDetails) {
        let picture = match self.services.filters.read(file) {
            Ok(picture) => picture,
            Err(error) => return self.filter_failed(Task::OpenFilter, &error),
        };
        if Table::decode(&picture).is_none() {
            let notice = Notice::Failed(Task::OpenFilter, Problem::NotAFilter);
            return self.emit(Event::Notice(notice));
        }
        self.emit(Event::Filter(FilterDraft {
            film,
            file_name: file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            picture: picture.into(),
            details,
        }));
    }

    pub(super) fn save_filter(&mut self, draft: FilterDraft) {
        let filters = self.services.filters.clone();
        let mut details = draft.details;
        for text in [
            &mut details.name,
            &mut details.description,
            &mut details.author,
        ] {
            *text = text.trim().to_owned();
        }
        details.strength = details.strength.min(100);
        let (key, new) = if let Some(key) = draft.film {
            let Some(own) = self.own_film(&key) else {
                return self.filter_gone();
            };
            let saved = if details.recipe.is_some() {
                filters.replace(own.filter(), &draft.picture, &details)
            } else {
                filters.describe(own.filter(), &details)
            };
            if let Err(error) = saved {
                return self.filter_failed(Task::SaveFilter, &error);
            }
            (key, false)
        } else {
            let mut name = details.name.clone();
            if name.is_empty() {
                name = readable_name(&draft.file_name);
            }
            match filters.add(&file_name(&name), &draft.picture, &details) {
                Ok(id) => (OwnFilm::key_for(&id), true),
                Err(error) => return self.filter_failed(Task::SaveFilter, &error),
            }
        };
        self.list_films();
        let label = self.own_film(&key).map(|own| own.label().to_owned());
        self.emit(Event::FilterSaved(key));
        if let Some(label) = label.filter(|_| new) {
            self.emit(Event::Notice(Notice::FilterAdded(label)));
        }
    }

    pub(super) fn remove_filter(&mut self, key: &str) {
        let Some(own) = self.own_film(key) else {
            return self.filter_gone();
        };
        let trash = &self.services.trash;
        let filter = own.filter();
        let removed = trash.discard(&filter.file).and_then(|()| {
            filter
                .details_file
                .as_ref()
                .map_or(Ok(()), |file| trash.discard(file))
        });
        match removed {
            Ok(()) => self.emit(Event::Notice(Notice::Recycled)),
            Err(TrashError::Cancelled) => {}
            Err(error) => self.report(Task::RemoveFilter, &error),
        }
        self.list_films();
    }

    /// Somebody else removed the file.
    fn filter_gone(&mut self) {
        self.emit(Event::Notice(Notice::FilterGone));
        self.list_films();
    }

    fn filter_failed(&self, task: Task, error: &io::Error) {
        self.report(task, &ShareError::Failed(error.to_string()));
    }
}
