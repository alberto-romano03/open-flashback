//! The engine: one thread that owns the roll library. The frontend sends it
//! [`Command`]s and shows the [`Event`]s that come back.
//!
//! Only this thread writes `roll.json`, so two changes can never overwrite
//! each other. When there is nothing to do it sleeps.

mod camera;
mod edits;
mod export;
mod films;
mod folder;
mod self_timer;
mod waiting;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use flashback_ports::edits::Edits;
use flashback_ports::filters::{FilterDetails, FilterStore};
use flashback_ports::fonts::FontStore;
use flashback_ports::image::ImageCodec;
use flashback_ports::library::{Frame, Roll, RollFolder, RollId, RollStore, StoreError};
use flashback_ports::notifier::Notifier;
use flashback_ports::settings::{Settings, SettingsStore};
use flashback_ports::sharing::{Exporter, FolderPicker, PhotoGallery, ShareSheet};
use flashback_ports::thumbnails::ThumbnailCache;
use flashback_ports::trash::{Trash, TrashError};

use crate::develop::{self, DevelopError, Scope, Staged, Style, developed_name};
use crate::film::Film;
use crate::library::{Day, default_title, rename, sort_newest_first, title};
use crate::messages::{Notice, Problem, Task};
use crate::protocol::media::local_name;
use crate::self_timer as timer;
use crate::token::OwnerToken;
use crate::transfer::{Order, Update};

use camera::{CameraMessage, CameraState};
pub use camera::{CameraServices, Nearby, TransferOutcome};
pub use edits::{Editable, Workspace};
use export::{ExportJob, ExportMessage};
pub use films::{FilterDraft, Originals};
use waiting::Waiting;

/// Everything the engine needs from the outside.
#[derive(Clone)]
pub struct Services {
    pub store: Arc<dyn RollStore>,
    pub codec: Arc<dyn ImageCodec>,
    pub filters: Arc<dyn FilterStore>,
    pub fonts: Arc<dyn FontStore>,
    pub thumbnails: Arc<dyn ThumbnailCache>,
    pub trash: Arc<dyn Trash>,
    pub folders: Arc<dyn FolderPicker>,
    pub exporter: Arc<dyn Exporter>,
    /// Only phones have one.
    pub gallery: Option<Arc<dyn PhotoGallery>>,
    pub share_sheet: Arc<dyn ShareSheet>,
    pub settings: Arc<dyn SettingsStore>,
    pub notifier: Arc<dyn Notifier>,
    pub camera: CameraServices,
}

/// Something the user wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Reads the library again. Answered with [`Event::Library`] if something
    /// changed, and always the first time.
    Refresh,
    /// Answered with [`Event::Opened`].
    Open(RollId),
    Rename(RollId, String),
    /// Moves the roll to the Recycle Bin.
    Delete(RollId),
    /// Develops a roll; without a film, with the one that was in the camera.
    Develop(RollId, Option<Film>),
    /// Also stops [`Command::SaveEdits`].
    CancelDeveloping,
    /// Gets the photos of a roll ready for the editor. Answered with
    /// [`Event::Editing`].
    Edit(RollId),
    /// Develops some photos again with new edits. They are given by their
    /// places in [`RollDetails::photos`]. Ends with [`Event::EditsSaved`].
    SaveEdits {
        id: RollId,
        photos: Vec<(usize, Edits)>,
    },
    /// Writes one photo with edits that do not have to be saved: to a file that
    /// the user chooses, or to the pictures of the phone.
    ExportPhoto {
        id: RollId,
        photo: usize,
        edits: Edits,
        /// The title of the window that asks for the file.
        title: String,
    },
    /// Answered with [`Event::Fonts`].
    ListFonts,
    /// Asks for the file of a new font; the text is the title of the question.
    /// Answered with [`Event::Fonts`] and [`Event::FontAdded`].
    ChooseFont(String),
    /// Ends the wait of every roll that still has to wait. They stay in the
    /// Lab until the user develops them.
    ReleaseRolls,
    /// Asks for a folder and copies the developed photos there.
    Export {
        id: RollId,
        /// Adds the camera's own JPEGs in a zip file.
        originals: bool,
        /// The title of the window that asks for the folder.
        title: String,
    },
    /// Copies the developed photos to the pictures of the phone.
    SaveToGallery(RollId),
    /// Gets photos ready for other apps. Answered with [`Event::Share`].
    Share {
        id: RollId,
        /// Their places in [`RollDetails::photos`].
        photos: Vec<usize>,
        /// Packs them into one zip file.
        zip: bool,
    },
    /// Stops an export, saving to the gallery or the packing of a zip file.
    CancelExport,
    /// Shows the files of a roll in the file manager.
    ShowFolder(RollId),
    /// Opens the folder that gets new rolls in the file manager.
    ShowPhotoFolder,
    /// Asks the user for another one. Answered with [`Event::PhotoFolder`] if
    /// they choose one. The text is the title of the question.
    ChoosePhotoFolder(String),
    /// The same for the folder with the filters.
    ShowFilterFolder,
    ChooseFilterFolder(String),
    /// Looks for new filters. Answered with [`Event::Films`] if there is
    /// something new, and always once at the start.
    ListFilms,
    /// Asks for the picture of a new filter; the text is the title of the
    /// question. Answered with [`Event::Filter`].
    ChooseFilter(String),
    /// Opens the user's own filter with this [key](Film::key). Answered in the
    /// same way.
    EditFilter(String),
    /// The photos from which a filter can be made. Answered with
    /// [`Event::Originals`].
    ListOriginals,
    /// The films that a new filter can start from. Answered with
    /// [`Event::Starts`].
    ListStarts,
    /// Makes a filter out of its recipe. Answered with [`Event::Filter`].
    MakeFilter {
        /// The key of the film that is changed; `None` for a new one.
        film: Option<String>,
        details: FilterDetails,
    },
    /// Makes a filter and saves it where the user wants, without its details.
    ExportFilter {
        details: FilterDetails,
        /// The title of the window that asks for the file.
        title: String,
    },
    /// Answered with [`Event::FilterSaved`] if it worked.
    SaveFilter(FilterDraft),
    /// Moves the filter to the Recycle Bin. Developed photos stay as they are.
    RemoveFilter(String),
    SaveSettings(Settings),
    /// What a notification says about a roll that is ready. Send it first.
    SetReminderText(String),
    /// Look for cameras, or stop looking. Sending `true` again tries again
    /// after a problem. Answered with [`Event::Nearby`].
    LookForCameras(bool),
    /// Owns cameras with a new key from now on. A camera that knows the old
    /// one has to be reset. Answered with [`Event::Owner`].
    NewKey,
    /// The same with the key of another device.
    UseKey(OwnerToken),
    /// Moves the photos from a camera to the Lab. Ends with
    /// [`Event::TransferEnded`].
    Transfer(Order),
    /// The same with a saved network. The order needs only its name.
    TransferWithSaved(Order),
    CancelTransfer,
    /// Takes a photo after a while. Answered with [`Event::SelfTimer`]; does
    /// nothing while another one is on its way.
    StartSelfTimer(timer::Order),
    CancelSelfTimer,
    /// Deletes a saved network by its name.
    ForgetNetwork(String),
}

/// Something the frontend should show.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// All rolls, newest first.
    Library(Vec<RollSummary>),
    /// The library as a whole cannot be read.
    LibraryFailed(Problem),
    Opened(RollDetails),
    Developing {
        done: usize,
        total: usize,
    },
    /// Developing ended, one way or another.
    Developed {
        id: RollId,
        outcome: Outcome,
    },
    Editing(Workspace),
    /// The edits were saved and the photos developed, or nothing was changed.
    EditsSaved {
        id: RollId,
        outcome: Outcome,
    },
    /// The file names of all fonts that the user added.
    Fonts(Vec<String>),
    /// The file name of a new one.
    FontAdded(String),
    /// Files are being copied.
    Exporting {
        done: usize,
        total: usize,
    },
    /// Copying ended; a notice tells how. Also sent if no folder was chosen.
    ExportEnded,
    /// These files can be shared now. The frontend opens the [`ShareSheet`],
    /// because that has to happen on the thread of its window.
    Share {
        title: String,
        files: Vec<PathBuf>,
    },
    Nearby(Nearby),
    /// The key with which this app owns cameras; `None` if it cannot be read
    /// or saved. Sent at the start and after every change.
    Owner(Option<OwnerToken>),
    /// Names of the saved networks, the last used one first. Sent at the start
    /// and after every change. The passwords stay in the engine.
    Networks(Vec<String>),
    Transfer(Update),
    TransferEnded(TransferOutcome),
    SelfTimer(timer::Update),
    /// New rolls go into this folder.
    PhotoFolder(PathBuf),
    /// The filters are read from this folder.
    FilterFolder(PathBuf),
    /// All films to choose from.
    Films(Vec<Film>),
    /// A filter that can be changed and saved now.
    Filter(FilterDraft),
    /// A filter that was made in the app. Its colours can be changed again.
    Recipe {
        /// The key of the film.
        film: String,
        details: FilterDetails,
    },
    Originals(Vec<Originals>),
    /// The films whose filters can be used.
    Starts(Vec<Film>),
    /// The key of the film. If it is new, it was in [`Event::Films`] before.
    FilterSaved(String),
    Notice(Notice),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(Film),
    /// This film has no filter yet, so the look of the app was used.
    DoneWithSample(Film),
    Cancelled,
    Failed(Problem),
}

/// A roll in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollSummary {
    pub id: RollId,
    pub title: String,
    /// The title without a name from the user.
    pub default_title: String,
    /// The name the user chose, if any.
    pub name: Option<String>,
    pub date: Day,
    /// The film that was in the camera, if known.
    pub film: Option<String>,
    /// The name of the film it was developed with.
    pub developed_with: Option<String>,
    pub photos: usize,
    /// In the Gallery if true, else in the Lab.
    pub developed: bool,
    /// Films work on the camera's JPEGs. A roll with only DNGs has none.
    pub can_develop: bool,
    /// Hours until it can be developed, if it has to wait.
    pub hours_left: Option<u8>,
    /// The first photos of a developed roll.
    pub previews: Vec<PathBuf>,
}

/// A roll with all its photos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollDetails {
    pub id: RollId,
    pub title: String,
    /// The film to suggest when developing again.
    pub film: Option<Film>,
    /// The name of the film it was developed with.
    pub developed_with: Option<String>,
    pub photos: Vec<Photo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    /// The best version there is; `None` if no file is left.
    pub path: Option<PathBuf>,
    /// The camera's own JPEG, if it is still there.
    pub original: Option<PathBuf>,
    /// The raw negative was downloaded too.
    pub raw: bool,
    /// The user changed more than the film.
    pub edited: bool,
    /// There is a frame around it.
    pub framed: bool,
}

/// The key of the film whose photos are shown: the one that the roll was
/// developed with, or else the one in the camera.
fn shown_film(roll: &Roll) -> Option<String> {
    let name = roll.developed_film.as_deref();
    name.or(roll.film_type_name.as_deref()).map(Film::key_of)
}

/// How many photos a roll shows in a list.
pub const PREVIEWS: usize = 3;

enum Message {
    Command(Box<Command>),
    Progress(usize, usize),
    Staged(Result<Staged, DevelopError>),
    Camera(CameraMessage),
    Export(ExportMessage),
    PhotoFolder(folder::Answer),
    FilterFolder(folder::Answer),
    Filter(folder::Answer),
    Font(folder::Answer),
    FilterFile(folder::Answer, films::Finished),
    Quit,
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// The running engine. Dropping it stops developing and waits for the end.
pub struct App {
    messages: mpsc::Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl App {
    /// `emit` is called on background threads and must not block.
    pub fn start(services: Services, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let (messages, inbox) = mpsc::channel();
        let mut engine = Engine {
            services,
            emit: Arc::new(emit),
            messages: messages.clone(),
            shown: None,
            job: None,
            export: None,
            camera: CameraState::default(),
            settings: Settings::default(),
            waiting: Waiting::default(),
            choosing: false,
            films: Vec::new(),
        };
        let thread = thread::spawn(move || engine.run(&inbox));
        Self {
            messages,
            thread: Some(thread),
        }
    }

    pub fn send(&self, command: Command) {
        // Fails only if the engine crashed, which the log already shows.
        let _ = self.messages.send(Message::Command(Box::new(command)));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the engine crashed");
        }
    }
}

struct Engine {
    services: Services,
    emit: Emit,
    messages: mpsc::Sender<Message>,
    /// The last list that was sent, to leave out updates without changes.
    shown: Option<Vec<RollSummary>>,
    job: Option<DevelopJob>,
    export: Option<ExportJob>,
    camera: CameraState,
    settings: Settings,
    waiting: Waiting,
    /// A question for a file or a folder is open.
    choosing: bool,
    /// The last ones that were sent.
    films: Vec<Film>,
}

/// The roll that is being developed. Only one at a time.
struct DevelopJob {
    id: RollId,
    film: Film,
    /// These are single photos with new edits.
    edits: bool,
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Engine {
    fn run(&mut self, inbox: &mpsc::Receiver<Message>) {
        self.settings = self.services.settings.load();
        self.load_photo_folder();
        self.load_filter_folder();
        self.load_owner();
        self.load_networks();
        loop {
            let message = match [self.next_check(), self.next_roll_check()]
                .into_iter()
                .flatten()
                .min()
            {
                Some(time) => match inbox.recv_timeout(time) {
                    Err(RecvTimeoutError::Timeout) => {
                        self.check_cameras();
                        self.check_rolls();
                        continue;
                    }
                    message => message.ok(),
                },
                None => inbox.recv().ok(),
            };
            let Some(message) = message else { break };
            match message {
                Message::Command(command) => self.handle(*command),
                Message::Progress(done, total) => self.emit(Event::Developing { done, total }),
                Message::Staged(result) => self.finish_developing(result),
                Message::Camera(message) => self.handle_camera(message),
                Message::Export(message) => self.handle_export(message),
                Message::PhotoFolder(chosen) => self.take_photo_folder(chosen),
                Message::FilterFolder(chosen) => self.take_filter_folder(chosen),
                Message::Filter(chosen) => self.take_filter(chosen),
                Message::Font(chosen) => self.take_font(chosen),
                Message::FilterFile(chosen, filter) => self.write_filter(chosen, &filter),
                Message::Quit => break,
            }
        }
        self.stop_camera(inbox);
        self.stop_self_timer();
        self.stop_export();
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            let finished = job.thread.join().is_ok();
            // It may have finished just now, too late to be used.
            if let Err(error) = self.services.store.discard_staged(&job.id) {
                tracing::warn!(%error, finished, "unfinished photos could not be deleted");
            }
        }
    }

    fn emit(&self, event: Event) {
        (self.emit)(event);
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Refresh => self.refresh(),
            Command::Open(id) => self.open(&id),
            Command::Rename(id, name) => self.rename(&id, &name),
            Command::Delete(id) => self.delete(&id),
            Command::Develop(id, film) => self.develop(id, film),
            Command::CancelDeveloping => {
                if let Some(job) = &self.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Command::Edit(id) => self.start_editing(&id),
            Command::SaveEdits { id, photos } => self.save_edits(id, photos),
            Command::ExportPhoto {
                id,
                photo,
                edits,
                title,
            } => self.export_photo(&id, photo, edits, title),
            Command::ListFonts => self.list_fonts(),
            Command::ChooseFont(title) => self.choose_font(title),
            Command::ReleaseRolls => self.release_rolls(),
            Command::Export {
                id,
                originals,
                title,
            } => self.export(&id, originals, title),
            Command::SaveToGallery(id) => self.save_to_gallery(&id),
            Command::Share { id, photos, zip } => self.share(&id, &photos, zip),
            Command::CancelExport => self.cancel_export(),
            Command::ShowFolder(id) => self.show_folder(&id),
            Command::ShowPhotoFolder => self.show_photo_folder(),
            Command::ChoosePhotoFolder(title) => self.choose_photo_folder(title),
            Command::ShowFilterFolder => self.show_filter_folder(),
            Command::ChooseFilterFolder(title) => self.choose_filter_folder(title),
            Command::ListFilms => self.list_films(),
            Command::ChooseFilter(title) => self.choose_filter(title),
            Command::EditFilter(key) => self.edit_filter(&key),
            Command::ListOriginals => self.list_originals(),
            Command::ListStarts => self.list_starts(),
            Command::MakeFilter { film, details } => self.make_filter(film, details),
            Command::ExportFilter { details, title } => self.export_filter(&details, title),
            Command::SaveFilter(draft) => self.save_filter(draft),
            Command::RemoveFilter(key) => self.remove_filter(&key),
            Command::SaveSettings(mut settings) => {
                // Chosen in another way.
                settings.photo_folders = self.settings.photo_folders.clone();
                settings.filter_folder = self.settings.filter_folder.clone();
                if let Err(error) = self.services.settings.save(&settings) {
                    self.report(Task::SaveSettings, &error);
                }
                let before = std::mem::replace(&mut self.settings, settings);
                self.settings_changed(before);
            }
            Command::SetReminderText(text) => self.set_reminder_text(text),
            Command::LookForCameras(wanted) => self.look_for_cameras(wanted),
            Command::NewKey => self.change_key(None),
            Command::UseKey(token) => self.change_key(Some(token)),
            Command::Transfer(order) => self.transfer(order),
            Command::TransferWithSaved(order) => self.transfer_with_saved(order),
            Command::ForgetNetwork(name) => self.forget_network(&name),
            Command::CancelTransfer => self.cancel_transfer(),
            Command::StartSelfTimer(order) => self.start_self_timer(order),
            Command::CancelSelfTimer => self.cancel_self_timer(),
        }
    }

    fn refresh(&mut self) {
        let mut listing = match self.services.store.list() {
            Ok(listing) => listing,
            Err(error) => {
                tracing::error!(%error, "the library cannot be read");
                self.shown = None;
                return self.emit(Event::LibraryFailed((&error).into()));
            }
        };
        let first = self.shown.is_none();
        sort_newest_first(&mut listing.rolls);
        let rolls: Vec<_> = listing
            .rolls
            .iter()
            .map(|(id, roll)| self.summary(id, roll))
            .collect();
        if self.shown.as_ref() != Some(&rolls) {
            self.shown = Some(rolls.clone());
            self.emit(Event::Library(rolls));
        }
        self.watch(&listing.rolls);
        if first && !listing.unreadable.is_empty() {
            let count = listing.unreadable.len();
            self.emit(Event::Notice(Notice::UnreadableRolls(count)));
        }
    }

    fn summary(&self, id: &RollId, roll: &Roll) -> RollSummary {
        let film = shown_film(roll);
        let previews = if roll.developed {
            let paths = roll
                .frames
                .iter()
                .filter_map(|frame| self.best_file(id, frame, film.as_deref()));
            paths.take(PREVIEWS).collect()
        } else {
            Vec::new()
        };
        RollSummary {
            id: id.clone(),
            title: title(roll),
            default_title: default_title(roll),
            name: roll.name.clone(),
            date: Day::of(&roll.created_at),
            film: roll.film_type_name.as_ref().map(|name| {
                let film = Film::by_name(name);
                film.map_or_else(|| name.clone(), |film| film.label().to_owned())
            }),
            developed_with: self.listed_with(roll),
            photos: roll.frames.len(),
            developed: roll.developed,
            can_develop: roll.frames.iter().any(|frame| frame.jpg_downloaded),
            hours_left: self.hours_left(roll),
            previews,
        }
    }

    /// The version of a photo to show: with the film that has this key, with any
    /// film, or the camera's own JPG.
    fn best_file(&self, id: &RollId, frame: &Frame, film: Option<&str>) -> Option<PathBuf> {
        let store = &self.services.store;
        let current = film.and_then(|key| frame.developed.get(key));
        let recorded = current.into_iter().chain(frame.developed.values());
        recorded
            .filter_map(|path| store.find_developed(id, path))
            .next()
            .or_else(|| {
                let name = local_name(&frame.jpg_name)?;
                store
                    .find_developed(id, &developed_name(&name))
                    .or_else(|| self.original(id, frame))
            })
    }

    /// The camera's own JPG.
    fn original(&self, id: &RollId, frame: &Frame) -> Option<PathBuf> {
        let name = local_name(&frame.jpg_name)?;
        let store = &self.services.store;
        let original = store.file_path(id, RollFolder::Jpg, &name).ok()?;
        store.exists(&original).then_some(original)
    }

    /// The photos of a roll as the user sees them.
    fn photos(&self, id: &RollId, roll: &Roll) -> Vec<Photo> {
        let film = shown_film(roll);
        let border = self
            .film_of(roll)
            .filter(|_| roll.developed_film.is_some())
            .and_then(|film| film.details()?.border);
        let photo = |frame: &Frame| Photo {
            path: self.best_file(id, frame, film.as_deref()),
            original: self.original(id, frame),
            raw: frame.dng_downloaded,
            edited: !frame.edits.is_empty(),
            framed: frame
                .edits
                .border
                .or(border)
                .is_some_and(|border| border.is_there()),
        };
        roll.frames.iter().map(photo).collect()
    }

    fn open(&self, id: &RollId) {
        let Some(roll) = self.load(id) else { return };
        let film = self.film_of(&roll);
        let photos = self.photos(id, &roll);
        self.emit(Event::Opened(RollDetails {
            id: id.clone(),
            title: title(&roll),
            film,
            developed_with: self.developed_with(&roll),
            photos,
        }));
    }

    /// Tells the user if the roll is gone or damaged.
    fn load(&self, id: &RollId) -> Option<Roll> {
        match self.services.store.load(id) {
            Ok(Some(roll)) => Some(roll),
            Ok(None) => {
                self.emit(Event::Notice(Notice::RollGone));
                None
            }
            Err(error) => {
                self.report(Task::ReadRoll, &error);
                None
            }
        }
    }

    fn report<'a, E>(&self, task: Task, error: &'a E)
    where
        E: std::error::Error,
        &'a E: Into<Problem>,
    {
        tracing::error!(%error, ?task, "failed");
        self.emit(Event::Notice(Notice::Failed(task, error.into())));
    }

    fn is_developing(&self, id: &RollId) -> bool {
        self.job.as_ref().is_some_and(|job| job.id == *id)
    }

    fn rename(&mut self, id: &RollId, name: &str) {
        let Some(mut roll) = self.load(id) else {
            return;
        };
        rename(&mut roll, name);
        if let Err(error) = self.services.store.save(id, &roll) {
            self.report(Task::Rename, &error);
        }
        self.refresh();
    }

    fn delete(&mut self, id: &RollId) {
        if self.is_developing(id) {
            return self.emit(Event::Notice(Notice::RollBusy));
        }
        if self.is_transferring(id) {
            return self.emit(Event::Notice(Notice::RollIncomplete));
        }
        match self
            .services
            .trash
            .discard(&self.services.store.roll_dir(id))
        {
            Ok(()) => self.emit(Event::Notice(Notice::Recycled)),
            Err(TrashError::Cancelled) => {}
            Err(error) => self.report(Task::Delete, &error),
        }
        self.refresh();
    }

    fn show_folder(&self, id: &RollId) {
        let folder = self.services.store.roll_dir(id);
        if let Err(error) = self.services.folders.show(&folder) {
            self.report(Task::ShowFolder, &error);
        }
    }

    fn develop(&mut self, id: RollId, film: Option<Film>) {
        if self.job.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyDeveloping));
        }
        let Some(roll) = self.load(&id) else {
            let outcome = Outcome::Failed(Problem::RollUnreadable);
            return self.emit(Event::Developed { id, outcome });
        };
        if self.hours_left(&roll).is_some() {
            return self.emit(Event::Notice(Notice::RollWaiting));
        }
        // Whoever asks for a certain film should not get another one.
        let or_sample = film.is_none();
        let film = film
            .or_else(|| roll.film_type_name.as_deref().and_then(Film::by_name))
            .unwrap_or(Film::Classic);
        let style = Style {
            film,
            date_stamp: self.settings.date_stamp,
            or_sample,
            scope: Scope::Roll,
        };
        self.start_developing(id, roll, style);
    }

    /// Ends with a [`Message::Staged`].
    fn start_developing(&mut self, id: RollId, roll: Roll, style: Style) {
        let (film, edits) = (style.film.clone(), style.scope != Scope::Roll);
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (services, messages) = (self.services.clone(), self.messages.clone());
            let (id, cancel) = (id.clone(), cancel.clone());
            move || {
                let tools = edits::tools(&services);
                // The engine outlives this thread, so sending cannot fail.
                let mut progress = |done, total| {
                    let _ = messages.send(Message::Progress(done, total));
                };
                let result = develop::develop(tools, &id, &roll, style, &cancel, &mut progress);
                let _ = messages.send(Message::Staged(result));
            }
        });
        self.job = Some(DevelopJob {
            id,
            film,
            edits,
            cancel,
            thread,
        });
    }

    fn finish_developing(&mut self, result: Result<Staged, DevelopError>) {
        let Some(job) = self.job.take() else { return };
        let id = job.id;
        let used = result.and_then(|staged| {
            let film = staged.film().clone();
            self.use_developed(&id, staged).map(|()| film)
        });
        let outcome = match used {
            Ok(film) if film == job.film => Outcome::Done(film),
            Ok(_) => Outcome::DoneWithSample(job.film),
            Err(DevelopError::Cancelled) => Outcome::Cancelled,
            Err(error) => {
                tracing::error!(roll = %id, %error, "developing failed");
                Outcome::Failed((&error).into())
            }
        };
        if outcome != Outcome::Cancelled {
            self.refresh();
        }
        self.emit(if job.edits {
            Event::EditsSaved { id, outcome }
        } else {
            Event::Developed { id, outcome }
        });
    }

    fn use_developed(&self, id: &RollId, staged: Staged) -> Result<(), DevelopError> {
        let store = &*self.services.store;
        // Read again: the roll may have been renamed meanwhile.
        let missing = || StoreError::BadName(id.to_string());
        let mut roll = store.load(id)?.ok_or_else(missing)?;
        develop::commit(store, id, &mut roll, staged)?;
        store.save(id, &roll)?;
        Ok(())
    }
}
