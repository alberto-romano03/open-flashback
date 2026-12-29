//! The films to choose from, and the filters that the user adds.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread;

use flashback_ports::filters::FilterDetails;
use flashback_ports::library::Roll;
use flashback_ports::sharing::ShareError;
use flashback_ports::trash::TrashError;

use super::folder::Answer;
use super::{Engine, Event, Message};
use crate::film::{Film, Look, OwnFilm, Trial, file_name, readable_name};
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
            Some(own) => self.open_filter(&own),
            None => self.filter_gone(),
        }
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
        let trial = Trial::new(picture.into(), &details);
        if Look::of_trial(&trial).is_none() {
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
            picture: trial.picture().clone(),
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
            if let Err(error) = filters.describe(own.filter(), &details) {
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
