//! The folders where the photos and the filters are kept.

use std::path::PathBuf;
use std::thread;

use flashback_ports::sharing::ShareError;

use super::{Engine, Event, Message};
use crate::messages::{Notice, Task};

/// What the user answered to the question for a folder.
pub(super) type Answer = Result<Option<PathBuf>, ShareError>;

impl Engine {
    /// Takes over what the user chose earlier. The folders used before keep
    /// their place in the library.
    pub(super) fn load_photo_folder(&mut self) {
        for folder in self.settings.photo_folders.iter().rev() {
            self.services.store.use_folder(folder.clone());
        }
        self.emit(Event::PhotoFolder(self.services.store.folder()));
    }

    pub(super) fn show_photo_folder(&self) {
        let folder = self.services.store.folder();
        // It appears with the first roll, but the user may be curious earlier.
        if let Err(error) = self.services.store.check_folder(&folder) {
            return self.report(Task::ShowFolder, &error);
        }
        if let Err(error) = self.services.folders.show(&folder) {
            self.report(Task::ShowFolder, &error);
        }
    }

    /// Asks for another folder.
    pub(super) fn choose_photo_folder(&mut self, title: String) {
        self.ask_for_folder(title, Message::PhotoFolder);
    }

    fn ask_for_folder(&mut self, title: String, answer: fn(Answer) -> Message) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (services, messages) = (self.services.clone(), self.messages.clone());
        // The dialog waits for the user, and the engine must not.
        thread::spawn(move || {
            let _ = messages.send(answer(services.folders.pick(&title)));
        });
    }

    pub(super) fn take_photo_folder(&mut self, chosen: Answer) {
        self.choosing = false;
        let folder = match chosen {
            Ok(Some(folder)) => folder,
            Ok(None) => return,
            Err(error) => return self.report(Task::ChooseFolder, &error),
        };
        if folder == self.services.store.folder() {
            return;
        }
        // The files of one roll must stay together.
        if self.has_transfer() {
            return self.emit(Event::Notice(Notice::AlreadyTransferring));
        }
        // Better now than in the middle of a transfer.
        if let Err(error) = self.services.store.check_folder(&folder) {
            return self.report(Task::ChooseFolder, &error);
        }
        let folders = &mut self.settings.photo_folders;
        folders.retain(|other| *other != folder);
        folders.insert(0, folder.clone());
        if let Err(error) = self.services.settings.save(&self.settings) {
            self.report(Task::SaveSettings, &error);
        }
        self.services.store.use_folder(folder.clone());
        self.emit(Event::PhotoFolder(folder.clone()));
        self.emit(Event::Notice(Notice::PhotoFolder(folder)));
        self.refresh();
    }

    pub(super) fn load_filter_folder(&mut self) {
        if let Some(folder) = &self.settings.filter_folder {
            self.services.filters.use_folder(folder.clone());
        }
        self.emit(Event::FilterFolder(self.services.filters.folder()));
        self.list_films();
    }

    pub(super) fn show_filter_folder(&self) {
        let filters = &self.services.filters;
        let shown = filters
            .create_folder()
            .map_err(|error| ShareError::Failed(error.to_string()))
            .and_then(|()| self.services.folders.show(&filters.folder()));
        if let Err(error) = shown {
            self.report(Task::ShowFolder, &error);
        }
    }

    pub(super) fn choose_filter_folder(&mut self, title: String) {
        self.ask_for_folder(title, Message::FilterFolder);
    }

    pub(super) fn take_filter_folder(&mut self, chosen: Answer) {
        self.choosing = false;
        let folder = match chosen {
            Ok(Some(folder)) => folder,
            Ok(None) => return,
            Err(error) => return self.report(Task::ChooseFolder, &error),
        };
        if folder == self.services.filters.folder() {
            return;
        }
        self.settings.filter_folder = Some(folder.clone());
        if let Err(error) = self.services.settings.save(&self.settings) {
            self.report(Task::SaveSettings, &error);
        }
        self.services.filters.use_folder(folder.clone());
        self.emit(Event::FilterFolder(folder.clone()));
        self.list_films();
        self.emit(Event::Notice(Notice::FilterFolder(folder)));
    }
}
