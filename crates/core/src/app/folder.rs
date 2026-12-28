//! The folder where the photos are kept.

use std::path::PathBuf;
use std::thread;

use flashback_ports::sharing::ShareError;

use super::{Engine, Event, Message};
use crate::messages::{Notice, Task};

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
        if self.choosing_folder {
            return;
        }
        self.choosing_folder = true;
        let (services, messages) = (self.services.clone(), self.messages.clone());
        // The dialog waits for the user, and the engine must not.
        thread::spawn(move || {
            let _ = messages.send(Message::PhotoFolder(services.folders.pick(&title)));
        });
    }

    pub(super) fn take_photo_folder(&mut self, chosen: Result<Option<PathBuf>, ShareError>) {
        self.choosing_folder = false;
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
}
