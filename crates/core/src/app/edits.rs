//! Editing photos of a roll, and the fonts for the date on them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::Edits;
use flashback_ports::library::{Roll, RollId};
use flashback_ports::sharing::{FileKind, ShareError};

use super::export::{ExportJob, ExportMessage};
use super::folder::Answer;
use super::{Engine, Event, Message, Outcome, Services, shown_film};
use crate::develop::{DevelopError, Scope, Style, Tools, develop_photo};
use crate::edit::Draft;
use crate::film::{Film, Letters};
use crate::library::{export_name, title};
use crate::messages::{Notice, Problem, Task};

/// Enough for the size and the date of a photo, which come first in its file.
const START: u64 = 256 * 1024;

/// The photos of a roll, ready to be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: RollId,
    pub title: String,
    /// The film that the photos have without edits.
    pub film: Film,
    /// Only those whose original is still there.
    pub photos: Vec<Editable>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editable {
    /// The place in [`super::RollDetails::photos`].
    pub index: usize,
    pub original: PathBuf,
    /// As it is in the roll now.
    pub shown: PathBuf,
    /// Width and height of the upright photo.
    pub size: (u32, u32),
    pub taken: LocalDateTime,
    /// What the film of the roll makes of it.
    pub plain: Draft,
    /// With the edits that were saved.
    pub saved: Draft,
}

/// Why a single photo was not exported.
pub(super) enum PhotoError {
    Develop(DevelopError),
    Share(ShareError),
}

impl From<DevelopError> for PhotoError {
    fn from(error: DevelopError) -> Self {
        Self::Develop(error)
    }
}

impl From<ShareError> for PhotoError {
    fn from(error: ShareError) -> Self {
        Self::Share(error)
    }
}

pub(super) fn tools(services: &Services) -> Tools<'_> {
    Tools {
        store: &*services.store,
        codec: &*services.codec,
        filters: &*services.filters,
        fonts: &*services.fonts,
    }
}

impl Engine {
    /// How the photos of a developed roll look without edits.
    fn style(&self, roll: &Roll, scope: Scope) -> Style {
        Style {
            film: self.film_of(roll).unwrap_or(Film::Classic),
            // The setting may have changed since then.
            date_stamp: roll
                .developed_date_stamp
                .unwrap_or(self.settings.date_stamp),
            or_sample: false,
            scope,
        }
    }

    pub(super) fn start_editing(&self, id: &RollId) {
        let Some(roll) = self.load(id) else { return };
        let style = self.style(&roll, Scope::Roll);
        let film = shown_film(&roll);
        let frames = roll.frames.iter().enumerate();
        let photos = frames.filter_map(|(index, frame)| {
            let original = self.original(id, frame)?;
            let (size, taken) = self.measure(&original)?;
            let plain = Draft::of_film(Some(&style.film), size, style.date_stamp);
            Some(Editable {
                index,
                shown: self.best_file(id, frame, film.as_deref())?,
                size,
                taken: taken.unwrap_or_else(|| roll.created_at.clone()),
                saved: plain.clone().with(&frame.edits),
                plain,
                original,
            })
        });
        let photos: Vec<_> = photos.collect();
        if photos.is_empty() {
            return self.emit(Event::Notice(Notice::PhotosMissing));
        }
        self.emit(Event::Editing(Workspace {
            id: id.clone(),
            title: title(&roll),
            film: style.film,
            photos,
        }));
    }

    /// Size and date of a photo; `None` if it cannot be read.
    fn measure(&self, photo: &Path) -> Option<((u32, u32), Option<LocalDateTime>)> {
        let Services { store, codec, .. } = &self.services;
        let start = store.read_start(photo, START).ok()?;
        if let Ok(size) = codec.size(&start) {
            return Some((size, codec.taken(&start)));
        }
        // Its metadata is unusually long.
        let all = store.read(photo).ok()?;
        Some((codec.size(&all).ok()?, codec.taken(&all)))
    }

    pub(super) fn save_edits(&mut self, id: RollId, photos: Vec<(usize, Edits)>) {
        if self.job.is_some() {
            self.emit(Event::Notice(Notice::AlreadyDeveloping));
            let outcome = Outcome::Cancelled;
            return self.emit(Event::EditsSaved { id, outcome });
        }
        let Some(roll) = self.load(&id) else {
            let outcome = Outcome::Failed(Problem::RollUnreadable);
            return self.emit(Event::EditsSaved { id, outcome });
        };
        let style = self.style(&roll, Scope::Photos(photos));
        self.start_developing(id, roll, style);
    }

    /// Saves one photo as the user sees it in the editor: as a file, or among
    /// the pictures of a phone.
    pub(super) fn export_photo(&mut self, id: &RollId, index: usize, edits: Edits, title: String) {
        if self.export.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyExporting));
        }
        let Some(roll) = self.load(id) else { return };
        let original = roll.frames.get(index);
        let Some(original) = original.and_then(|frame| self.original(id, frame)) else {
            return self.emit(Event::Notice(Notice::PhotosMissing));
        };
        let style = self.style(&roll, Scope::Photos(vec![(index, edits)]));
        let stem = original.file_stem().unwrap_or_default().to_string_lossy();
        // Photos of two rolls can have the same name.
        let name = format!("{}-{stem}.jpg", export_name(&roll));
        let thread = thread::spawn({
            let (services, messages) = (self.services.clone(), self.messages.clone());
            move || {
                let finish =
                    || develop_photo(tools(&services), &style, &original, &roll.created_at);
                let save = || -> Result<Option<Option<PathBuf>>, PhotoError> {
                    if let Some(gallery) = &services.gallery {
                        let file = services.share_sheet.folder()?.join(&name);
                        services.exporter.write(&file, &finish()?)?;
                        gallery.add(&file, &name)?;
                        return Ok(Some(None));
                    }
                    let chosen = services.folders.save_file(&title, FileKind::Photo, &name)?;
                    let Some(file) = chosen else {
                        return Ok(None);
                    };
                    services.exporter.write(&file, &finish()?)?;
                    Ok(Some(Some(file)))
                };
                let _ = messages.send(Message::Export(ExportMessage::Photo(save())));
            }
        });
        self.export = Some(ExportJob {
            cancel: Arc::new(AtomicBool::new(false)),
            thread,
            writing: false,
        });
    }

    pub(super) fn photo_exported(&mut self, result: Result<Option<Option<PathBuf>>, PhotoError>) {
        match result {
            Ok(None) | Err(PhotoError::Share(ShareError::Cancelled)) => {}
            Ok(Some(None)) => self.emit(Event::Notice(Notice::SavedToGallery(1))),
            Ok(Some(Some(file))) => self.emit(Event::Notice(Notice::PhotoExported(file))),
            Err(PhotoError::Develop(error)) => self.report(Task::ExportPhoto, &error),
            Err(PhotoError::Share(error)) => self.report(Task::ExportPhoto, &error),
        }
    }

    pub(super) fn list_fonts(&self) {
        let fonts = self.services.fonts.list().unwrap_or_else(|error| {
            tracing::warn!(%error, "the fonts cannot be listed");
            Vec::new()
        });
        self.emit(Event::Fonts(fonts));
    }

    pub(super) fn choose_font(&mut self, title: String) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (services, messages) = (self.services.clone(), self.messages.clone());
        // The dialog waits for the user, and the engine must not.
        thread::spawn(move || {
            let chosen = services.folders.pick_file(&title, FileKind::Font);
            let _ = messages.send(Message::Font(chosen));
        });
    }

    pub(super) fn take_font(&mut self, chosen: Answer) {
        self.choosing = false;
        let file = match chosen {
            Ok(Some(file)) => file,
            Ok(None) => return,
            Err(error) => return self.report(Task::AddFont, &error),
        };
        let fonts = &self.services.fonts;
        let added = fonts.open(&file).and_then(|font| {
            if Letters::of_font(font.clone()).is_none() {
                return Ok(None);
            }
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            fonts.add(&name, &font).map(Some)
        });
        match added {
            Ok(Some(name)) => {
                self.list_fonts();
                self.emit(Event::FontAdded(name));
            }
            Ok(None) => {
                let notice = Notice::Failed(Task::AddFont, Problem::NotAFont);
                self.emit(Event::Notice(notice));
            }
            Err(error) => self.report(Task::AddFont, &ShareError::Failed(error.to_string())),
        }
    }
}
