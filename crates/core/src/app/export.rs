//! Copying a roll to a folder that the user chooses, and getting photos ready
//! for other apps.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use flashback_ports::library::{Roll, RollFolder, RollId};
use flashback_ports::sharing::{Export, ShareError};

use super::edits::PhotoError;
use super::{Engine, Event, Message, shown_film};
use crate::library::{export_name, title};
use crate::messages::{Notice, Task};
use crate::protocol::media::local_name;

pub(super) enum ExportMessage {
    /// Files done and files in total.
    Progress(usize, usize),
    /// `None` if the user chose no folder.
    Ended(Result<Option<Exported>, ShareError>),
    /// The gallery has this many photos of the roll.
    Saved(Result<usize, ShareError>),
    /// The zip file is there, or not.
    Packed(Result<Packed, ShareError>),
    /// A single photo is in this file, or in the gallery. The outer `None`
    /// means that the user chose no file.
    Photo(Result<Option<Option<PathBuf>>, PhotoError>),
}

pub(super) struct Exported {
    photos: usize,
    originals: usize,
    folder: PathBuf,
}

pub(super) struct Packed {
    title: String,
    file: PathBuf,
}

pub(super) struct ExportJob {
    pub cancel: Arc<AtomicBool>,
    pub thread: JoinHandle<()>,
    /// The folder was chosen, so files are being written.
    pub writing: bool,
}

/// The files of a roll that belong into an export.
struct Files {
    name: String,
    photos: Vec<PathBuf>,
    originals: Vec<PathBuf>,
}

impl Files {
    fn total(&self) -> usize {
        self.photos.len() + self.originals.len()
    }

    fn into_export(self, chosen: &Path) -> Export {
        let archive = (!self.originals.is_empty())
            .then(|| (format!("{}_originals.zip", self.name), self.originals));
        Export {
            folder: chosen.join(&self.name),
            copies: self.photos,
            archive,
        }
    }
}

impl Engine {
    pub(super) fn export(&mut self, id: &RollId, with_originals: bool, title: String) {
        if self.export.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyExporting));
        }
        let Some(roll) = self.load(id) else { return };
        let files = self.export_files(id, &roll, with_originals);
        if files.photos.is_empty() {
            return self.emit(Event::Notice(Notice::PhotosMissing));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (services, messages) = (self.services.clone(), self.messages.clone());
            let cancel = cancel.clone();
            move || {
                let send = |message| {
                    let _ = messages.send(Message::Export(message));
                };
                let result = services.folders.pick(&title).and_then(|chosen| {
                    let Some(chosen) = chosen else {
                        return Ok(None);
                    };
                    let total = files.total();
                    let (photos, originals) = (files.photos.len(), files.originals.len());
                    let export = files.into_export(&chosen);
                    send(ExportMessage::Progress(0, total));
                    let mut progress = |done| send(ExportMessage::Progress(done, total));
                    services.exporter.export(&export, &cancel, &mut progress)?;
                    Ok(Some(Exported {
                        photos,
                        originals,
                        folder: export.folder,
                    }))
                });
                send(ExportMessage::Ended(result));
            }
        });
        self.export = Some(ExportJob {
            cancel,
            thread,
            writing: false,
        });
    }

    fn export_files(&self, id: &RollId, roll: &Roll, with_originals: bool) -> Files {
        let film = shown_film(roll);
        let photos = roll
            .frames
            .iter()
            .filter_map(|frame| self.best_file(id, frame, film.as_deref()));
        let store = &self.services.store;
        let originals = roll.frames.iter().filter_map(|frame| {
            let path = store
                .file_path(id, RollFolder::Jpg, &local_name(&frame.jpg_name)?)
                .ok()?;
            store.exists(&path).then_some(path)
        });
        Files {
            name: export_name(roll),
            photos: photos.collect(),
            originals: if with_originals {
                originals.collect()
            } else {
                Vec::new()
            },
        }
    }

    pub(super) fn save_to_gallery(&mut self, id: &RollId) {
        let Some(gallery) = self.services.gallery.clone() else {
            return;
        };
        if self.export.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyExporting));
        }
        let Some(roll) = self.load(id) else { return };
        let photos = self.export_files(id, &roll, false).photos;
        if photos.is_empty() {
            return self.emit(Event::Notice(Notice::PhotosMissing));
        }
        let roll = id.to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (messages, cancel) = (self.messages.clone(), cancel.clone());
            move || {
                let send = |message| {
                    let _ = messages.send(Message::Export(message));
                };
                let total = photos.len();
                let save = |(done, photo): (usize, &PathBuf)| {
                    send(ExportMessage::Progress(done, total));
                    if cancel.load(Ordering::Relaxed) {
                        return Err(ShareError::Cancelled);
                    }
                    // All rolls are in one album, and photos of two rolls can
                    // have the same name.
                    let name = photo.file_name().unwrap_or_default().to_string_lossy();
                    gallery.add(photo, &format!("{roll}-{name}"))
                };
                let result = photos.iter().enumerate().try_for_each(save);
                send(ExportMessage::Saved(result.map(|()| total)));
            }
        });
        self.export = Some(ExportJob {
            cancel,
            thread,
            writing: true,
        });
    }

    pub(super) fn share(&mut self, id: &RollId, photos: &[usize], zip: bool) {
        if self.export.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyExporting));
        }
        let Some(roll) = self.load(id) else { return };
        let shown = self.photos(id, &roll);
        let files: Vec<_> = photos
            .iter()
            .filter_map(|index| shown.get(*index)?.path.clone())
            .collect();
        if files.is_empty() {
            return self.emit(Event::Notice(Notice::PhotosMissing));
        }
        let title = title(&roll);
        if !zip {
            return self.emit(Event::Share { title, files });
        }
        let name = format!("{}.zip", export_name(&roll));
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (services, messages) = (self.services.clone(), self.messages.clone());
            let cancel = cancel.clone();
            move || {
                let send = |message| {
                    let _ = messages.send(Message::Export(message));
                };
                let total = files.len();
                send(ExportMessage::Progress(0, total));
                let result = services.share_sheet.folder().and_then(|folder| {
                    let file = folder.join(&name);
                    let export = Export {
                        folder,
                        copies: Vec::new(),
                        archive: Some((name, files)),
                    };
                    let mut progress = |done| send(ExportMessage::Progress(done, total));
                    services.exporter.export(&export, &cancel, &mut progress)?;
                    Ok(Packed { title, file })
                });
                send(ExportMessage::Packed(result));
            }
        });
        self.export = Some(ExportJob {
            cancel,
            thread,
            writing: true,
        });
    }

    pub(super) fn cancel_export(&self) {
        if let Some(job) = &self.export {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn handle_export(&mut self, message: ExportMessage) {
        let result = match message {
            ExportMessage::Progress(done, total) => {
                if let Some(job) = &mut self.export {
                    job.writing = true;
                }
                return self.emit(Event::Exporting { done, total });
            }
            ExportMessage::Ended(result) => result,
            ExportMessage::Saved(result) => {
                self.export = None;
                self.emit(Event::ExportEnded);
                return match result {
                    Ok(photos) => self.emit(Event::Notice(Notice::SavedToGallery(photos))),
                    Err(ShareError::Cancelled) => {
                        self.emit(Event::Notice(Notice::ExportCancelled));
                    }
                    Err(error) => self.report(Task::SaveToGallery, &error),
                };
            }
            ExportMessage::Photo(result) => {
                self.export = None;
                self.emit(Event::ExportEnded);
                return self.photo_exported(result);
            }
            ExportMessage::Packed(result) => {
                self.export = None;
                self.emit(Event::ExportEnded);
                return match result {
                    Ok(Packed { title, file }) => self.emit(Event::Share {
                        title,
                        files: vec![file],
                    }),
                    Err(ShareError::Cancelled) => {
                        self.emit(Event::Notice(Notice::SharingCancelled));
                    }
                    Err(error) => self.report(Task::Share, &error),
                };
            }
        };
        self.export = None;
        self.emit(Event::ExportEnded);
        match result {
            Ok(None) => {}
            Ok(Some(exported)) => {
                self.emit(Event::Notice(Notice::Exported {
                    photos: exported.photos,
                    originals: exported.originals,
                    folder: exported.folder,
                }));
            }
            Err(ShareError::Cancelled) => {
                self.emit(Event::Notice(Notice::ExportCancelled));
            }
            Err(error) => self.report(Task::Export, &error),
        }
    }

    /// Before the app closes. An open folder dialog has nothing to clean up,
    /// so nobody waits for it.
    pub(super) fn stop_export(&mut self) {
        self.cancel_export();
        if let Some(job) = self.export.take()
            && job.writing
            && job.thread.join().is_err()
        {
            tracing::error!("the export crashed");
        }
    }
}
