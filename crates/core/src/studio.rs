//! Shows what the editor does to a photo while the user changes it.
//!
//! The photo and the film are kept ready, so that moving a slider only has to
//! work out the new colours. Everything is in the size of the preview.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::{Border, Crop, Turn};
use flashback_ports::image::{ImageError, Picture};
use flashback_ports::library::StoreError;

use crate::app::Services;
use crate::edit::{self, Draft, Drawing, hide_corners};
use crate::film::{
    Film, Letters, Look, LookError, StampError, Table, colours_of, needs_small, small_copy,
};
use crate::pictures::{SCENE, fit, fitting};

/// The photo to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// The one that comes with the app.
    Scene,
    /// A JPEG as it came from the camera.
    File(PathBuf),
}

/// Shown where a tilted photo has no pixels. They are always cut off.
const NOTHING: [u8; 3] = [24, 22, 20];

/// What the user wants to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    pub subject: Subject,
    /// The space for the photo in screen pixels.
    pub space: (u32, u32),
    /// The film from which the look of the draft starts; `None` for the
    /// colours of the camera.
    pub film: Option<Film>,
    pub draft: Draft,
    /// Leave out the crop, the frame and the date, to choose the crop. The
    /// photo is turned all the same.
    pub whole: bool,
    /// Also show the date from close up, in exactly this size.
    pub close_up: Option<(u32, u32)>,
    /// The date of a photo that does not tell when it was taken.
    pub otherwise: Option<LocalDateTime>,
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
    #[error(transparent)]
    Digits(#[from] StampError),
}

#[derive(Debug)]
pub struct Preview {
    /// The photo without any film, if it is another one than the last time.
    pub photo: Option<Picture>,
    pub developed: Picture,
    /// Missing also if the photo has no date.
    pub close_up: Option<Picture>,
    /// Full size of the photo.
    pub size: (u32, u32),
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
            letters: None,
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
    letters: Option<(String, Letters)>,
}

struct Photo {
    subject: Subject,
    space: (u32, u32),
    /// Full size.
    size: (u32, u32),
    taken: Option<LocalDateTime>,
    /// For the space, if nothing is cut off.
    picture: Picture,
    /// Larger, for a photo that is cut or seen from close up. The edge of what
    /// it was made for comes first.
    large: Option<(u32, Picture)>,
    /// Made when an effect needs it.
    small: Option<Picture>,
    /// The picture that is used, turned like this. The edge of `large` comes
    /// with it, if it was made from that.
    turned: Option<((Turn, Option<u32>), Picture)>,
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

        let mut draft = wish.draft.clone();
        if wish.whole {
            draft.crop = Crop {
                turn: draft.crop.turn,
                ..Crop::default()
            };
            draft.border = Border::default();
            draft.date.printed = false;
        }
        let font = draft.date.font();
        let letters = match self.letters.take().filter(|(name, _)| name == font) {
            Some((_, letters)) => letters,
            None => Letters::load(font, &*self.services.fonts)?,
        };
        let (_, letters) = self.letters.insert((font.to_owned(), letters));

        let look = Look::cooked(wish.film.as_ref(), table, &draft.look);
        if needs_small(look.effects()) && photo.small.is_none() {
            photo.small = Some(small_copy(codec, &photo.picture)?);
        }
        let drawing = Drawing {
            codec,
            draft: &draft,
            look: &look,
            letters,
        };
        let close_up = wish.close_up.filter(|_| draft.date.printed);
        photo.enlarge(&self.services, &drawing, close_up.is_some())?;

        // The sample has a date, if nothing else has one.
        let sample = || codec.taken(SCENE);
        let taken = photo.taken.clone();
        let taken = taken.or_else(|| wish.otherwise.clone()).or_else(sample);
        let Some(taken) = taken else {
            return Err(ImageError::Decode("no date".to_owned()).into());
        };
        let turn = draft.crop.turn;
        photo.turn(turn);
        let large = photo.large.as_ref().map(|(_, large)| large);
        let turned = photo.turned.as_ref().map(|(_, turned)| turned);
        let small = photo.small.as_ref().filter(|_| !turn.is_none());
        let small = small.map(|small| edit::turned(small, turn));
        let source = edit::Photo {
            picture: turned.or(large).unwrap_or(&photo.picture),
            size: photo.size,
            small: small.as_ref().or(photo.small.as_ref()),
            seed: photo.seed,
            taken: &taken,
        };
        let close_up = close_up.map(|pixels| drawing.close_up(&source, pixels));
        let mut developed = drawing.preview(&source, wish.space)?;
        if wish.whole && turn.tilt != 0 {
            hide_corners(&mut developed, turn, NOTHING);
        }
        Ok(Preview {
            developed,
            close_up: close_up.transpose()?.flatten(),
            photo: is_new.then(|| photo.picture.clone()),
            size: photo.size,
        })
    }
}

impl Photo {
    /// Turns the picture that is used, if that has not been done yet.
    fn turn(&mut self, turn: Turn) {
        let wanted = (turn, self.large.as_ref().map(|(edge, _)| *edge));
        if turn.is_none() {
            self.turned = None;
        } else if self.turned.as_ref().is_none_or(|(made, _)| *made != wanted) {
            let large = self.large.as_ref().map(|(_, large)| large);
            let turned = edit::turned(large.unwrap_or(&self.picture), turn);
            self.turned = Some((wanted, turned));
        }
    }

    /// Gets a larger version if the crop is so small that it would be blurred,
    /// and frees it when nobody needs it.
    fn enlarge(
        &mut self,
        services: &Services,
        drawing: &Drawing<'_>,
        close: bool,
    ) -> Result<(), StudioError> {
        let full = self.size.0.max(self.size.1);
        let wanted = if close {
            full
        } else {
            let sheet = drawing.layout(self.size).sheet;
            let seen = fitting(sheet.size, self.space);
            let scale = f64::from(seen.0) / f64::from(sheet.size.0.max(1));
            (f64::from(full) * scale).ceil() as u32
        };
        let there = self.picture.width.max(self.picture.height);
        if wanted <= there + there / 50 {
            self.large = None;
        } else if self.large.as_ref().is_none_or(|(edge, _)| *edge < wanted) {
            let jpeg = read(services, &self.subject)?;
            let share = |side: u32| side_of(side, wanted, full);
            let size = (share(self.size.0), share(self.size.1));
            self.large = Some((wanted, services.codec.decode(&jpeg, Some(size))?));
        }
        Ok(())
    }
}

/// `side` in a photo whose long side goes from `full` to `wanted`.
fn side_of(side: u32, wanted: u32, full: u32) -> u32 {
    let length = u64::from(side) * u64::from(wanted) / u64::from(full.max(1));
    u32::try_from(length).unwrap_or(u32::MAX).max(1)
}

fn read(services: &Services, subject: &Subject) -> Result<Cow<'static, [u8]>, StoreError> {
    Ok(match subject {
        Subject::Scene => SCENE.into(),
        Subject::File(path) => services.store.read(path)?.into(),
    })
}

fn open(services: &Services, wish: &Wish) -> Result<Photo, StudioError> {
    let codec = &*services.codec;
    let jpeg = read(services, &wish.subject)?;
    let full = codec.size(&jpeg)?;
    let size = fitting(full, wish.space);
    let picture = codec.decode(&jpeg, Some(size))?;
    Ok(Photo {
        subject: wish.subject.clone(),
        space: wish.space,
        size: full,
        taken: codec.taken(&jpeg),
        picture: fit(codec, picture, size)?,
        large: None,
        small: None,
        turned: None,
        seed: jpeg.len(),
    })
}
