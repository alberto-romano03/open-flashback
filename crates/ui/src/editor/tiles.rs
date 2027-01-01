//! Small pictures that change while the user looks at them.

use std::cell::RefCell;
use std::rc::Rc;

use flashback_core::pictures::Request;
use slint::{Model as _, ModelRc, VecModel};

use crate::album::{Album, Marks};
use crate::{Tile, TileState};

pub(super) struct LiveTiles {
    album: Rc<Album>,
    tiles: Rc<VecModel<Tile>>,
    /// The last request for each of them, because answers can overtake each
    /// other.
    wanted: Rc<RefCell<Vec<Option<Request>>>>,
}

impl LiveTiles {
    pub(super) fn new(album: Rc<Album>) -> Self {
        Self {
            album,
            tiles: Rc::default(),
            wanted: Rc::default(),
        }
    }

    pub(super) fn model(&self) -> ModelRc<Tile> {
        self.tiles.clone().into()
    }

    pub(super) fn len(&self) -> usize {
        self.tiles.row_count()
    }

    pub(super) fn reset(&self, count: usize) {
        self.wanted.replace(vec![None; count]);
        self.tiles.set_vec(vec![Tile::default(); count]);
    }

    /// The old picture stays until the new one is there.
    pub(super) fn set(&self, index: usize, request: Option<Request>, marks: Marks) {
        match self.wanted.borrow_mut().get_mut(index) {
            Some(wanted) if *wanted != request || request.is_none() => {
                wanted.clone_from(&request);
            }
            _ => return,
        }
        let (tiles, wanted) = (self.tiles.clone(), self.wanted.clone());
        let asked = request.clone();
        let show = move |tile: Tile| {
            if wanted.borrow().get(index) == Some(&asked) && index < tiles.row_count() {
                tiles.set_row_data(index, tile);
            }
        };
        let Some(request) = request else {
            return show(marks.tile(TileState::Missing, None));
        };
        let found = self.album.get(request, {
            let show = show.clone();
            move |picture| show(marks.answer(picture))
        });
        if found.is_some() {
            show(marks.answer(found));
        }
    }
}
