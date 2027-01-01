//! Connects the window with the engine: passes on what the user does, and
//! shows what comes back.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_core::app::{
    App, Command, Event, Outcome, PREVIEWS, RollDetails, RollSummary, Services,
};
use flashback_core::film::Film;
use flashback_core::pictures::{Pictures, Ready, Request, Shape, Source};
use flashback_core::ports::filters::FilterDetails;
use flashback_core::ports::library::RollId;
use flashback_core::ports::settings::Settings;
use flashback_core::ports::sharing::ShareSheet;
use flashback_core::studio::{Preview, Studio, StudioError, Subject, Wish};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};

use crate::album::{Album, Marks};
use crate::camera::CameraPages;
use crate::editor::{Links, PhotoEditor};
use crate::filter_form::Form;
use crate::rows::{CardRows, PhotoRows, as_int, tiles};
use crate::sharing::Sharing;
use crate::texts::{self, place};
use crate::viewer::{PhotoViewer, Shown};
use crate::{
    AppWindow, Developing, Exporting, FilmCard, FilterForm, Library, Picker, Preferences, Roll,
    Shell, Texts, Theme, Viewer,
};

/// Memory for small pictures: about two screens full of tiles.
const ALBUM_LIMIT: usize = 32 * 1024 * 1024;
/// Smallest side of a photo tile in the roll page, unless three do not fit.
const SMALLEST_TILE: f32 = 180.0;
const FEWEST_COLUMNS: f32 = 3.0;
/// Smallest width of a roll card when there are several columns.
const SMALLEST_CARD: f32 = 400.0;
/// Pictures get their final size when resizing has paused for this long.
const RESIZE_PAUSE: Duration = Duration::from_millis(120);

enum News {
    App(Event),
    Picture(Ready),
    /// What the filter in the editor does, and the number of the editor.
    Preview(u32, Box<Wish>, Result<Preview, StudioError>),
}

/// Lets a window show and change the library. Everything stops when the window
/// is dropped.
pub fn connect(window: &AppWindow, services: &Services) {
    let (sender, news) = mpsc::channel();
    let scheduled = Arc::new(AtomicBool::new(false));
    let send = {
        let (window, scheduled) = (window.as_weak(), scheduled.clone());
        move |item| {
            let _ = sender.send(item);
            // One wake-up is enough for everything that arrives until then.
            if !scheduled.swap(true, Ordering::AcqRel) {
                // Fails only when the app closes, or in tests, which ask for
                // the news themselves.
                let _ = window.upgrade_in_event_loop(|window| window.invoke_events_ready());
            }
        }
    };
    // Before anything is drawn, so that the colours do not change on screen.
    let settings = services.settings.load();
    let theme = window.global::<Theme>();
    if usize::from(settings.camera) < theme.get_looks().row_count() {
        theme.set_camera(settings.camera.into());
    }
    theme.set_night(settings.dark);
    let preferences = window.global::<Preferences>();
    preferences.set_film_mode(settings.film_mode);
    preferences.set_notify(settings.notify);
    preferences.set_date_stamp(settings.date_stamp);
    let app = Rc::new(App::start(services.clone(), {
        let send = send.clone();
        move |event| send(News::App(event))
    }));
    let pictures = Rc::new(Pictures::start(services, {
        let send = send.clone();
        move |ready| send(News::Picture(ready))
    }));

    let save = {
        let (window, app) = (window.as_weak(), app.clone());
        move || {
            if let Some(window) = window.upgrade() {
                app.send(Command::SaveSettings(settings_of(&window)));
            }
        }
    };
    theme.on_chosen(save.clone());
    preferences.on_changed(save);
    preferences.on_show_photo_folder({
        let app = app.clone();
        move || app.send(Command::ShowPhotoFolder)
    });
    preferences.on_choose_photo_folder({
        let (window, app) = (window.as_weak(), app.clone());
        move || {
            if let Some(window) = window.upgrade() {
                let title = window.global::<Texts>().invoke_save_photos_in();
                app.send(Command::ChoosePhotoFolder(title.into()));
            }
        }
    });
    preferences.on_show_filter_folder({
        let app = app.clone();
        move || app.send(Command::ShowFilterFolder)
    });
    preferences.on_choose_filter_folder({
        let (window, app) = (window.as_weak(), app.clone());
        move || {
            if let Some(window) = window.upgrade() {
                let title = window.global::<Texts>().invoke_find_filters_in();
                app.send(Command::ChooseFilterFolder(title.into()));
            }
        }
    });
    let reminder = window.global::<Texts>().invoke_roll_ready();
    app.send(Command::SetReminderText(reminder.into()));

    let album = Album::new(pictures.clone(), ALBUM_LIMIT);
    let version = Rc::new(Cell::new(0));
    let camera = CameraPages::connect(window, {
        let app = app.clone();
        move |command| app.send(command)
    });
    let open: Rc<RefCell<Option<RollDetails>>> = Rc::default();
    let sharing = Sharing::connect(window, {
        let (app, open) = (app.clone(), open.clone());
        move |photos, zip| {
            if let Some(roll) = open.borrow().as_ref() {
                let id = roll.id.clone();
                app.send(Command::Share { id, photos, zip });
            }
        }
    });
    let form = Form::connect(window, album.clone(), {
        let app = app.clone();
        move |command| app.send(command)
    });
    let viewer = PhotoViewer::new(window.as_weak(), pictures, version.clone());
    let links = Links {
        send: Box::new({
            let app = app.clone();
            move |command| app.send(command)
        }),
        start: Box::new({
            let services = services.clone();
            move |number| {
                let send = send.clone();
                Studio::start(&services, move |wish, preview| {
                    send(News::Preview(number, Box::new(wish), preview));
                })
            }
        }),
        left: Box::new({
            let viewer = viewer.clone();
            move |photo| viewer.follow(photo)
        }),
        notify: Box::new({
            let window = window.as_weak();
            move |text| {
                if let Some(window) = window.upgrade() {
                    notify(&window, text);
                }
            }
        }),
    };
    let editor = PhotoEditor::connect(window, album.clone(), version.clone(), links);
    let controller = Rc::new(Controller {
        window: window.as_weak(),
        app,
        camera,
        news,
        scheduled,
        lab: CardRows::new(album.clone(), version.clone()),
        gallery: CardRows::new(album.clone(), version.clone()),
        photos: PhotoRows::new(album.clone(), version.clone()),
        viewer,
        to_edit: RefCell::default(),
        album,
        version,
        open,
        films: RefCell::new(Film::ALL.to_vec()),
        card: Cell::new(0.0),
        form,
        editor,
        sharing,
        share_sheet: services.share_sheet.clone(),
        resize: Timer::default(),
        width: Cell::new(0.0),
    });

    window
        .global::<Library>()
        .set_lab(controller.lab.clone().into());
    window
        .global::<Library>()
        .set_gallery(controller.gallery.clone().into());
    window
        .global::<Roll>()
        .set_rows(controller.photos.clone().into());
    window.on_events_ready(controller.call(Controller::take_news));
    window.on_resized(controller.call(Controller::layout_cards));
    controller.connect_library(window);
    controller.connect_roll(window);
    controller.connect_viewer(window);
    controller.layout_cards();
    controller.app.send(Command::Refresh);
    // The Camera page is the first one.
    controller.app.send(Command::LookForCameras(true));
}

/// What is chosen now.
fn settings_of(window: &AppWindow) -> Settings {
    let theme = window.global::<Theme>();
    let preferences = window.global::<Preferences>();
    Settings {
        camera: theme.get_camera().try_into().unwrap_or_default(),
        dark: theme.get_night(),
        film_mode: preferences.get_film_mode(),
        notify: preferences.get_notify(),
        date_stamp: preferences.get_date_stamp(),
        // The engine knows them, and keeps them.
        photo_folders: Vec::new(),
        filter_folder: None,
    }
}

struct Controller {
    window: Weak<AppWindow>,
    app: Rc<App>,
    camera: Rc<CameraPages>,
    news: mpsc::Receiver<News>,
    /// The window will soon ask for the news.
    scheduled: Arc<AtomicBool>,
    lab: Rc<CardRows>,
    gallery: Rc<CardRows>,
    photos: Rc<PhotoRows>,
    viewer: Rc<PhotoViewer>,
    /// The original of the photo that the user wants to edit.
    to_edit: RefCell<Option<PathBuf>>,
    album: Rc<Album>,
    /// Goes up when photo files were replaced.
    version: Rc<Cell<u32>>,
    open: Rc<RefCell<Option<RollDetails>>>,
    /// All films to choose from.
    films: RefCell<Vec<Film>>,
    /// Side of a film in the picker.
    card: Cell<f32>,
    form: Rc<Form>,
    editor: Rc<PhotoEditor>,
    sharing: Rc<Sharing>,
    share_sheet: Arc<dyn ShareSheet>,
    resize: Timer,
    /// Of the photo grid.
    width: Cell<f32>,
}

impl Controller {
    /// A callback for the window.
    fn call(self: &Rc<Self>, action: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let this = self.clone();
        move || action(&this)
    }

    /// A callback for the window with the id of a roll.
    fn command(
        self: &Rc<Self>,
        command: impl Fn(RollId) -> Command + 'static,
    ) -> impl Fn(slint::SharedString) + 'static {
        let this = self.clone();
        move |id| {
            // The id comes from us, so it is valid.
            if let Some(id) = RollId::new(&id) {
                this.app.send(command(id));
            }
        }
    }

    fn save_to_gallery(&self, id: RollId) {
        self.with(|window| window.global::<Exporting>().set_to_gallery(true));
        self.app.send(Command::SaveToGallery(id));
    }

    fn connect_library(self: &Rc<Self>, window: &AppWindow) {
        let library = window.global::<Library>();
        library.on_refresh(self.call(|this| this.app.send(Command::Refresh)));
        library.on_open(self.command(Command::Open));
        library.on_delete(self.command(Command::Delete));
        library.on_show_folder(self.command(Command::ShowFolder));
        library.on_develop(self.command(|id| Command::Develop(id, None)));
        library.on_rename({
            let this = self.clone();
            move |id, name| {
                if let Some(id) = RollId::new(&id) {
                    this.app.send(Command::Rename(id, name.into()));
                }
            }
        });
        library.on_release(self.call(|this| this.app.send(Command::ReleaseRolls)));
        library.on_export({
            let this = self.clone();
            move |id, with_originals| {
                if let Some(id) = RollId::new(&id) {
                    this.with(|window| {
                        let title = window.global::<Texts>().invoke_export_to().into();
                        window.global::<Exporting>().set_to_gallery(false);
                        this.app.send(Command::Export {
                            id,
                            originals: with_originals,
                            title,
                        });
                    });
                }
            }
        });
        library.on_save_to_gallery({
            let this = self.clone();
            move |id| {
                if let Some(id) = RollId::new(&id) {
                    this.save_to_gallery(id);
                }
            }
        });
        window.global::<Exporting>().on_cancel(self.call(|this| {
            this.app.send(Command::CancelExport);
            this.with(|window| window.global::<Exporting>().set_cancelling(true));
        }));
        window.global::<Developing>().on_cancel(self.call(|this| {
            this.app.send(Command::CancelDeveloping);
            this.with(|window| window.global::<Developing>().set_cancelling(true));
        }));
    }

    fn connect_roll(self: &Rc<Self>, window: &AppWindow) {
        let roll = window.global::<Roll>();
        roll.on_close(self.call(|this| this.close_roll()));
        roll.on_choose_film(self.call(|this| this.choose_film()));
        roll.on_save_to_gallery(self.call(|this| {
            let id = this.open.borrow().as_ref().map(|roll| roll.id.clone());
            if let Some(id) = id {
                this.save_to_gallery(id);
            }
        }));
        roll.on_resized({
            let this = self.clone();
            move |width| {
                this.width.set(width);
                this.layout_photos();
            }
        });
        roll.on_show_photo({
            let this = self.clone();
            move |index| this.show_photo(usize::try_from(index).unwrap_or_default())
        });

        let picker = window.global::<Picker>();
        picker.on_close(self.call(|this| {
            this.with(|window| window.global::<Picker>().set_open(false));
        }));
        picker.on_resized({
            let this = self.clone();
            move |card| {
                this.card.set(card);
                this.load_samples();
            }
        });
        picker.on_refresh(self.call(|this| this.app.send(Command::ListFilms)));
        picker.on_confirm({
            let this = self.clone();
            move |index| this.redevelop(usize::try_from(index).unwrap_or_default())
        });
        let form = window.global::<FilterForm>();
        form.on_edit({
            let this = self.clone();
            move |index| {
                if let Some(film) = this.film(index) {
                    this.app.send(Command::EditFilter(film.key().to_owned()));
                }
            }
        });
        form.on_ask_to_remove({
            let this = self.clone();
            move |index| {
                if let Some(film) = this.film(index) {
                    this.form.ask_to_remove(film.key().to_owned(), film.label());
                }
            }
        });
    }

    fn connect_viewer(self: &Rc<Self>, window: &AppWindow) {
        let viewer = window.global::<Viewer>();
        viewer.on_close(self.call(|this| this.viewer.close()));
        viewer.on_edit(self.call(|this| {
            if let (Some(original), Some(roll)) =
                (this.viewer.original(), this.open.borrow().as_ref())
            {
                this.to_edit.replace(Some(original));
                this.app.send(Command::Edit(roll.id.clone()));
            }
        }));
        viewer.on_zoom_ended(self.call(|this| this.viewer.zoom_ended()));
        viewer.on_step({
            let this = self.clone();
            move |by| this.viewer.step(by)
        });
        viewer.on_resized({
            let this = self.clone();
            move |width, height| {
                this.viewer
                    .resized((this.pixels(width), this.pixels(height)));
            }
        });
        viewer.on_look_at({
            let this = self.clone();
            move |left, top, width, height| this.viewer.look_at([left, top, width, height])
        });
    }

    fn with(&self, change: impl FnOnce(&AppWindow)) {
        if let Some(window) = self.window.upgrade() {
            change(&window);
        }
    }

    fn scale(&self) -> f32 {
        self.window
            .upgrade()
            .map_or(1.0, |window| window.window().scale_factor())
    }

    fn pixels(&self, length: f32) -> u32 {
        (length * self.scale()).round() as u32
    }

    fn take_news(self: &Rc<Self>) {
        self.scheduled.store(false, Ordering::Release);
        while let Ok(news) = self.news.try_recv() {
            match news {
                News::App(event) => self.show(event),
                News::Preview(number, wish, preview) => {
                    self.editor.deliver(number, &wish, preview);
                }
                News::Picture(Ready::Zoom(zoom, picture)) => {
                    self.viewer.deliver_zoom(&zoom, &picture);
                }
                News::Picture(Ready::Picture(request, picture)) => {
                    let album = match (&request.source, request.shape) {
                        (Source::Photo { .. }, Shape::Fit(..)) => self.viewer.album(),
                        _ => &self.album,
                    };
                    album.deliver(request, picture.as_ref());
                }
            }
        }
    }

    fn show(self: &Rc<Self>, event: Event) {
        match event {
            Event::Library(rolls) => self.show_library(rolls),
            Event::LibraryFailed(reason) => {
                self.show_library(Vec::new());
                self.with(|window| {
                    let reason = texts::problem(&window.global(), &reason);
                    window.global::<Library>().set_error(reason);
                });
            }
            Event::Opened(details) => self.show_roll(details),
            Event::Developing { done, total } => self.with(|window| {
                let developing = window.global::<Developing>();
                developing.set_done(as_int(done));
                developing.set_total(as_int(total));
                if !developing.get_running() {
                    developing.set_cancelling(false);
                    developing.set_ending(false);
                    developing.set_running(true);
                }
            }),
            Event::Developed { id, outcome } => self.developed(id, outcome),
            Event::Exporting { done, total } => self.with(|window| {
                let exporting = window.global::<Exporting>();
                exporting.set_done(as_int(done));
                exporting.set_total(as_int(total));
                if !exporting.get_running() {
                    exporting.set_cancelling(false);
                    exporting.set_running(true);
                }
            }),
            Event::ExportEnded => {
                self.with(|window| window.global::<Exporting>().set_running(false));
            }
            Event::Share { title, files } => match self.share_sheet.show(&title, &files) {
                Ok(()) => self.sharing.set_open(false),
                Err(error) => {
                    tracing::error!(%error, "the share window does not open");
                    self.notify(|texts| {
                        let reason = slint::format!("{error}");
                        texts.invoke_because(texts.invoke_share(), reason)
                    });
                }
            },
            Event::Nearby(nearby) => self.camera.show_nearby(nearby),
            Event::Owner(key) => self.camera.show_owner(key),
            Event::Networks(names) => self.camera.show_networks(&names),
            Event::Transfer(update) => self.camera.show_transfer(update),
            Event::TransferEnded(outcome) => self.camera.transfer_ended(outcome),
            Event::SelfTimer(update) => self.camera.show_self_timer(update),
            Event::PhotoFolder(folder) => self.with(|window| {
                let folder = place(&folder);
                window.global::<Preferences>().set_photo_folder(folder);
            }),
            Event::FilterFolder(folder) => {
                // The samples of the film looks may be different now.
                self.version.set(self.version.get().wrapping_add(1));
                self.album.clear();
                self.gallery.reset();
                self.with(|window| {
                    let folder = place(&folder);
                    window.global::<Preferences>().set_filter_folder(folder);
                });
            }
            Event::Films(films) => self.show_films(films),
            Event::Filter(draft) => self.form.open(draft),
            Event::Recipe { film, details } => self.adjust_filter(film, details),
            Event::Originals(rolls) => self.editor.set_originals(rolls),
            Event::Starts(films) => self.editor.set_starts(films),
            Event::FilterSaved(key) => {
                self.form.close();
                self.editor.filter_saved();
                // Its colours may be new, although its name is not.
                self.album.forget_films();
                if self
                    .window
                    .upgrade()
                    .is_some_and(|window| window.global::<Picker>().get_open())
                {
                    self.load_samples();
                }
                self.select_film(&key);
            }
            Event::Editing(roll) => {
                // The user may have closed the photo meanwhile.
                if let Some(original) = self.to_edit.take()
                    && self.viewer.is_open()
                {
                    self.editor.open_roll(roll, &original);
                }
            }
            Event::EditsSaved { id, outcome } => self.edits_saved(id, &outcome),
            Event::Fonts(fonts) => self.editor.set_fonts(fonts),
            Event::FontAdded(font) => self.editor.font_added(font),
            Event::Notice(notice) => self.notify(|texts| texts::notice(texts, &notice)),
        }
    }

    fn notify(&self, text: impl FnOnce(&Texts) -> SharedString) {
        self.with(|window| notify(window, text(&window.global())));
    }

    fn show_library(&self, rolls: Vec<RollSummary>) {
        let (developed, waiting): (Vec<_>, Vec<_>) =
            rolls.into_iter().partition(|roll| roll.developed);
        self.with(|window| {
            let library = window.global::<Library>();
            library.set_lab_count(as_int(waiting.len()));
            let not_yet = waiting.iter().filter(|roll| roll.hours_left.is_some());
            library.set_waiting_count(as_int(not_yet.count()));
            library.set_gallery_count(as_int(developed.len()));
            library.set_error(slint::SharedString::default());
            library.set_loading(false);
        });
        self.lab.set(waiting);
        self.gallery.set(developed);
    }

    /// Chooses the number of columns in Lab and Gallery.
    fn layout_cards(self: &Rc<Self>) {
        self.with(|window| {
            let theme = window.global::<Theme>();
            let (gap, scale) = (theme.get_card_gap(), window.window().scale_factor());
            let width =
                window.window().size().to_logical(scale).width - 2.0 * theme.get_page_margin();
            let columns = ((width + gap) / (SMALLEST_CARD + gap)).floor().max(1.0);
            // The prints with their gaps and white edges, with whole pixels.
            let prints = PREVIEWS as f32;
            let card = (width - (columns - 1.0) * gap) / columns;
            let row = card - 2.0 * theme.get_space_16() - (prints - 1.0) * theme.get_space_8();
            let side = row / prints - 2.0 * theme.get_print_edge();
            let side = side.clamp(1.0, theme.get_largest_preview());
            let side = (side * scale).floor() as u32;
            for rows in [&self.lab, &self.gallery] {
                let changed = rows.grid.columns.replace(columns as usize) != columns as usize;
                if rows.grid.picture_side.replace(side) != side || changed {
                    rows.reset();
                }
            }
            let library = window.global::<Library>();
            library.set_columns(columns as i32);
            library.set_preview_size(side as f32 / scale);
        });
    }

    fn show_roll(&self, details: RollDetails) {
        self.with(|window| {
            let roll = window.global::<Roll>();
            roll.set_title((&details.title).into());
            roll.set_film(details.developed_with.as_deref().unwrap_or_default().into());
            roll.set_count(as_int(details.photos.len()));
            self.photos.set(details.photos.clone());
            self.sharing.set_photos(&details.photos);
            if self.viewer.is_open() {
                // Some of its photos were edited.
                self.viewer.renew(shown(&details).collect());
            }
            self.open.replace(Some(details));
            roll.set_open(true);
        });
    }

    fn close_roll(&self) {
        self.with(|window| window.global::<Roll>().set_open(false));
        self.open.take();
        self.photos.set(Vec::new());
        self.sharing.set_photos(&[]);
    }

    /// Fills the width with square tiles whose sides are whole screen pixels,
    /// so that pictures are drawn exactly as they were prepared.
    fn layout_photos(self: &Rc<Self>) {
        self.with(|window| {
            let roll = window.global::<Roll>();
            let scale = window.window().scale_factor();
            let (width, gap) = (self.width.get() * scale, (10.0 * scale).round());
            let columns = ((width + gap) / (SMALLEST_TILE * scale + gap))
                .floor()
                .max(FEWEST_COLUMNS);
            let side = ((width - (columns - 1.0) * gap) / columns).floor().max(1.0);
            roll.set_columns(columns as i32);
            roll.set_gap(gap / scale);
            roll.set_tile_size(side / scale);

            let grid = &self.photos.grid;
            let new_columns = grid.columns.replace(columns as usize) != columns as usize;
            if grid.picture_side.get() <= 1 {
                grid.picture_side.set(side as u32);
                self.photos.reset();
                return;
            }
            if new_columns {
                self.photos.reset();
            }
            if grid.picture_side.get() == side as u32 {
                return;
            }
            // Until then the pictures are stretched.
            let this = Rc::downgrade(self);
            self.resize
                .start(TimerMode::SingleShot, RESIZE_PAUSE, move || {
                    if let Some(this) = this.upgrade() {
                        this.photos.grid.picture_side.set(side as u32);
                        this.photos.reset();
                    }
                });
        });
    }

    fn show_photo(&self, index: usize) {
        let open = self.open.borrow();
        let Some(roll) = open.as_ref() else { return };
        // The viewer leaves out photos without a file.
        if roll
            .photos
            .get(index)
            .is_none_or(|photo| photo.path.is_none())
        {
            return;
        }
        let before = roll
            .photos
            .iter()
            .take(index)
            .filter(|photo| photo.path.is_some())
            .count();
        let photos = shown(roll).collect();
        self.viewer.open(roll.title.clone(), photos, before);
    }

    /// Opens a filter that was made in the app, with a photo of the open roll.
    fn adjust_filter(&self, key: String, details: FilterDetails) {
        let open = self.open.borrow();
        let photos = open.iter().flat_map(|roll| &roll.photos);
        let original = photos.filter_map(|photo| photo.original.clone()).next();
        let subject = original.map_or(Subject::Scene, Subject::File);
        let from = details.recipe.as_ref().and_then(|recipe| {
            let films = self.films.borrow();
            let from = recipe.from.as_deref()?;
            films.iter().find(|film| film.key() == from).cloned()
        });
        self.editor
            .open_filter(Some(key), Some(subject), from, details);
    }

    fn film(&self, index: i32) -> Option<Film> {
        let index = usize::try_from(index).ok()?;
        self.films.borrow().get(index).cloned()
    }

    fn choose_film(&self) {
        // There may be new files since the last time.
        self.album.forget_films();
        self.app.send(Command::ListFilms);
        self.with(|window| {
            let picker = window.global::<Picker>();
            picker.set_current(0);
            picker.set_open(true);
        });
        let film = self
            .open
            .borrow()
            .as_ref()
            .and_then(|roll| roll.film.clone());
        if let Some(film) = film {
            self.select_film(film.key());
        }
    }

    fn select_film(&self, key: &str) {
        let place = self
            .films
            .borrow()
            .iter()
            .position(|film| film.key() == key);
        if let Some(place) = place {
            self.with(|window| window.global::<Picker>().set_current(as_int(place)));
        }
    }

    /// Filters were added, changed or removed.
    fn show_films(&self, films: Vec<Film>) {
        self.with(|window| {
            let picker = window.global::<Picker>();
            let before = self.film(picker.get_current());
            let last = as_int(films.len().saturating_sub(1));
            self.films.replace(films);
            if picker.get_open() {
                self.load_samples();
                // Without it, its neighbour.
                picker.set_current(picker.get_current().min(last));
                if let Some(film) = before {
                    self.select_film(film.key());
                }
            }
        });
    }

    fn load_samples(&self) {
        let shape = Shape::Square(self.pixels(self.card.get()));
        let all = self.films.borrow();
        let samples = tiles(
            &self.album,
            all.iter().map(|film| {
                let source = Source::Sample(film.clone());
                (Some(Request { source, shape }), Marks::default())
            }),
        );
        let films = VecModel::default();
        for (index, film) in all.iter().enumerate() {
            let details = match film {
                Film::Own(own) => Some(&own.filter().details),
                _ => None,
            };
            films.push(FilmCard {
                label: film.label().into(),
                built_in: *film == Film::Sample,
                file: texts::filter_file(film),
                own: details.is_some(),
                description: details.map_or("", |details| &details.description).into(),
                author: details.map_or("", |details| &details.author).into(),
                samples: samples.clone(),
                index: as_int(index),
            });
        }
        self.with(|window| window.global::<Picker>().set_films(ModelRc::new(films)));
    }

    fn redevelop(&self, index: usize) {
        self.with(|window| window.global::<Picker>().set_open(false));
        let film = self.films.borrow().get(index).cloned();
        if let (Some(roll), Some(film)) = (self.open.borrow().as_ref(), film) {
            self.app.send(Command::Develop(roll.id.clone(), Some(film)));
        }
    }

    fn developed(&self, id: RollId, outcome: Outcome) {
        let ready = matches!(outcome, Outcome::Done(_) | Outcome::DoneWithSample(_));
        self.with(|window| {
            let developing = window.global::<Developing>();
            // Before the other, so that the animation goes on.
            developing.set_ending(ready);
            developing.set_running(false);
        });
        let open = self
            .open
            .borrow()
            .as_ref()
            .is_some_and(|roll| roll.id == id);
        let sample = matches!(outcome, Outcome::DoneWithSample(_));
        match outcome {
            Outcome::Done(film) | Outcome::DoneWithSample(film) => {
                self.version.set(self.version.get().wrapping_add(1));
                self.album.clear();
                self.gallery.reset();
                if sample {
                    self.notify(|texts| {
                        let file = texts::filter_file(&film);
                        texts.invoke_developed_with_sample(film.label().into(), file)
                    });
                } else if open {
                    self.notify(|texts| texts.invoke_developed_with(film.label().into()));
                }
                if open {
                    self.app.send(Command::Open(id));
                } else {
                    self.with(|window| window.set_current_section(2));
                }
            }
            Outcome::Cancelled => self.notify(|texts| texts.invoke_developing_cancelled()),
            Outcome::Failed(reason) => self.notify(|texts| {
                texts.invoke_because(texts.invoke_develop(), texts::problem(texts, &reason))
            }),
        }
    }
    fn edits_saved(self: &Rc<Self>, id: RollId, outcome: &Outcome) {
        let mut count = 1;
        self.with(|window| {
            let developing = window.global::<Developing>();
            developing.set_running(false);
            developing.set_saving(false);
            count = developing.get_total();
        });
        match outcome {
            Outcome::Done(_) | Outcome::DoneWithSample(_) => {
                self.version.set(self.version.get().wrapping_add(1));
                self.album.clear();
                self.gallery.reset();
                self.editor.close();
                self.app.send(Command::Open(id));
                self.notify(|texts| texts.invoke_edits_saved(count));
            }
            Outcome::Cancelled => self.notify(|texts| texts.invoke_saving_cancelled()),
            Outcome::Failed(reason) => self.notify(|texts| {
                texts.invoke_because(texts.invoke_save_edits(), texts::problem(texts, reason))
            }),
        }
    }
}

/// Shows a short message.
fn notify(window: &AppWindow, text: SharedString) {
    let shell = window.global::<Shell>();
    shell.set_message(text);
    shell.set_message_number(shell.get_message_number().wrapping_add(1));
}

/// The photos that the viewer can show. It leaves out those without a file.
fn shown(roll: &RollDetails) -> impl Iterator<Item = Shown> {
    roll.photos.iter().filter_map(|photo| {
        Some(Shown {
            path: photo.path.clone()?,
            original: photo.original.clone(),
            edited: photo.edited,
        })
    })
}
