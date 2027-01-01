//! The page that makes a filter: a photo, a film to start from, and sliders.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use flashback_core::app::{Command, Originals};
use flashback_core::film::Film;
use flashback_core::pictures::{Request, Shape, Source};
use flashback_core::ports::filters::{Adjustments, Effects, FilterDetails, Recipe};
use flashback_core::studio::{Preview, Studio, StudioError, Subject, Wish};
use slint::{
    ComponentHandle as _, Image, Model as _, ModelNotify, ModelRc, ModelTracker, SharedString,
    VecModel, Weak,
};

use crate::album::{Album, to_image};
use crate::rows::{as_int, tiles, update};
use crate::{AppWindow, DialogKind, Editor, PhotoRow, Shell, Texts, Tile, TileState};

/// Side of a film to start from, large enough for all windows.
const START: f32 = 96.0;
/// Smallest side of a photo in the list, unless three do not fit.
const SMALLEST_TILE: f32 = 116.0;
const FEWEST_COLUMNS: f32 = 3.0;
/// Space between two of them, and for the scroll bar, as in `editor.slint`.
const GAP: f32 = 8.0;
const SCROLL_BAR: f32 = 12.0;

/// Makes the preview. The number tells its answers from those of an earlier one.
type Start = Box<dyn Fn(u32) -> Studio>;

pub(crate) struct FilterEditor {
    window: Weak<AppWindow>,
    album: Rc<Album>,
    send: Box<dyn Fn(Command)>,
    start: Start,
    studio: RefCell<Option<Studio>>,
    session: Cell<u32>,
    /// The key of the filter that is changed; `None` for a new one.
    editing: RefCell<Option<String>>,
    /// The filter when the editor opened.
    first: RefCell<FilterDetails>,
    subject: RefCell<Option<Subject>>,
    /// The film to start from.
    from: RefCell<Option<Film>>,
    /// All of them.
    starts: RefCell<Vec<Film>>,
    /// The space for the photo in screen pixels.
    area: Cell<(u32, u32)>,
    photos: Rc<PhotoRows>,
}

impl FilterEditor {
    pub(crate) fn connect(
        window: &AppWindow,
        album: Rc<Album>,
        send: impl Fn(Command) + 'static,
        start: impl Fn(u32) -> Studio + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            window: window.as_weak(),
            photos: PhotoRows::new(album.clone()),
            album,
            send: Box::new(send),
            start: Box::new(start),
            studio: RefCell::default(),
            session: Cell::new(0),
            editing: RefCell::default(),
            first: RefCell::default(),
            subject: RefCell::default(),
            from: RefCell::default(),
            starts: RefCell::default(),
            area: Cell::new((0, 0)),
        });
        let editor = window.global::<Editor>();
        editor.set_photo_rows(this.photos.clone().into());
        editor.on_create(this.call(|this| {
            this.open(None, None, None, FilterDetails::default());
            this.choose_photo();
        }));
        editor.on_adjusted(this.call(Self::show));
        editor.on_choose_photo(this.call(Self::choose_photo));
        editor.on_leave(this.call(Self::leave));
        editor.on_close(this.call(Self::close));
        editor.on_reset(this.call(|this| {
            let details = FilterDetails::default();
            this.with(|window| set_controls(&window.global(), &details));
            this.show();
        }));
        editor.on_save(this.call(|this| {
            (this.send)(Command::MakeFilter {
                film: this.editing.borrow().clone(),
                details: this.details(),
            });
        }));
        editor.on_export(this.call(|this| {
            this.with(|window| {
                let title = window.global::<Texts>().invoke_save_filter_as().into();
                let details = this.details();
                (this.send)(Command::ExportFilter { details, title });
            });
        }));
        editor.on_pick_start({
            let this = this.clone();
            move |index| {
                // The first one is no film.
                let film = usize::try_from(index - 1).ok();
                let film = film.and_then(|film| this.starts.borrow().get(film).cloned());
                this.from.replace(film);
                this.mark_start();
                this.show();
            }
        });
        editor.on_resized({
            let this = this.clone();
            move |width, height| {
                let area = (this.pixels(width), this.pixels(height));
                if this.area.replace(area) != area {
                    this.show();
                }
            }
        });
        editor.on_chooser_resized({
            let this = this.clone();
            move |width| this.layout_photos(width)
        });
        editor.on_pick_photo({
            let this = this.clone();
            move |roll, index| this.pick_photo(roll, index)
        });
        this
    }

    fn call(self: &Rc<Self>, action: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let this = self.clone();
        move || action(&this)
    }

    fn with(&self, change: impl FnOnce(&AppWindow)) {
        if let Some(window) = self.window.upgrade() {
            change(&window);
        }
    }

    fn pixels(&self, length: f32) -> u32 {
        let window = self.window.upgrade();
        let scale = window.map_or(1.0, |window| window.window().scale_factor());
        (length * scale).round() as u32
    }

    /// Without a photo, the user has to choose one. `editing` is the key of a
    /// filter that is there already.
    pub(crate) fn open(
        &self,
        editing: Option<String>,
        subject: Option<Subject>,
        from: Option<Film>,
        mut details: FilterDetails,
    ) {
        details.recipe.get_or_insert_with(|| Recipe {
            from: from.as_ref().map(|film| film.key().to_owned()),
            ..Recipe::default()
        });
        self.with(|window| {
            let editor = window.global::<Editor>();
            let texts = window.global::<Texts>();
            editor.set_title(if editing.is_some() {
                details.name.as_str().into()
            } else {
                texts.invoke_new_filter()
            });
            set_controls(&editor, &details);
            editor.set_picture(Image::default());
            editor.set_original(Image::default());
            editor.set_state(TileState::Loading);
            if details.name.is_empty() {
                details.name = texts.invoke_my_filter().into();
            }
        });
        self.editing.replace(editing);
        self.first.replace(details);
        self.subject.replace(subject);
        self.starts.replace(from.iter().cloned().collect());
        self.from.replace(from);
        self.show_starts();
        // The size is reported as soon as the page is on screen.
        self.area.set((0, 0));
        let session = self.session.get().wrapping_add(1);
        self.session.set(session);
        self.studio.replace(Some((self.start)(session)));
        (self.send)(Command::ListStarts);
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_choosing(false);
            editor.set_open(true);
        });
    }

    /// Everything that needs memory goes.
    pub(crate) fn close(&self) {
        self.studio.take();
        self.photos.set(Vec::new());
        self.starts.take();
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_open(false);
            editor.set_choosing(false);
            editor.set_picture(Image::default());
            editor.set_original(Image::default());
        });
    }

    fn leave(&self) {
        self.with(|window| {
            let editor = window.global::<Editor>();
            if editor.get_choosing() && self.subject.borrow().is_some() {
                editor.set_choosing(false);
            } else if self.details() == *self.first.borrow() {
                self.close();
            } else {
                window
                    .global::<Shell>()
                    .set_dialog(DialogKind::DiscardFilter);
            }
        });
    }

    /// The filter as it is now.
    fn details(&self) -> FilterDetails {
        let first = self.first.borrow().clone();
        let Some(window) = self.window.upgrade() else {
            return first;
        };
        let editor = window.global::<Editor>();
        // The order is that in `state.slint`.
        let (light, colour) = (editor.get_light(), editor.get_colour());
        let light = |index| amount(light.row_data(index));
        let colour = |index| amount(colour.row_data(index));
        let (lens, film) = (editor.get_lens(), editor.get_film());
        let lens = |index| lens.row_data(index).unwrap_or_default();
        let film = |index| film.row_data(index).unwrap_or_default();
        FilterDetails {
            strength: editor.get_strength().clamp(0, 100) as u8,
            black_and_white: editor.get_black_and_white(),
            effects: Effects {
                bloom: lens(0),
                aberration: lens(1),
                vignette: lens(2),
                halation: film(0),
                grain: film(1),
            },
            recipe: Some(Recipe {
                from: self
                    .from
                    .borrow()
                    .as_ref()
                    .map(|film| film.key().to_owned()),
                adjustments: Adjustments {
                    exposure: light(0),
                    contrast: light(1),
                    highlights: light(2),
                    shadows: light(3),
                    black_point: light(4),
                    saturation: colour(0),
                    temperature: colour(1),
                    tint: colour(2),
                },
            }),
            ..first
        }
    }

    /// Asks for a new preview.
    fn show(&self) {
        let details = self.details();
        let neutral = FilterDetails::default();
        let recipe = details.recipe.as_ref();
        let adjustable = details.strength != neutral.strength
            || details.black_and_white
            || details.effects != neutral.effects
            || recipe.is_some_and(|recipe| recipe.adjustments != Adjustments::default());
        self.with(|window| window.global::<Editor>().set_adjustable(adjustable));
        let (studio, subject) = (self.studio.borrow(), self.subject.borrow());
        let (width, height) = self.area.get();
        if let (Some(studio), Some(subject)) = (studio.as_ref(), subject.as_ref())
            && width > 0
            && height > 0
        {
            studio.show(Wish {
                subject: subject.clone(),
                space: (width, height),
                film: self.from.borrow().clone(),
                draft: flashback_core::edit::Draft::of_filter(&details, (3, 2)),
                whole: false,
                close_up: None,
                otherwise: None,
            });
        }
    }

    pub(crate) fn deliver(&self, session: u32, wish: &Wish, preview: Result<Preview, StudioError>) {
        if session != self.session.get() || self.studio.borrow().is_none() {
            return;
        }
        let preview = match preview {
            Ok(preview) => preview,
            Err(error) => {
                tracing::warn!(%error, "there is no preview of the filter");
                let is_film = matches!(error, StudioError::Film(_));
                if is_film && *self.from.borrow() == wish.film {
                    // Its file is gone or damaged.
                    self.from.take();
                    self.mark_start();
                    self.show();
                } else if !is_film {
                    self.with(|window| {
                        let editor = window.global::<Editor>();
                        editor.set_picture(Image::default());
                        editor.set_original(Image::default());
                        editor.set_state(TileState::Missing);
                    });
                }
                return;
            }
        };
        self.with(|window| {
            let editor = window.global::<Editor>();
            if let Some(photo) = &preview.photo {
                editor.set_original(to_image(photo));
            }
            editor.set_picture(to_image(&preview.developed));
            editor.set_state(TileState::Ready);
        });
    }

    /// The films that can be used.
    pub(crate) fn set_starts(&self, films: Vec<Film>) {
        if self.studio.borrow().is_none() {
            return;
        }
        let editing = self.editing.borrow();
        let films: Vec<_> = films
            .into_iter()
            .filter(|film| Some(film.key()) != editing.as_deref())
            .collect();
        if editing.is_none() {
            self.suggest_name(&films);
        }
        self.starts.replace(films);
        self.show_starts();
    }

    /// The name of a new filter, with a number if it is taken.
    fn suggest_name(&self, films: &[Film]) {
        let mut first = self.first.borrow_mut();
        let name = first.name.clone();
        let mut number = 1;
        while films
            .iter()
            .any(|film| film.label().eq_ignore_ascii_case(&first.name))
        {
            number += 1;
            first.name = format!("{name} {number}");
        }
    }

    fn show_starts(&self) {
        let films = self.starts.borrow();
        let shape = Shape::Square(self.pixels(START));
        let sources =
            std::iter::once(Source::Scene).chain(films.iter().cloned().map(Source::Sample));
        let samples = tiles(
            &self.album,
            sources.map(|source| (Some(Request { source, shape }), false)),
        );
        self.with(|window| {
            let none = window.global::<Texts>().invoke_no_film();
            let labels = films.iter().map(|film| SharedString::from(film.label()));
            let names: Vec<_> = std::iter::once(none).chain(labels).collect();
            let editor = window.global::<Editor>();
            editor.set_start_samples(samples);
            editor.set_start_names(ModelRc::new(VecModel::from(names)));
        });
        self.mark_start();
    }

    fn mark_start(&self) {
        let from = self.from.borrow();
        let films = self.starts.borrow();
        let place = from.as_ref().map_or(Some(0), |from| {
            let place = films.iter().position(|film| film.key() == from.key());
            place.map(|place| place + 1)
        });
        self.with(|window| {
            let start = place.map_or(-1, as_int);
            window.global::<Editor>().set_start(start);
        });
    }

    fn choose_photo(&self) {
        self.photos.set(Vec::new());
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_photos_loading(true);
            editor.set_choosing(true);
        });
        (self.send)(Command::ListOriginals);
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
                self.photos
                    .sample
                    .replace((texts.invoke_sample_photo(), note));
                self.photos.set(rolls);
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
            if self.photos.grid.replace(grid) != grid {
                self.photos.arrange();
            }
        });
    }

    fn pick_photo(&self, roll: i32, index: i32) {
        let subject = match (usize::try_from(roll), usize::try_from(index)) {
            (Ok(roll), Ok(index)) => {
                let rolls = self.photos.rolls.borrow();
                let Some(roll) = rolls.get(roll) else { return };
                let Some(photo) = roll.photos.get(index) else {
                    return;
                };
                // Like the photo looks in the gallery, until the user changes
                // something.
                if self.subject.borrow().is_none()
                    && let Some(film) = &roll.film
                    && self
                        .starts
                        .borrow()
                        .iter()
                        .any(|start| start.key() == film.key())
                {
                    self.from.replace(Some(film.clone()));
                    if let Some(recipe) = &mut self.first.borrow_mut().recipe {
                        recipe.from = Some(film.key().to_owned());
                    }
                }
                Subject::File(photo.clone())
            }
            _ => Subject::Scene,
        };
        self.mark_start();
        self.subject.replace(Some(subject));
        self.photos.set(Vec::new());
        self.with(|window| {
            let editor = window.global::<Editor>();
            editor.set_state(TileState::Loading);
            editor.set_choosing(false);
        });
        self.show();
    }
}

fn amount(value: Option<i32>) -> i8 {
    // Fits, because it is at most 100.
    value.unwrap_or_default().clamp(-100, 100) as i8
}

fn set_controls(editor: &Editor<'_>, details: &FilterDetails) {
    let recipe = details.recipe.as_ref();
    let light = recipe.map(|recipe| recipe.adjustments).unwrap_or_default();
    let effects = details.effects;
    let amounts = |amounts: &[i8]| amounts.iter().copied().map(i32::from).collect();
    // The sliders stay, so that the keyboard does not lose its place.
    renew(
        &editor.get_light(),
        amounts(&[
            light.exposure,
            light.contrast,
            light.highlights,
            light.shadows,
            light.black_point,
        ]),
        |model| editor.set_light(model),
    );
    renew(
        &editor.get_colour(),
        amounts(&[light.saturation, light.temperature, light.tint]),
        |model| editor.set_colour(model),
    );
    renew(
        &editor.get_lens(),
        vec![effects.bloom, effects.aberration, effects.vignette],
        |model| editor.set_lens(model),
    );
    renew(
        &editor.get_film(),
        vec![effects.halation, effects.grain],
        |model| editor.set_film(model),
    );
    editor.set_strength(details.strength.into());
    editor.set_black_and_white(details.black_and_white);
}

fn renew<T: Clone + 'static>(model: &ModelRc<T>, values: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    match model.as_any().downcast_ref::<VecModel<T>>() {
        Some(model) => update(model, values),
        None => set(ModelRc::new(VecModel::from(values))),
    }
}

/// The photos to choose from, under the titles of their rolls. The last one
/// comes with the app.
struct PhotoRows {
    album: Rc<Album>,
    rolls: RefCell<Vec<Originals>>,
    /// Title and note of the last one. No rows until there is a title.
    sample: RefCell<(SharedString, SharedString)>,
    /// Columns, and the side of a picture in screen pixels.
    grid: Cell<(usize, u32)>,
    rows: RefCell<Vec<Row>>,
    notify: ModelNotify,
}

#[derive(Clone, Copy)]
enum Row {
    Title(usize),
    /// Roll and first photo.
    Photos(usize, usize),
    SampleTitle,
    Sample,
}

impl PhotoRows {
    fn new(album: Rc<Album>) -> Rc<Self> {
        Rc::new(Self {
            album,
            rolls: RefCell::default(),
            sample: RefCell::default(),
            grid: Cell::new((FEWEST_COLUMNS as usize, 1)),
            rows: RefCell::default(),
            notify: ModelNotify::default(),
        })
    }

    fn set(&self, rolls: Vec<Originals>) {
        self.rolls.replace(rolls);
        self.arrange();
    }

    fn arrange(&self) {
        let (columns, _) = self.grid.get();
        let mut rows = Vec::new();
        for (index, roll) in self.rolls.borrow().iter().enumerate() {
            rows.push(Row::Title(index));
            let firsts = (0..roll.photos.len()).step_by(columns);
            rows.extend(firsts.map(|first| Row::Photos(index, first)));
        }
        rows.extend([Row::SampleTitle, Row::Sample]);
        self.rows.replace(rows);
        self.notify.reset();
    }

    fn pictures(&self, sources: impl Iterator<Item = Source>) -> ModelRc<Tile> {
        let (_, side) = self.grid.get();
        let shape = Shape::Square(side);
        tiles(
            &self.album,
            sources.map(|source| (Some(Request { source, shape }), false)),
        )
    }
}

impl slint::Model for PhotoRows {
    type Data = PhotoRow;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<PhotoRow> {
        let row = *self.rows.borrow().get(row)?;
        let rolls = self.rolls.borrow();
        let (title, note) = &*self.sample.borrow();
        Some(match row {
            Row::Title(roll) => PhotoRow {
                heading: (&rolls.get(roll)?.title).into(),
                ..PhotoRow::default()
            },
            Row::Photos(roll, first) => {
                let photos = rolls.get(roll)?.photos.iter();
                let photos = photos.skip(first).take(self.grid.get().0);
                PhotoRow {
                    tiles: self.pictures(photos.map(|path| Source::Photo {
                        path: path.clone(),
                        // Nothing replaces what came from the camera.
                        version: 0,
                    })),
                    roll: as_int(roll),
                    first: as_int(first),
                    ..PhotoRow::default()
                }
            }
            Row::SampleTitle => PhotoRow {
                heading: title.clone(),
                note: note.clone(),
                ..PhotoRow::default()
            },
            Row::Sample => PhotoRow {
                tiles: self.pictures(std::iter::once(Source::Scene)),
                roll: -1,
                ..PhotoRow::default()
            },
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
