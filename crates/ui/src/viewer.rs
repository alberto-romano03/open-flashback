//! The photo viewer: which photo is shown, and its neighbours.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use flashback_core::pictures::{Pictures, Request, Shape, Source, Zoom};
use flashback_core::ports::image::Picture;
use slint::{ComponentHandle, Image, Weak};

use crate::album::{Album, to_image};
use crate::rows::as_int;
use crate::{AppWindow, Texts, TileState, Viewer};

/// Three photos that fill a large window.
const ALBUM_LIMIT: usize = 48 * 1024 * 1024;

/// A photo to look at.
pub(crate) struct Shown {
    pub(crate) path: PathBuf,
    /// The camera's own JPEG.
    pub(crate) original: Option<PathBuf>,
    pub(crate) edited: bool,
}

pub(crate) struct PhotoViewer {
    window: Weak<AppWindow>,
    pictures: Rc<Pictures>,
    album: Rc<Album>,
    version: Rc<Cell<u32>>,
    title: RefCell<String>,
    photos: RefCell<Vec<Shown>>,
    index: Cell<usize>,
    /// The space for the photo in screen pixels.
    area: Cell<(u32, u32)>,
}

impl PhotoViewer {
    pub(crate) fn new(
        window: Weak<AppWindow>,
        pictures: Rc<Pictures>,
        version: Rc<Cell<u32>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            window,
            album: Album::new(pictures.clone(), ALBUM_LIMIT),
            pictures,
            version,
            title: RefCell::default(),
            photos: RefCell::default(),
            index: Cell::new(0),
            area: Cell::new((0, 0)),
        })
    }

    pub(crate) fn album(&self) -> &Album {
        &self.album
    }

    fn with(&self, change: impl FnOnce(&Viewer<'_>)) {
        if let Some(window) = self.window.upgrade() {
            change(&window.global::<Viewer>());
        }
    }

    pub(crate) fn open(self: &Rc<Self>, title: String, photos: Vec<Shown>, index: usize) {
        self.title.replace(title);
        self.photos.replace(photos);
        // The size is reported as soon as the viewer is on screen.
        self.area.set((0, 0));
        self.show(index);
        self.with(|viewer| viewer.set_open(true));
    }

    pub(crate) fn close(&self) {
        self.with(|viewer| {
            viewer.set_open(false);
            viewer.set_picture(Image::default());
            viewer.set_previous(Image::default());
            viewer.set_next(Image::default());
        });
        self.zoom_ended();
        self.photos.take();
        self.album.clear();
    }

    pub(crate) fn resized(self: &Rc<Self>, area: (u32, u32)) {
        if self.area.replace(area) != area {
            self.load();
        }
    }

    pub(crate) fn step(self: &Rc<Self>, by: i32) {
        let next = self.index.get().checked_add_signed(by as isize);
        if let Some(next) = next.filter(|next| *next < self.photos.borrow().len()) {
            self.show(next);
        }
    }

    fn show(self: &Rc<Self>, index: usize) {
        let before = self.index.replace(index);
        self.zoom_ended();
        let count = self.photos.borrow().len();
        self.with(|viewer| {
            viewer.set_title(self.title.borrow().as_str().into());
            viewer.set_can_edit(self.original().is_some());
            // The photo that leaves is seen until the other one has its place.
            let leaving = if viewer.get_open() {
                viewer.get_picture()
            } else {
                Image::default()
            };
            let (previous, next) = if index == before + 1 {
                (leaving, Image::default())
            } else if index + 1 == before {
                (Image::default(), leaving)
            } else {
                Default::default()
            };
            viewer.set_previous(previous);
            viewer.set_next(next);
            viewer.set_index(i32::try_from(index).unwrap_or(i32::MAX));
            viewer.set_has_previous(index > 0);
            viewer.set_has_next(index + 1 < count);
            viewer.set_picture(Image::default());
            viewer.set_state(TileState::Loading);
            viewer.set_photo_number(viewer.get_photo_number().wrapping_add(1));
        });
        self.describe();
        self.load();
    }

    /// Says which photo it is.
    fn describe(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let (index, photos) = (self.index.get(), self.photos.borrow());
        let edited = photos.get(index).is_some_and(|photo| photo.edited);
        let (number, count) = (as_int(index + 1), as_int(photos.len()));
        let details = window
            .global::<Texts>()
            .invoke_which_photo(number, count, edited);
        window.global::<Viewer>().set_details(details);
    }

    pub(crate) fn is_open(&self) -> bool {
        !self.photos.borrow().is_empty()
    }

    /// Goes to the photo that has this original.
    pub(crate) fn follow(self: &Rc<Self>, original: &Path) {
        let index = {
            let photos = self.photos.borrow();
            let same = |photo: &Shown| photo.original.as_deref() == Some(original);
            photos.iter().position(same)
        };
        if let Some(index) = index.filter(|index| *index != self.index.get()) {
            self.show(index);
        }
    }

    /// The same roll, with other versions of its photos.
    pub(crate) fn renew(self: &Rc<Self>, photos: Vec<Shown>) {
        if photos.len() != self.photos.borrow().len() {
            return;
        }
        self.photos.replace(photos);
        self.zoom_ended();
        self.album.clear();
        self.describe();
        self.load();
    }

    /// The camera's own JPEG of the photo on screen.
    pub(crate) fn original(&self) -> Option<PathBuf> {
        let photos = self.photos.borrow();
        photos.get(self.index.get())?.original.clone()
    }

    /// Loads the photo and its neighbours in the current size.
    fn load(self: &Rc<Self>) {
        let index = self.index.get();
        // The last request is answered first.
        for index in [index.checked_sub(1), Some(index + 1), Some(index)]
            .into_iter()
            .flatten()
        {
            let Some(request) = self.request(index) else {
                continue;
            };
            let this = Rc::downgrade(self);
            let found = self.album.get(request, move |picture| {
                if let Some(this) = this.upgrade() {
                    this.present(index, picture);
                }
            });
            if found.is_some() {
                self.present(index, found);
            }
        }
    }

    fn request(&self, index: usize) -> Option<Request> {
        let (width, height) = self.area.get();
        let path = self.photos.borrow().get(index)?.path.clone();
        (width > 0 && height > 0).then(|| Request {
            source: Source::Photo {
                path,
                version: self.version.get(),
            },
            shape: Shape::Fit(width, height),
        })
    }

    /// Shows a picture if its photo is still the one on screen or beside it.
    fn present(&self, index: usize, picture: Option<Image>) {
        let current = self.index.get();
        self.with(|viewer| {
            if index + 1 == current {
                return viewer.set_previous(picture.unwrap_or_default());
            }
            if index == current + 1 {
                return viewer.set_next(picture.unwrap_or_default());
            }
            if index != current {
                return;
            }
            viewer.set_state(if picture.is_some() {
                TileState::Ready
            } else {
                TileState::Missing
            });
            viewer.set_picture(picture.unwrap_or_default());
        });
    }

    /// The user looks at a part of the photo, given in fractions.
    pub(crate) fn look_at(&self, [left, top, width, height]: [f32; 4]) {
        let path = match self.photos.borrow().get(self.index.get()) {
            Some(photo) => photo.path.clone(),
            None => return,
        };
        let (area_width, area_height) = self.area.get();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let shown = window.global::<Viewer>().get_picture().size();
        // Never larger than the window, and in the shape of the part.
        let part = (
            f64::from(width * shown.width as f32),
            f64::from(height * shown.height as f32),
        );
        let scale = (f64::from(area_width) / part.0).min(f64::from(area_height) / part.1);
        let pixels = |length: f64| (length * scale).round().max(1.0) as u32;
        self.pictures.zoom(Some(Zoom {
            path,
            left: left.into(),
            top: top.into(),
            width: width.into(),
            height: height.into(),
            pixels: (pixels(part.0), pixels(part.1)),
        }));
    }

    pub(crate) fn zoom_ended(&self) {
        self.pictures.zoom(None);
        self.with(|viewer| {
            if viewer.get_has_detail() {
                viewer.set_has_detail(false);
                viewer.set_detail(Image::default());
            }
        });
    }

    pub(crate) fn deliver_zoom(&self, zoom: &Zoom, picture: &Picture) {
        let photos = self.photos.borrow();
        if photos.get(self.index.get()).map(|photo| &photo.path) != Some(&zoom.path) {
            return;
        }
        self.with(|viewer| {
            viewer.set_detail(to_image(picture));
            viewer.set_detail_left(zoom.left as f32);
            viewer.set_detail_top(zoom.top as f32);
            viewer.set_detail_width(zoom.width as f32);
            viewer.set_detail_height(zoom.height as f32);
            viewer.set_has_detail(true);
        });
    }
}
