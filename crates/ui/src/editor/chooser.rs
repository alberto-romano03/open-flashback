//! The photos from which a filter can be made.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use flashback_core::app::Originals;
use flashback_core::pictures::{Request, Shape, Source};
use slint::{ModelNotify, ModelRc, ModelTracker, SharedString};

use crate::album::{Album, Marks};
use crate::rows::{as_int, tiles};
use crate::{PhotoRow, Tile};

/// Unless they do not fit.
pub(super) const FEWEST_COLUMNS: f32 = 3.0;

/// The photos to choose from, under the titles of their rolls. The last one
/// comes with the app.
pub(super) struct PhotoRows {
    album: Rc<Album>,
    pub(super) rolls: RefCell<Vec<Originals>>,
    /// Title and note of the last one. No rows until there is a title.
    pub(super) sample: RefCell<(SharedString, SharedString)>,
    /// Columns, and the side of a picture in screen pixels.
    pub(super) grid: Cell<(usize, u32)>,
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
    pub(super) fn new(album: Rc<Album>) -> Rc<Self> {
        Rc::new(Self {
            album,
            rolls: RefCell::default(),
            sample: RefCell::default(),
            grid: Cell::new((FEWEST_COLUMNS as usize, 1)),
            rows: RefCell::default(),
            notify: ModelNotify::default(),
        })
    }

    pub(super) fn set(&self, rolls: Vec<Originals>) {
        self.rolls.replace(rolls);
        self.arrange();
    }

    pub(super) fn arrange(&self) {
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
            sources.map(|source| (Some(Request { source, shape }), Marks::default())),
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
