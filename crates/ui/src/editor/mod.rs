//! The page that edits the photos of a roll, and that makes filters.

mod chooser;
mod connect;
mod controls;
mod date;
mod desk;
mod pasting;
mod tiles;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use flashback_core::app::{Command, Originals, Workspace};
use flashback_core::edit::{Draft, Layout};
use flashback_core::film::Film;
use flashback_core::pictures::{Edited, Request, Shape, Source};
use flashback_core::ports::edits::Crop;
use flashback_core::ports::filters::FilterDetails;
use flashback_core::studio::{Preview, Studio, StudioError, Subject, Wish};
use slint::{ComponentHandle as _, Image, SharedString, Timer, TimerMode, Weak};

use crate::album::{Album, Marks, to_image};
use crate::rows::{FRAMED, as_int, tiles};
use crate::{AppWindow, Developing, DialogKind, Editor, Shell, Texts, TileState};
pub(crate) use date::font_name;

use chooser::{FEWEST_COLUMNS, PhotoRows};
use desk::{Desk, Sheet, Task};
use tiles::LiveTiles;

/// Side of a film to start from, large enough for all windows.
const START: f32 = 96.0;
/// Smallest side of a photo in the list, unless three do not fit.
const SMALLEST_TILE: f32 = 116.0;
/// Space between two of them, and for the scroll bar, as in `chooser.slint`.
const GAP: f32 = 8.0;
const SCROLL_BAR: f32 = 12.0;
/// Side of a photo below the stage.
const STRIP_TILE: f32 = 64.0;
/// Small pictures wait until a slider rests.
const REST: Duration = Duration::from_millis(250);

/// The tabs of the page.
const LOOK: i32 = 0;
const CROP: i32 = 1;
const FRAME: i32 = 2;
const DATE: i32 = 3;

/// Makes the preview. The number tells its answers from those of an earlier one.
type Start = Box<dyn Fn(u32) -> Studio>;

/// What the editor needs from the rest of the page.
pub(crate) struct Links {
    pub(crate) send: Box<dyn Fn(Command)>,
    pub(crate) start: Start,
    /// The user goes back to this photo.
    pub(crate) left: Box<dyn Fn(&Path)>,
    pub(crate) notify: Box<dyn Fn(SharedString)>,
}

pub(crate) struct PhotoEditor {
    window: Weak<AppWindow>,
    album: Rc<Album>,
    /// Tells new versions of the files in a roll from the old ones.
    version: Rc<Cell<u32>>,
    links: Links,
    studio: RefCell<Option<Studio>>,
    session: Cell<u32>,
    desk: RefCell<Option<Desk>>,
    /// The last one, because most changes of a crop ask for nothing new.
    wish: RefCell<Option<Wish>>,
    /// A photo as the camera took it.
    original: RefCell<Option<(Subject, Image)>>,
    /// The space for the photo and for the date in screen pixels.
    area: Cell<(u32, u32)>,
    close_up: Cell<(u32, u32)>,
    /// Side of a photo to paste onto.
    paste_side: Cell<f32>,
    /// File names, after the digits of the app. `None` until they are needed.
    fonts: RefCell<Option<Vec<String>>>,
    chooser: Rc<PhotoRows>,
    strip: LiveTiles,
    paste: LiveTiles,
    orders: LiveTiles,
    samples: LiveTiles,
    rest: Timer,
    /// Until the page has its size.
    settle: Timer,
}

impl PhotoEditor {
    pub(crate) fn connect(
        window: &AppWindow,
        album: Rc<Album>,
        version: Rc<Cell<u32>>,
        links: Links,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            window: window.as_weak(),
            chooser: PhotoRows::new(album.clone()),
            strip: LiveTiles::new(album.clone()),
            paste: LiveTiles::new(album.clone()),
            orders: LiveTiles::new(album.clone()),
            samples: LiveTiles::new(album.clone()),
            album,
            version,
            links,
            studio: RefCell::default(),
            session: Cell::new(0),
            desk: RefCell::default(),
            wish: RefCell::default(),
            original: RefCell::default(),
            area: Cell::new((0, 0)),
            close_up: Cell::new((0, 0)),
            paste_side: Cell::new(0.0),
            fonts: RefCell::default(),
            rest: Timer::default(),
            settle: Timer::default(),
        });
        let editor = window.global::<Editor>();
        editor.set_photo_rows(this.chooser.clone().into());
        editor.set_strip(this.strip.model());
        editor.set_paste_tiles(this.paste.model());
        editor.set_date_samples(this.orders.model());
        editor.set_font_samples(this.samples.model());
        this.connect_page(&editor);
        this.connect_parts(&editor);
        this.connect_pasting(&editor);
        this.connect_chooser(&editor);
        this
    }

    fn call(self: &Rc<Self>, action: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let this = self.clone();
        move || action(&this)
    }

    fn with(&self, change: impl FnOnce(&AppWindow)) {
        if let Some(window) = self.window.upgrade() {
            change(&window);
        }
    }

    fn tell(&self, text: impl FnOnce(&Texts<'_>) -> SharedString) {
        self.with(|window| (self.links.notify)(text(&window.global())));
    }

    fn pixels(&self, length: f32) -> u32 {
        let window = self.window.upgrade();
        let scale = window.map_or(1.0, |window| window.window().scale_factor());
        (length * scale).round() as u32
    }

    fn tab(&self) -> i32 {
        let window = self.window.upgrade();
        window.map_or(LOOK, |window| window.global::<Editor>().get_tab())
    }

    fn on_sheet(&self, change: impl FnOnce(&mut Sheet)) {
        if let Some(sheet) = self.desk.borrow_mut().as_mut().and_then(Desk::sheet_mut) {
            change(sheet);
        }
    }

    // ---- Opening and leaving ----

    /// Opens the photos of a roll, starting with the one that has this original.
    pub(crate) fn open_roll(self: &Rc<Self>, roll: Workspace, original: &Path) {
        let title = roll.title.clone();
        if let Some(desk) = Desk::of_roll(roll, original) {
            self.open(desk, title.into());
        }
    }

    /// Without a photo, the user has to choose one. `editing` is the key of a
    /// filter that is there already.
    pub(crate) fn open_filter(
        self: &Rc<Self>,
        editing: Option<String>,
        subject: Option<Subject>,
        from: Option<Film>,
        mut details: FilterDetails,
    ) {
        let mut title = SharedString::from(&details.name);
        self.with(|window| {
            let texts = window.global::<Texts>();
            if editing.is_none() {
                title = texts.invoke_new_filter();
            }
            if details.name.is_empty() {
                details.name = texts.invoke_my_filter().into();
            }
        });
        self.open(Desk::of_filter(editing, subject, from, details), title);
    }

    fn open(self: &Rc<Self>, desk: Desk, title: SharedString) {
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_title(title);
            editor.set_in_roll(desk.is_roll());
            editor.set_photos(as_int(desk.sheets.len()));
            editor.set_photo(as_int(desk.current));
            editor.set_tab(LOOK);
            editor.set_choosing(false);
            editor.set_pasting(false);
            editor.set_can_paste(false);
            editor.set_comparing(false);
        });
        let count = desk.sheets.len();
        let in_roll = desk.is_roll();
        self.desk.replace(Some(desk));
        self.clear_stage();
        // The size is reported as soon as the page is on screen.
        self.area.set((0, 0));
        self.close_up.set((0, 0));
        self.paste_side.set(0.0);
        let session = self.session.get().wrapping_add(1);
        self.session.set(session);
        self.studio.replace(Some((self.links.start)(session)));
        (self.links.send)(Command::ListStarts);
        self.strip.reset(if in_roll { count } else { 0 });
        if in_roll {
            (0..count).for_each(|index| self.show_in_strip(index));
        }
        self.show_starts();
        self.sync();
        self.with(|window| window.global::<Editor>().set_open(true));
    }

    fn clear_stage(&self) {
        self.wish.take();
        self.original.take();
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_picture(Image::default());
            editor.set_original(Image::default());
            editor.set_close_up(Image::default());
            editor.set_whole(false);
            editor.set_state(TileState::Loading);
        });
    }

    /// Everything that needs memory goes.
    pub(crate) fn close(self: &Rc<Self>) {
        self.studio.take();
        self.rest.stop();
        self.settle.stop();
        self.clear_stage();
        self.chooser.set(Vec::new());
        for tiles in [&self.strip, &self.paste, &self.orders, &self.samples] {
            tiles.reset(0);
        }
        // New ones may be in the folder the next time.
        self.fonts.take();
        let desk = self.desk.take();
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_open(false);
            editor.set_choosing(false);
            editor.set_pasting(false);
        });
        let Some(desk) = desk.filter(Desk::is_roll) else {
            return;
        };
        if let Some(Subject::File(original)) = desk.sheet().and_then(|sheet| sheet.subject.as_ref())
        {
            (self.links.left)(original);
        }
    }

    fn leave(self: &Rc<Self>) {
        let (is_changed, is_roll, has_photo, pastes) = match self.desk.borrow().as_ref() {
            Some(desk) => (
                desk.is_changed(),
                desk.is_roll(),
                desk.sheet().is_some_and(|sheet| sheet.subject.is_some()),
                desk.picked.is_some(),
            ),
            None => return,
        };
        if pastes {
            return self.stop_pasting();
        }
        self.with(|window| {
            let editor = window.global::<Editor>();
            let shell = window.global::<Shell>();
            if editor.get_choosing() && has_photo {
                editor.set_choosing(false);
            } else if !is_changed {
                self.close();
            } else if is_roll {
                shell.set_dialog(DialogKind::SaveEdits);
            } else {
                shell.set_dialog(DialogKind::DiscardFilter);
            }
        });
    }

    fn save(self: &Rc<Self>) {
        let command = match self.desk.borrow().as_ref() {
            Some(desk) => match &desk.task {
                Task::Roll { id, .. } => Command::SaveEdits {
                    id: id.clone(),
                    photos: desk.changes(),
                },
                Task::Filter { editing, .. } => Command::MakeFilter {
                    film: editing.clone(),
                    details: desk.filter(),
                },
            },
            None => return,
        };
        if matches!(command, Command::SaveEdits { .. }) {
            self.with(|window| window.global::<Developing>().set_saving(true));
        }
        (self.links.send)(command);
    }

    fn make_filter(self: &Rc<Self>) {
        let Some(mut details) = self.desk.borrow().as_ref().map(Desk::filter) else {
            return;
        };
        self.with(|window| details.name = window.global::<Texts>().invoke_my_filter().into());
        if let Some(desk) = self.desk.borrow().as_ref() {
            details.name = free_name(&details.name, &desk.starts);
        }
        (self.links.send)(Command::MakeFilter {
            film: None,
            details,
        });
    }

    fn export(self: &Rc<Self>) {
        let desk = self.desk.borrow();
        let Some(desk) = desk.as_ref() else { return };
        self.with(|window| {
            let texts = window.global::<Texts>();
            let command = match (&desk.task, desk.sheet()) {
                (Task::Roll { id, .. }, Some(sheet)) => Command::ExportPhoto {
                    id: id.clone(),
                    photo: sheet.index,
                    edits: desk.settled(&sheet.draft).edits(&sheet.plain),
                    title: texts.invoke_save_photo_as().into(),
                },
                _ => Command::ExportFilter {
                    details: desk.filter(),
                    title: texts.invoke_save_filter_as().into(),
                },
            };
            (self.links.send)(command);
        });
    }

    /// A filter was saved. The photos of a roll stay open.
    pub(crate) fn filter_saved(self: &Rc<Self>) {
        let is_roll = self.desk.borrow().as_ref().map(Desk::is_roll);
        match is_roll {
            Some(true) => (self.links.send)(Command::ListStarts),
            Some(false) => self.close(),
            None => {}
        }
    }

    // ---- Showing ----

    /// Shows everything about the current draft.
    fn sync(self: &Rc<Self>) {
        self.with(|window| {
            let desk = self.desk.borrow();
            if let Some(sheet) = desk.as_ref().and_then(Desk::sheet) {
                controls::set(window, &sheet.draft, sheet.size);
            }
        });
        self.mark_start();
        self.changed();
    }

    /// The draft is another one, and the controls show it.
    fn changed(self: &Rc<Self>) {
        self.with(|window| {
            let desk = self.desk.borrow();
            let Some(desk) = desk.as_ref() else { return };
            let Some(sheet) = desk.sheet() else { return };
            let editor = window.global::<Editor>();
            let unsaved: Vec<_> = desk.sheets.iter().map(Sheet::is_changed).collect();
            let count = unsaved.iter().filter(|changed| **changed).count();
            editor.set_unsaved_count(as_int(count));
            controls::renew(&editor.get_unsaved(), unsaved, |model| {
                editor.set_unsaved(model);
            });
            let (draft, plain) = (&sheet.draft, desk.plain());
            editor.set_can_reset(match editor.get_tab() {
                LOOK => draft.look != plain.look,
                CROP => draft.crop != plain.crop,
                FRAME => draft.border != plain.border,
                _ => draft.date != plain.date,
            });
            let size = Layout::new(sheet.size, &draft.crop, &draft.border)
                .sheet
                .size;
            editor.set_result_size(slint::format!("{} × {}", size.0, size.1));
        });
        self.show_digits();
        self.show();
        let this = Rc::downgrade(self);
        self.rest.start(TimerMode::SingleShot, REST, move || {
            if let Some(this) = this.upgrade() {
                let current = this.desk.borrow().as_ref().map(|desk| desk.current);
                current
                    .into_iter()
                    .for_each(|index| this.show_in_strip(index));
            }
        });
    }

    /// Asks for a new preview, if it would be another one.
    fn show(&self) {
        let (tab, (width, height)) = (self.tab(), self.area.get());
        let (studio, desk) = (self.studio.borrow(), self.desk.borrow());
        let (Some(studio), Some(desk)) = (studio.as_ref(), desk.as_ref()) else {
            return;
        };
        let Some(sheet) = desk.sheet() else { return };
        let Some(subject) = &sheet.subject else {
            return;
        };
        if width == 0 || height == 0 {
            return;
        }
        let whole = tab == CROP && desk.picked.is_none();
        let mut draft = sheet.draft.clone();
        if whole {
            // Moving the crop changes nothing else.
            draft = Draft {
                look: draft.look,
                crop: Crop {
                    turn: draft.crop.turn,
                    ..Crop::default()
                },
                ..Draft::default()
            };
        }
        let close = self.close_up.get();
        let wish = Wish {
            subject: subject.clone(),
            space: (width, height),
            film: desk.film(&draft),
            close_up: (tab == DATE && draft.date.printed && close.0 > 0).then_some(close),
            draft,
            whole,
            otherwise: sheet.taken.clone(),
        };
        if self.wish.borrow().as_ref() != Some(&wish) {
            self.wish.replace(Some(wish.clone()));
            studio.show(wish);
        }
    }

    pub(crate) fn deliver(
        self: &Rc<Self>,
        session: u32,
        wish: &Wish,
        preview: Result<Preview, StudioError>,
    ) {
        if session != self.session.get() || self.studio.borrow().is_none() {
            return;
        }
        let is_current = {
            let desk = self.desk.borrow();
            let sheet = desk.as_ref().and_then(Desk::sheet);
            sheet.is_some_and(|sheet| sheet.subject.as_ref() == Some(&wish.subject))
        };
        let preview = match preview {
            Ok(preview) => preview,
            Err(error) => {
                tracing::warn!(%error, "there is no preview");
                if is_current {
                    self.failed(wish, &error);
                }
                return;
            }
        };
        if let Some(photo) = &preview.photo {
            let original = (wish.subject.clone(), to_image(photo));
            self.original.replace(Some(original));
        }
        if !is_current {
            return;
        }
        self.with(|window| {
            let editor = window.global::<Editor>();
            if let Some((subject, photo)) = &*self.original.borrow()
                && *subject == wish.subject
            {
                editor.set_original(photo.clone());
            }
            editor.set_picture(to_image(&preview.developed));
            editor.set_whole(wish.whole);
            if let Some(date) = &preview.close_up {
                editor.set_close_up(to_image(date));
            }
            editor.set_state(TileState::Ready);
        });
        let measured = self
            .desk
            .borrow_mut()
            .as_mut()
            .map(|desk| desk.measured(preview.size));
        if measured == Some(true) {
            self.sync();
        }
    }

    fn failed(self: &Rc<Self>, wish: &Wish, error: &StudioError) {
        if let (StudioError::Film(_), Some(film)) = (error, &wish.film) {
            if let Some(desk) = self.desk.borrow_mut().as_mut() {
                desk.forget_film(film);
            }
            self.show_starts();
            return self.sync();
        }
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_picture(Image::default());
            editor.set_original(Image::default());
            editor.set_whole(false);
            editor.set_state(TileState::Missing);
        });
    }

    fn open_tab(self: &Rc<Self>, tab: i32) {
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_tab(tab);
            editor.set_cropping(tab == CROP);
            editor.set_comparing(false);
        });
        if tab == LOOK {
            self.show_starts();
        }
        if tab == DATE && self.fonts.borrow().is_none() {
            (self.links.send)(Command::ListFonts);
        }
        self.changed();
    }

    fn show_photo(self: &Rc<Self>, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let before = match self.desk.borrow_mut().as_mut() {
            Some(desk) if index < desk.sheets.len() && index != desk.current => {
                std::mem::replace(&mut desk.current, index)
            }
            _ => return,
        };
        self.show_in_strip(before);
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_photo(as_int(index));
            editor.set_comparing(false);
            // The crop does not belong to the photo that is still there.
            editor.set_whole(false);
            editor.set_crop_glides(false);
        });
        self.offer_pasting();
        if self.tab() == LOOK {
            self.show_starts();
        }
        self.sync();
    }

    /// The small picture of a photo with a draft.
    fn small(&self, sheet: &Sheet, draft: &Draft, side: f32) -> (Option<Request>, Marks) {
        let framed = draft.border.is_there();
        let shape = if framed {
            Shape::Whole(self.pixels(side * FRAMED))
        } else {
            Shape::Square(self.pixels(side))
        };
        let source = if *draft == sheet.saved && sheet.shown.is_some() {
            sheet.shown.clone().map(|path| Source::Photo {
                path,
                version: self.version.get(),
            })
        } else {
            self.edited(sheet, draft.clone())
        };
        let marks = Marks {
            framed,
            ..Marks::default()
        };
        (source.map(|source| Request { source, shape }), marks)
    }

    fn edited(&self, sheet: &Sheet, draft: Draft) -> Option<Source> {
        let Some(Subject::File(original)) = &sheet.subject else {
            return None;
        };
        Some(Source::Edited(Arc::new(Edited {
            original: original.clone(),
            size: sheet.size,
            taken: sheet.taken.clone()?,
            draft,
        })))
    }

    fn show_in_strip(&self, index: usize) {
        let desk = self.desk.borrow();
        if let Some(desk) = desk.as_ref().filter(|desk| desk.is_roll())
            && let Some(sheet) = desk.sheets.get(index)
        {
            let draft = if sheet.is_changed() {
                desk.settled(&sheet.draft)
            } else {
                sheet.draft.clone()
            };
            let (request, marks) = self.small(sheet, &draft, STRIP_TILE);
            self.strip.set(index, request, marks);
        }
    }

    // ---- The parts ----

    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Sheet)) {
        self.on_sheet(change);
        self.sync();
    }

    fn reset(self: &Rc<Self>) {
        let tab = self.tab();
        let Some(plain) = self.desk.borrow().as_ref().map(Desk::plain) else {
            return;
        };
        self.with(|window| window.global::<Editor>().set_crop_glides(true));
        self.change(|sheet| match tab {
            LOOK => sheet.draft.look = plain.look,
            CROP => sheet.draft.crop = plain.crop,
            FRAME => sheet.draft.border = plain.border,
            _ => sheet.draft.date = plain.date,
        });
    }

    fn reshape(self: &Rc<Self>, change: impl FnOnce(&Crop, (u32, u32)) -> Crop) {
        self.set_crop(true, change);
    }

    fn set_crop(self: &Rc<Self>, glides: bool, change: impl FnOnce(&Crop, (u32, u32)) -> Crop) {
        self.on_sheet(|sheet| sheet.draft.crop = change(&sheet.draft.crop, sheet.size));
        self.show_crop(glides);
    }

    fn show_crop(self: &Rc<Self>, glides: bool) {
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_crop_glides(glides);
            let desk = self.desk.borrow();
            if let Some(sheet) = desk.as_ref().and_then(Desk::sheet) {
                controls::set_crop(&editor, &sheet.draft.crop, sheet.size);
            }
        });
        self.changed();
    }

    fn pick_start(self: &Rc<Self>, index: i32) {
        // The first one is no film.
        let film = usize::try_from(index - 1).ok();
        let film = {
            let desk = self.desk.borrow();
            let starts = desk.as_ref().map(|desk| &desk.starts);
            film.and_then(|film| starts?.get(film).cloned())
        };
        self.with(|window| window.global::<Editor>().set_crop_glides(false));
        self.change(|sheet| sheet.draft.start_from(film.as_ref(), sheet.size));
        // Someone who picks a film for its colours should know what else is new.
        if let Some(film) = &film
            && let Some(details) = film.details()
        {
            let (crop, border, date) = (
                details.crop.is_some(),
                details.border.is_some(),
                details.date.is_some(),
            );
            if crop || border || date {
                self.tell(|texts| {
                    texts.invoke_film_brings(film.label().into(), crop, border, date)
                });
            }
        }
    }

    /// The films that can be used.
    pub(crate) fn set_starts(self: &Rc<Self>, films: Vec<Film>) {
        {
            let mut desk = self.desk.borrow_mut();
            let Some(desk) = desk.as_mut() else { return };
            desk.starts = films;
            if let Task::Filter { editing, words } = &mut desk.task {
                desk.starts
                    .retain(|film| Some(film.key()) != editing.as_deref());
                if editing.is_none() {
                    words.name = free_name(&words.name, &desk.starts);
                }
            }
        }
        self.show_starts();
        self.sync();
    }

    fn show_starts(&self) {
        let desk = self.desk.borrow();
        let Some(desk) = desk.as_ref() else { return };
        let shape = Shape::Square(self.pixels(START));
        // With the photo of the user, if there is one.
        let sheet = desk.sheet().filter(|_| desk.is_roll());
        let sample = |film: Option<&Film>| {
            let own = sheet.and_then(|sheet| {
                let draft = Draft::of_film(film, sheet.size, false);
                self.edited(
                    sheet,
                    Draft {
                        look: draft.look,
                        ..Draft::default()
                    },
                )
            });
            own.unwrap_or_else(|| film.map_or(Source::Scene, |film| Source::Sample(film.clone())))
        };
        let sources =
            std::iter::once(sample(None)).chain(desk.starts.iter().map(|film| sample(Some(film))));
        let samples = tiles(
            &self.album,
            sources.map(|source| (Some(Request { source, shape }), Marks::default())),
        );
        self.with(|window| {
            let none = window.global::<Texts>().invoke_no_film();
            let labels = desk
                .starts
                .iter()
                .map(|film| SharedString::from(film.label()));
            let names: Vec<_> = std::iter::once(none).chain(labels).collect();
            let editor = window.global::<Editor>();
            editor.set_start_samples(samples);
            controls::renew(&editor.get_start_names(), names, |model| {
                editor.set_start_names(model);
            });
        });
    }

    fn mark_start(&self) {
        let desk = self.desk.borrow();
        let Some(desk) = desk.as_ref() else { return };
        let Some(sheet) = desk.sheet() else { return };
        let place = sheet.draft.start().map_or(Some(0), |_| {
            let film = desk.film(&sheet.draft)?;
            let place = desk
                .starts
                .iter()
                .position(|other| other.key() == film.key());
            place.map(|place| place + 1)
        });
        self.with(|window| {
            let start = place.map_or(-1, as_int);
            window.global::<Editor>().set_start(start);
        });
    }

    // ---- The photo for a filter ----

    fn choose_photo(self: &Rc<Self>) {
        self.chooser.set(Vec::new());
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_photos_loading(true);
            editor.set_choosing(true);
        });
        (self.links.send)(Command::ListOriginals);
    }

    pub(crate) fn set_originals(&self, rolls: Vec<Originals>) {
        self.with(|window| {
            let editor = window.global::<Editor>();
            if editor.get_choosing() {
                let texts = window.global::<Texts>();
                let note = if rolls.is_empty() {
                    texts.invoke_no_photos_yet()
                } else {
                    SharedString::default()
                };
                self.chooser
                    .sample
                    .replace((texts.invoke_sample_photo(), note));
                self.chooser.set(rolls);
                editor.set_photos_loading(false);
            }
        });
    }

    fn layout_photos(&self, width: f32) {
        self.with(|window| {
            let scale = window.window().scale_factor();
            let width = width - SCROLL_BAR;
            let columns = ((width + GAP) / (SMALLEST_TILE + GAP))
                .floor()
                .max(FEWEST_COLUMNS);
            let side = (width - (columns - 1.0) * GAP) / columns;
            // Whole screen pixels, so that pictures are drawn as they are.
            let side = (side * scale).floor().max(1.0);
            window.global::<Editor>().set_tile_size(side / scale);
            let grid = (columns as usize, side as u32);
            if self.chooser.grid.replace(grid) != grid {
                self.chooser.arrange();
            }
        });
    }

    fn pick_photo(self: &Rc<Self>, roll: i32, index: i32) {
        let chosen: Option<(PathBuf, Option<Film>)> =
            match (usize::try_from(roll), usize::try_from(index)) {
                (Ok(roll), Ok(index)) => {
                    let rolls = self.chooser.rolls.borrow();
                    let Some(roll) = rolls.get(roll) else { return };
                    let Some(photo) = roll.photos.get(index) else {
                        return;
                    };
                    Some((photo.clone(), roll.film.clone()))
                }
                _ => None,
            };
        if let Some(desk) = self.desk.borrow_mut().as_mut() {
            let (subject, film) = match chosen {
                Some((photo, film)) => (Subject::File(photo), film),
                None => (Subject::Scene, None),
            };
            let film =
                film.filter(|film| desk.starts.iter().any(|start| start.key() == film.key()));
            if let Some(sheet) = desk.sheet_mut() {
                // Like the photo looks in the gallery, until the user changes
                // something.
                if sheet.subject.is_none() && film.is_some() {
                    sheet.draft.start_from(film.as_ref(), sheet.size);
                    sheet.saved = sheet.draft.clone();
                }
                sheet.subject = Some(subject);
            }
        }
        self.chooser.set(Vec::new());
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_state(TileState::Loading);
            editor.set_whole(false);
            editor.set_choosing(false);
        });
        self.sync();
    }
}

/// With a number if there is a film with this name already.
fn free_name(name: &str, films: &[Film]) -> String {
    let is_taken = |name: &str| {
        let mut labels = films.iter().map(Film::label);
        labels.any(|label| label.eq_ignore_ascii_case(name))
    };
    let mut free = name.to_owned();
    let mut number = 1;
    while is_taken(&free) {
        number += 1;
        free = format!("{name} {number}");
    }
    free
}

#[cfg(test)]
mod tests {
    use flashback_core::ports::edits::CropShape;

    use super::*;

    #[test]
    fn names_are_free_and_readable() {
        assert_eq!(free_name("My filter", &[]), "My filter");
        assert_eq!(free_name("gold", &[Film::Gold]), "gold 2");
        assert_eq!(font_name("Night-Display_7.ttf"), "Night Display 7");
    }

    #[test]
    fn shapes_have_a_place() {
        assert_eq!(controls::SHAPES[0], CropShape::Original);
        assert_eq!(controls::SHAPES[1], CropShape::Free);
    }
}
