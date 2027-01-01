//! Lists that create only the rows on screen, and load pictures only for them.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use flashback_core::app::{Photo, RollSummary};
use flashback_core::pictures::{Request, Shape, Source};
use slint::{Model, ModelNotify, ModelRc, ModelTracker, VecModel};

use crate::album::{Album, Marks};
use crate::texts;
use crate::{CardRow, RollCard, Tile, TileRow};

/// How much of a tile a photo with a frame gets, as in `photo_tile.slint`.
pub(crate) const FRAMED: f32 = 0.86;

/// How a list of things is split into rows.
pub(crate) struct Grid {
    pub(crate) columns: Cell<usize>,
    /// Side of the pictures in screen pixels.
    pub(crate) picture_side: Cell<u32>,
}

impl Grid {
    fn new() -> Self {
        Self {
            columns: Cell::new(1),
            picture_side: Cell::new(1),
        }
    }

    /// Including the empty last one.
    fn rows(&self, items: usize) -> usize {
        items.div_ceil(self.columns.get()) + 1
    }

    fn row<T>(&self, items: &[T], row: usize) -> (usize, Vec<T>)
    where
        T: Clone,
    {
        let first = row * self.columns.get();
        (
            first,
            items
                .iter()
                .skip(first)
                .take(self.columns.get())
                .cloned()
                .collect(),
        )
    }
}

/// Lab or Gallery.
pub(crate) struct CardRows {
    pub(crate) grid: Grid,
    album: Rc<Album>,
    rolls: RefCell<Vec<RollSummary>>,
    version: Rc<Cell<u32>>,
    notify: ModelNotify,
}

impl CardRows {
    pub(crate) fn new(album: Rc<Album>, version: Rc<Cell<u32>>) -> Rc<Self> {
        Rc::new(Self {
            grid: Grid::new(),
            album,
            rolls: RefCell::default(),
            version,
            notify: ModelNotify::default(),
        })
    }

    pub(crate) fn set(&self, rolls: Vec<RollSummary>) {
        self.rolls.replace(rolls);
        self.reset();
    }

    pub(crate) fn reset(&self) {
        self.notify.reset();
    }

    fn card(&self, roll: &RollSummary) -> RollCard {
        let previews = tiles(
            &self.album,
            roll.previews.iter().map(|path| {
                let version = self.version.get();
                let source = Source::Photo {
                    path: path.clone(),
                    version,
                };
                let shape = Shape::Square(self.grid.picture_side.get());
                (Some(Request { source, shape }), Marks::default())
            }),
        );
        RollCard {
            id: roll.id.as_str().into(),
            title: (&roll.title).into(),
            name: roll.name.as_deref().unwrap_or_default().into(),
            default_title: (&roll.default_title).into(),
            film: roll
                .developed_with
                .as_ref()
                .or(roll.film.as_ref())
                .map(Into::into)
                .unwrap_or_default(),
            date: texts::date(roll.date),
            photos: as_int(roll.photos),
            can_develop: roll.can_develop,
            hours_left: roll.hours_left.unwrap_or_default().into(),
            previews,
        }
    }
}

impl Model for CardRows {
    type Data = CardRow;

    fn row_count(&self) -> usize {
        self.grid.rows(self.rolls.borrow().len())
    }

    fn row_data(&self, row: usize) -> Option<CardRow> {
        if row >= self.row_count() {
            return None;
        }
        let (_, rolls) = self.grid.row(&self.rolls.borrow(), row);
        let cards: Vec<_> = rolls.iter().map(|roll| self.card(roll)).collect();
        Some(CardRow {
            end: cards.is_empty(),
            cards: ModelRc::new(VecModel::from(cards)),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The photos of the open roll.
pub(crate) struct PhotoRows {
    pub(crate) grid: Grid,
    album: Rc<Album>,
    photos: RefCell<Vec<Photo>>,
    version: Rc<Cell<u32>>,
    notify: ModelNotify,
}

impl PhotoRows {
    pub(crate) fn new(album: Rc<Album>, version: Rc<Cell<u32>>) -> Rc<Self> {
        Rc::new(Self {
            grid: Grid::new(),
            album,
            photos: RefCell::default(),
            version,
            notify: ModelNotify::default(),
        })
    }

    pub(crate) fn set(&self, photos: Vec<Photo>) {
        self.photos.replace(photos);
        self.reset();
    }

    pub(crate) fn reset(&self) {
        self.notify.reset();
    }
}

impl Model for PhotoRows {
    type Data = TileRow;

    fn row_count(&self) -> usize {
        self.grid.rows(self.photos.borrow().len())
    }

    fn row_data(&self, row: usize) -> Option<TileRow> {
        if row >= self.row_count() {
            return None;
        }
        let (first, photos) = self.grid.row(&self.photos.borrow(), row);
        let version = self.version.get();
        let side = self.grid.picture_side.get();
        let tiles = tiles(
            &self.album,
            photos.iter().map(|photo| {
                let marks = Marks {
                    raw: photo.raw,
                    edited: photo.edited,
                    framed: photo.framed,
                };
                let shape = if photo.framed {
                    Shape::Whole((side as f32 * FRAMED) as u32)
                } else {
                    Shape::Square(side)
                };
                let source = photo
                    .path
                    .clone()
                    .map(|path| Source::Photo { path, version });
                (source.map(|source| Request { source, shape }), marks)
            }),
        );
        Some(TileRow {
            first: as_int(first),
            tiles,
            end: photos.is_empty(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Tiles for some pictures, filled in as the pictures arrive.
pub(crate) fn tiles(
    album: &Album,
    wanted: impl Iterator<Item = (Option<Request>, Marks)>,
) -> ModelRc<Tile> {
    let wanted: Vec<_> = wanted.collect();
    let model = Rc::new(VecModel::from(vec![Tile::default(); wanted.len()]));
    for (index, (request, marks)) in wanted.into_iter().enumerate() {
        let tile = album.tile(&model, index, request, marks);
        model.set_row_data(index, tile);
    }
    model.into()
}

/// Shows other rows without creating everything on screen again, which would
/// lose the keyboard focus.
pub(crate) fn update<T: Clone + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        return model.set_vec(rows);
    }
    for (index, row) in rows.into_iter().enumerate() {
        model.set_row_data(index, row);
    }
}

pub(crate) fn as_int(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}
