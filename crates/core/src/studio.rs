//! Shows what a filter does to a photo while the user makes it.
//!
//! The photo and the film are kept ready, so that moving a slider only has to
//! work out the new colours. Everything is in the size of the preview.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use flashback_ports::filters::FilterDetails;
use flashback_ports::image::{ImageError, Picture};
use flashback_ports::library::StoreError;

use crate::app::Services;
use crate::develop::develop_picture;
use crate::film::{Film, Look, LookError, Table, colours_of, grade, needs_small, small_copy};
use crate::pictures::{SCENE, fit, fitting};

/// The photo to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// The one that comes with the app.
    Scene,
    /// A JPEG as it came from the camera.
    File(PathBuf),
}

/// What the user wants to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    pub subject: Subject,
    /// The space for the photo in screen pixels.
    pub space: (u32, u32),
    /// The film to start from; `None` for the colours of the camera.
    pub film: Option<Film>,
    /// The adjustments are in the recipe.
    pub details: FilterDetails,
}

/// Why there is nothing to see.
#[derive(Debug, thiserror::Error)]
pub enum StudioError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Image(#[from] ImageError),
    #[error(transparent)]
    Film(#[from] LookError),
}

#[derive(Debug)]
pub struct Preview {
    /// The photo without any film, if it is another one than the last time.
    pub photo: Option<Picture>,
    pub developed: Picture,
}

/// Works in the background until it is dropped.
pub struct Studio(Arc<Shared>);

#[derive(Default)]
struct Shared {
    todo: Mutex<Todo>,
    changed: Condvar,
}

#[derive(Default)]
struct Todo {
    /// Only the last one counts.
    wish: Option<Wish>,
    quit: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Todo> {
        self.todo.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Option<Wish> {
        let mut todo = self.lock();
        loop {
            if todo.quit {
                return None;
            }
            if let Some(wish) = todo.wish.take() {
                return Some(wish);
            }
            todo = self
                .changed
                .wait(todo)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Studio {
    /// `emit` is called on a background thread and must not block.
    pub fn start(
        services: &Services,
        emit: impl Fn(Wish, Result<Preview, StudioError>) + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let mut bench = Bench {
            services: services.clone(),
            photo: None,
            film: None,
        };
        thread::spawn({
            let shared = shared.clone();
            move || {
                while let Some(wish) = shared.next() {
                    let preview = bench.develop(&wish);
                    emit(wish, preview);
                }
            }
        });
        Self(shared)
    }

    /// Replaces the last wish if nobody has started on it.
    pub fn show(&self, wish: Wish) {
        self.0.lock().wish = Some(wish);
        self.0.changed.notify_all();
    }
}

impl Drop for Studio {
    /// Does not wait for the last preview, because the window would.
    fn drop(&mut self) {
        self.0.lock().quit = true;
        self.0.changed.notify_all();
    }
}

/// What stays ready between two wishes.
struct Bench {
    services: Services,
    photo: Option<Photo>,
    film: Option<(Option<Film>, Table)>,
}

struct Photo {
    subject: Subject,
    space: (u32, u32),
    picture: Picture,
    /// Made when an effect needs it.
    small: Option<Picture>,
    seed: usize,
}

impl Bench {
    fn develop(&mut self, wish: &Wish) -> Result<Preview, StudioError> {
        let codec = &*self.services.codec;
        let ready = self
            .photo
            .take()
            .filter(|photo| photo.subject == wish.subject && photo.space == wish.space);
        let is_new = ready.is_none();
        let photo = match ready {
            Some(photo) => photo,
            None => open(&self.services, wish)?,
        };
        let photo = self.photo.insert(photo);

        let table = match self.film.take().filter(|(film, _)| *film == wish.film) {
            Some((_, table)) => table,
            None => match &wish.film {
                Some(film) => colours_of(film, &*self.services.filters)?,
                None => Table::neutral(),
            },
        };
        let (_, table) = self.film.insert((wish.film.clone(), table));

        let recipe = wish.details.recipe.as_ref();
        let adjustments = recipe.map(|recipe| recipe.adjustments).unwrap_or_default();
        let look = Look::of_table(&grade(table, &adjustments), &wish.details);
        if needs_small(look.effects()) && photo.small.is_none() {
            photo.small = Some(small_copy(codec, &photo.picture)?);
        }
        Ok(Preview {
            developed: develop_picture(&look, &photo.picture, photo.small.as_ref(), photo.seed),
            photo: is_new.then(|| photo.picture.clone()),
        })
    }
}

fn open(services: &Services, wish: &Wish) -> Result<Photo, StudioError> {
    let codec = &*services.codec;
    let file;
    let jpeg = match &wish.subject {
        Subject::Scene => SCENE,
        Subject::File(path) => {
            file = services.store.read(path)?;
            &file
        }
    };
    let size = fitting(codec.size(jpeg)?, wish.space);
    let picture = codec.decode(jpeg, Some(size))?;
    Ok(Photo {
        subject: wish.subject.clone(),
        space: wish.space,
        picture: fit(codec, picture, size)?,
        small: None,
        seed: jpeg.len(),
    })
}
