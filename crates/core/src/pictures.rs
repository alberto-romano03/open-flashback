//! Prepares pictures for the screen in the background: thumbnails, photos that
//! fit the window, and enlarged parts of a photo.
//!
//! The newest request comes first, because that is what the user looks at now.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use flashback_ports::filters::FilterStore;
use flashback_ports::image::{Area, ImageCodec, ImageError, Picture};
use flashback_ports::library::{RollStore, StoreError};
use flashback_ports::thumbnails::ThumbnailCache;

use crate::app::Services;
use crate::develop::develop_picture;
use crate::film::{Film, Look, LookError, Trial, needs_small, small_copy};

const WORKERS: usize = 3;
/// More than fits on a screen. Older requests have scrolled out of view.
const LONGEST_QUEUE: usize = 512;
/// Length of the short side of a stored thumbnail, in pixels.
const THUMBNAIL_SIDE: u32 = 512;
/// Shows what a film does.
pub(crate) const SCENE: &[u8] = include_bytes!("../assets/scene.jpg");

/// A picture to prepare. Sizes are in screen pixels.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Request {
    pub source: Source,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    Photo {
        path: PathBuf,
        /// Tells versions of the same file apart after it was replaced.
        version: u32,
    },
    /// The scene as it is.
    Scene,
    /// The scene, developed with a film.
    Sample(Film),
    /// The scene with a filter that is not saved yet.
    Trial(Trial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The centre of the photo as a square with this side.
    Square(u32),
    /// The whole photo, as large as it can be within this width and height.
    Fit(u32, u32),
}

/// A part of a photo, enlarged. Position and size are fractions of the photo.
#[derive(Debug, Clone, PartialEq)]
pub struct Zoom {
    pub path: PathBuf,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    /// The size of the result in screen pixels.
    pub pixels: (u32, u32),
}

/// A finished request; no picture if the photo cannot be read.
#[derive(Debug)]
pub enum Ready {
    Picture(Request, Option<Picture>),
    Zoom(Zoom, Picture),
}

type Emit = Arc<dyn Fn(Ready) + Send + Sync>;

/// The running workers. Dropping it stops them after their current picture.
pub struct Pictures {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

struct Shared {
    todo: Mutex<Todo>,
    changed: Condvar,
}

#[derive(Default)]
struct Todo {
    requests: VecDeque<Request>,
    zoom: ZoomTodo,
    quit: bool,
}

/// Only the latest wish counts while the user moves around.
#[derive(Default)]
enum ZoomTodo {
    #[default]
    Nothing,
    Show(Zoom),
    /// Free the memory of the enlarged photo.
    Close,
}

#[derive(Debug, thiserror::Error)]
enum PictureError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Image(#[from] ImageError),
    #[error(transparent)]
    Look(#[from] LookError),
    #[error("this picture is not a filter")]
    NoFilter,
}

impl Pictures {
    /// `emit` is called on background threads and must not block.
    pub fn start(services: &Services, emit: impl Fn(Ready) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            todo: Mutex::default(),
            changed: Condvar::new(),
        });
        let worker = Worker {
            shared: shared.clone(),
            store: services.store.clone(),
            codec: services.codec.clone(),
            filters: services.filters.clone(),
            thumbnails: services.thumbnails.clone(),
            emit: Arc::new(emit),
        };
        let mut threads: Vec<_> = (0..WORKERS)
            .map(|_| {
                let worker = worker.clone();
                thread::spawn(move || worker.prepare_pictures())
            })
            .collect();
        threads.push(thread::spawn(move || worker.prepare_zooms()));
        Self { shared, threads }
    }

    /// Puts a request in front of all others. Returns an old one that will not
    /// be answered any more, if there are too many.
    pub fn request(&self, request: Request) -> Option<Request> {
        let mut todo = self.shared.lock();
        todo.requests.push_back(request);
        let dropped = (todo.requests.len() > LONGEST_QUEUE).then(|| todo.requests.pop_front());
        drop(todo);
        self.shared.changed.notify_all();
        dropped.flatten()
    }

    /// Replaces the last wish that was not started yet. `None` frees the memory
    /// that zooming needs.
    pub fn zoom(&self, zoom: Option<Zoom>) {
        self.shared.lock().zoom = zoom.map_or(ZoomTodo::Close, ZoomTodo::Show);
        self.shared.changed.notify_all();
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.changed.notify_all();
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                tracing::error!("a picture worker crashed");
            }
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Todo> {
        self.todo.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sleeps until `take` finds something; `None` when it is time to quit.
    fn wait<T>(&self, mut take: impl FnMut(&mut Todo) -> Option<T>) -> Option<T> {
        let mut todo = self.lock();
        loop {
            if todo.quit {
                return None;
            }
            if let Some(found) = take(&mut todo) {
                return Some(found);
            }
            todo = self
                .changed
                .wait(todo)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Clone)]
struct Worker {
    shared: Arc<Shared>,
    store: Arc<dyn RollStore>,
    codec: Arc<dyn ImageCodec>,
    filters: Arc<dyn FilterStore>,
    thumbnails: Arc<dyn ThumbnailCache>,
    emit: Emit,
}

impl Worker {
    fn prepare_pictures(&self) {
        while let Some(request) = self.shared.wait(|todo| todo.requests.pop_back()) {
            let result = match request.shape {
                Shape::Square(side) => self.square(&request.source, side.max(1)),
                Shape::Fit(width, height) => {
                    self.fit(&request.source, (width.max(1), height.max(1)))
                }
            };
            let picture = result
                .inspect_err(|error| tracing::warn!(%error, "a picture cannot be shown"))
                .ok();
            (self.emit)(Ready::Picture(request, picture));
        }
    }

    fn read(&self, source: &Source) -> Result<Cow<'static, [u8]>, PictureError> {
        Ok(match source {
            Source::Photo { path, .. } => self.store.read(path)?.into(),
            Source::Scene | Source::Sample(_) | Source::Trial(_) => SCENE.into(),
        })
    }

    /// Decodes a photo, or the scene with the colours of its film.
    fn decode(
        &self,
        source: &Source,
        jpeg: &[u8],
        at_least: (u32, u32),
    ) -> Result<Picture, PictureError> {
        let picture = self.codec.decode(jpeg, Some(at_least))?;
        let look = match source {
            Source::Photo { .. } | Source::Scene => return Ok(picture),
            Source::Sample(film) => Look::load(film, &*self.filters)?,
            Source::Trial(trial) => Look::of_trial(trial).ok_or(PictureError::NoFilter)?,
        };
        let small = needs_small(look.effects()).then(|| small_copy(&*self.codec, &picture));
        let small = small.transpose()?;
        Ok(develop_picture(&look, &picture, small.as_ref(), jpeg.len()))
    }

    fn square(&self, source: &Source, side: u32) -> Result<Picture, PictureError> {
        let picture = match source {
            Source::Photo { path, .. } => self.thumbnail(path, side)?,
            Source::Scene | Source::Sample(_) | Source::Trial(_) => {
                self.decode(source, SCENE, (side, side))?
            }
        };
        let edge = f64::from(picture.width.min(picture.height));
        let centre = Area {
            left: (f64::from(picture.width) - edge) / 2.0,
            top: (f64::from(picture.height) - edge) / 2.0,
            width: edge,
            height: edge,
        };
        Ok(self.codec.resize(&picture, centre, (side, side))?)
    }

    /// A version of the photo whose short side is at least `side`, if the
    /// photo is that large. Comes from the cache if possible.
    fn thumbnail(&self, path: &Path, side: u32) -> Result<Picture, PictureError> {
        if side <= THUMBNAIL_SIDE
            && let Some(jpeg) = self.thumbnails.load(path)
            && let Ok(picture) = self.codec.decode(&jpeg, Some((side, side)))
        {
            return Ok(picture);
        }
        let wanted = side.max(THUMBNAIL_SIDE);
        let photo = self
            .codec
            .decode(&self.store.read(path)?, Some((wanted, wanted)))?;
        let short = photo.width.min(photo.height);
        if short > THUMBNAIL_SIDE {
            let scaled = |length: u32| {
                let length = u64::from(length) * u64::from(THUMBNAIL_SIDE);
                u32::try_from(length.div_ceil(u64::from(short))).unwrap_or(u32::MAX)
            };
            let size = (scaled(photo.width), scaled(photo.height));
            let small = self.codec.resize(&photo, whole(&photo), size)?;
            self.thumbnails.store(path, &self.codec.encode(&small)?);
        } else {
            self.thumbnails.store(path, &self.codec.encode(&photo)?);
        }
        Ok(photo)
    }

    fn fit(&self, source: &Source, space: (u32, u32)) -> Result<Picture, PictureError> {
        let jpeg = self.read(source)?;
        let wanted = fitting(self.codec.size(&jpeg)?, space);
        let photo = self.decode(source, &jpeg, wanted)?;
        Ok(fit(&*self.codec, photo, wanted)?)
    }

    fn prepare_zooms(&self) {
        // The whole photo, so that moving around does not decode it again.
        let mut open: Option<(PathBuf, Picture)> = None;
        let take = |todo: &mut Todo| match std::mem::take(&mut todo.zoom) {
            ZoomTodo::Nothing => None,
            ZoomTodo::Show(zoom) => Some(Some(zoom)),
            ZoomTodo::Close => Some(None),
        };
        while let Some(zoom) = self.shared.wait(take) {
            let Some(zoom) = zoom else {
                open = None;
                continue;
            };
            match self.enlarge(&mut open, &zoom) {
                Ok(picture) => (self.emit)(Ready::Zoom(zoom, picture)),
                Err(error) => tracing::warn!(%error, "a photo cannot be enlarged"),
            }
        }
    }

    fn enlarge(
        &self,
        open: &mut Option<(PathBuf, Picture)>,
        zoom: &Zoom,
    ) -> Result<Picture, PictureError> {
        let photo = match open.take() {
            Some((path, photo)) if path == zoom.path => photo,
            _ => self.codec.decode(&self.store.read(&zoom.path)?, None)?,
        };
        let (width, height) = (f64::from(photo.width), f64::from(photo.height));
        let left = zoom.left.clamp(0.0, 1.0);
        let top = zoom.top.clamp(0.0, 1.0);
        let area = Area {
            left: left * width,
            top: top * height,
            width: zoom.width.clamp(0.0, 1.0 - left) * width,
            height: zoom.height.clamp(0.0, 1.0 - top) * height,
        };
        let (_, photo) = open.insert((zoom.path.clone(), photo));
        Ok(self.codec.resize(photo, area, zoom.pixels)?)
    }
}

/// The largest size with the shape of a photo in this space.
pub(crate) fn fitting(photo: (u32, u32), (width, height): (u32, u32)) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let scale = (f64::from(width) / f64::from(photo.0)).min(f64::from(height) / f64::from(photo.1));
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    (side(photo.0).min(width), side(photo.1).min(height))
}

pub(crate) fn fit(
    codec: &dyn ImageCodec,
    photo: Picture,
    size: (u32, u32),
) -> Result<Picture, ImageError> {
    if (photo.width, photo.height) == size {
        return Ok(photo);
    }
    codec.resize(&photo, whole(&photo), size)
}

fn whole(picture: &Picture) -> Area {
    Area {
        left: 0.0,
        top: 0.0,
        width: f64::from(picture.width),
        height: f64::from(picture.height),
    }
}
