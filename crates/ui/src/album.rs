//! Pictures that are ready to draw, in a bounded amount of memory.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use flashback_core::pictures::{Pictures, Request, Shape, Source};
use flashback_core::ports::image::Picture;
use slint::{Image, Model, Rgb8Pixel, SharedPixelBuffer, VecModel};

use crate::{Tile, TileState};

/// Called when a picture arrives, or with `None` if it cannot be read.
type Waiter = Box<dyn FnOnce(Option<Image>)>;

/// Keeps the pictures that were used last, one size of each.
pub(crate) struct Album {
    pictures: Rc<Pictures>,
    /// In bytes.
    limit: usize,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    entries: HashMap<Source, Entry>,
    bytes: usize,
    /// Counts uses, to find the entry that was not used for the longest time.
    clock: u64,
    waiting: HashMap<Request, Vec<Waiter>>,
}

struct Entry {
    shape: Shape,
    image: Image,
    bytes: usize,
    used: u64,
}

impl Album {
    pub(crate) fn new(pictures: Rc<Pictures>, limit: usize) -> Rc<Self> {
        Rc::new(Self {
            pictures,
            limit,
            state: RefCell::default(),
        })
    }

    /// The picture if it is there, maybe in another size. If it is not there
    /// in the right size, prepares it and calls `waiter` later.
    pub(crate) fn get(
        &self,
        request: Request,
        waiter: impl FnOnce(Option<Image>) + 'static,
    ) -> Option<Image> {
        let mut state = self.state.borrow_mut();
        state.clock += 1;
        let clock = state.clock;
        let mut found = None;
        if let Some(entry) = state.entries.get_mut(&request.source) {
            entry.used = clock;
            found = Some(entry.image.clone());
            if entry.shape == request.shape {
                return found;
            }
        }
        if let Some(waiters) = state.waiting.get_mut(&request) {
            waiters.push(Box::new(waiter));
            return found;
        }
        state
            .waiting
            .insert(request.clone(), vec![Box::new(waiter)]);
        if let Some(dropped) = self.pictures.request(request) {
            state.waiting.remove(&dropped);
        }
        found
    }

    /// Takes a finished picture. Ignores it if nobody waits for it any more.
    pub(crate) fn deliver(&self, request: Request, picture: Option<&Picture>) {
        let Some(waiters) = self.state.borrow_mut().waiting.remove(&request) else {
            return;
        };
        let image = picture.map(to_image);
        if let (Some(image), Some(picture)) = (&image, picture) {
            self.keep(request, image.clone(), picture.rgb.len());
        }
        // Without a borrow, because a waiter may ask for the next picture.
        for waiter in waiters {
            waiter(image.clone());
        }
    }

    fn keep(&self, request: Request, image: Image, bytes: usize) {
        let mut state = self.state.borrow_mut();
        state.clock += 1;
        let entry = Entry {
            shape: request.shape,
            image,
            bytes,
            used: state.clock,
        };
        state.bytes += bytes;
        if let Some(old) = state.entries.insert(request.source, entry) {
            state.bytes -= old.bytes;
        }
        while state.bytes > self.limit && state.entries.len() > 1 {
            let oldest = state.entries.iter().min_by_key(|(_, entry)| entry.used);
            let Some(source) = oldest.map(|(source, _)| source.clone()) else {
                break;
            };
            if let Some(entry) = state.entries.remove(&source) {
                state.bytes -= entry.bytes;
            }
        }
    }

    /// Forgets all pictures, and those that are still being prepared.
    pub(crate) fn clear(&self) {
        *self.state.borrow_mut() = State::default();
    }

    /// Forgets what the films look like, because their files may be others now.
    pub(crate) fn forget_films(&self) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        state.entries.retain(|source, entry| {
            let keep = matches!(source, Source::Photo { .. });
            if !keep {
                state.bytes -= entry.bytes;
            }
            keep
        });
    }

    /// A tile in `model` at `index`, which is updated when its picture arrives.
    pub(crate) fn tile(
        &self,
        model: &Rc<VecModel<Tile>>,
        index: usize,
        request: Option<Request>,
        raw: bool,
    ) -> Tile {
        let missing = Tile {
            state: TileState::Missing,
            picture: Image::default(),
            raw,
        };
        let Some(request) = request else {
            return missing;
        };
        let weak = Rc::downgrade(model);
        let found = self.get(request, move |picture| {
            // Nobody holds the model if the row was scrolled away.
            if let Some(model) = weak.upgrade()
                && let Some(mut tile) = model.row_data(index)
            {
                tile.state = if picture.is_some() {
                    TileState::Ready
                } else {
                    TileState::Missing
                };
                tile.picture = picture.unwrap_or_default();
                model.set_row_data(index, tile);
            }
        });
        match found {
            Some(picture) => Tile {
                state: TileState::Ready,
                picture,
                raw,
            },
            None => Tile {
                state: TileState::Loading,
                picture: Image::default(),
                raw,
            },
        }
    }
}

pub(crate) fn to_image(picture: &Picture) -> Image {
    Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
        &picture.rgb,
        picture.width,
        picture.height,
    ))
}
