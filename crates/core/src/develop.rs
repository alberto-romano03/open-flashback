//! Developing a roll: every camera JPG gets the look of a film.
//!
//! The new photos are prepared next to the old ones and replace them only when
//! all are done, so a roll never shows two films at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::Edits;
use flashback_ports::filters::{FilterDetails, FilterStore};
use flashback_ports::fonts::FontStore;
use flashback_ports::image::{ImageCodec, ImageError, Picture};
use flashback_ports::library::{Roll, RollFolder, RollId, RollStore, StoreError};
use indexmap::IndexMap;

use crate::edit::{Draft, Drawing, develop_part};
use crate::film::{Film, Letters, Look, LookError, StampError, View};
use crate::protocol::media::{frame_key, local_name};

/// More than this mostly makes the rest of the computer slower.
const MOST_WORKERS: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum DevelopError {
    #[error("this roll has no JPG photos to develop")]
    NoPhotos,
    #[error("the JPG photos of this roll are missing")]
    PhotosMissing,
    #[error("developing was cancelled")]
    Cancelled,
    #[error("{name}: {source}")]
    Image { name: String, source: ImageError },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Look(#[from] LookError),
    #[error(transparent)]
    Stamp(#[from] StampError),
    #[error("developing stopped unexpectedly")]
    Crashed,
}

/// Photos that are ready to replace the current ones.
#[derive(Debug)]
pub struct Staged {
    film: Film,
    scope: Scope,
    date_stamp: bool,
    /// Position in [`Roll::frames`] and the name of the new file.
    photos: Vec<(usize, String)>,
}

impl Staged {
    /// Whether these are single photos with new edits.
    pub fn is_edits(&self) -> bool {
        self.scope != Scope::Roll
    }

    /// The film that was used.
    pub fn film(&self) -> &Film {
        &self.film
    }
}

/// One photo to develop.
struct Job<'a> {
    frame: usize,
    source: PathBuf,
    output: String,
    edits: &'a Edits,
}

/// Where photos and films come from.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub store: &'a dyn RollStore,
    pub codec: &'a dyn ImageCodec,
    pub filters: &'a dyn FilterStore,
    pub fonts: &'a dyn FontStore,
}

/// How a roll is developed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub film: Film,
    /// Print year and month on every photo, if neither the film nor the user
    /// says something else about the date.
    pub date_stamp: bool,
    /// Use the look that comes with the app if this film has no filter.
    pub or_sample: bool,
    pub scope: Scope,
}

/// Which photos of a roll to develop.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Scope {
    /// All, with the edits that were saved before.
    #[default]
    Roll,
    /// Only these, by their position in [`Roll::frames`], with new edits. They
    /// are saved if all goes well.
    Photos(Vec<(usize, Edits)>),
}

impl Scope {
    /// The edits for a photo; `None` if it is not developed.
    fn edits<'a>(&'a self, index: usize, saved: &'a Edits) -> Option<&'a Edits> {
        match self {
            Self::Roll => Some(saved),
            Self::Photos(photos) => {
                let photo = photos.iter().find(|(photo, _)| *photo == index);
                photo.map(|(_, edits)| edits)
            }
        }
    }
}

/// Develops all photos of a roll and stages them. `progress` gets the number
/// of finished photos and the total. On failure nothing stays behind.
pub fn develop(
    tools: Tools<'_>,
    id: &RollId,
    roll: &Roll,
    style: Style,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Staged, DevelopError> {
    let store = tools.store;
    store.discard_staged(id)?;
    let result = stage_all(tools, id, roll, style, cancel, progress);
    if result.is_err()
        && let Err(error) = store.discard_staged(id)
    {
        tracing::warn!(%error, "unfinished photos could not be deleted");
    }
    result
}

fn stage_all(
    tools: Tools<'_>,
    id: &RollId,
    roll: &Roll,
    style: Style,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Staged, DevelopError> {
    let Tools { store, filters, .. } = tools;
    let mut jobs = Vec::new();
    for (frame, photo) in roll.frames.iter().enumerate() {
        // An empty name means the camera had no JPG.
        let Some(name) = local_name(&photo.jpg_name) else {
            continue;
        };
        let Some(edits) = style.scope.edits(frame, &photo.edits) else {
            continue;
        };
        jobs.push(Job {
            edits,
            frame,
            source: store.file_path(id, RollFolder::Jpg, &name)?,
            output: developed_name(&name),
        });
    }
    if jobs.is_empty() {
        return Err(DevelopError::NoPhotos);
    }
    progress(0, jobs.len());

    // Without the filter, the look that comes with the app is better than
    // nothing: the roll can be developed again later.
    let strict = style.scope != Scope::Roll;
    let (film, look) = if strict && jobs.iter().all(|job| job.edits.look.is_some()) {
        // Nobody needs its filter, which may even be gone.
        (style.film, None)
    } else {
        match Look::load(&style.film, filters) {
            Err(LookError::Missing(film)) if style.or_sample => {
                tracing::info!(?film, "no filter yet, using the sample");
                let sample = Look::load(&Film::Sample, filters)?;
                (Film::Sample, Some(Arc::new(sample)))
            }
            look => (style.film, Some(Arc::new(look?))),
        }
    };
    let room = Darkroom {
        tools,
        film: &film,
        look,
        date_stamp: style.date_stamp,
        strict,
        // For photos that do not tell when they were taken.
        date: &roll.created_at,
        looks: Mutex::default(),
        letters: Mutex::default(),
    };
    let workers = thread::available_parallelism()
        .map_or(1, |cores| cores.get() / 2)
        .clamp(1, MOST_WORKERS)
        .min(jobs.len());
    let next = AtomicUsize::new(0);
    let failure = Mutex::new(None);
    let staged = Mutex::new(Vec::with_capacity(jobs.len()));
    let (finished, updates) = mpsc::channel();

    let work = |finished: mpsc::Sender<()>| {
        while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let result = if cancel.load(Ordering::Relaxed) {
                Err(DevelopError::Cancelled)
            } else {
                develop_one(&room, id, job)
            };
            match result {
                Ok(true) => lock(&staged).push((job.frame, job.output.clone())),
                Ok(false) => {}
                Err(error) => {
                    lock(&failure).get_or_insert(error);
                    // Nothing is left for the other workers.
                    next.store(jobs.len(), Ordering::Relaxed);
                    return;
                }
            }
            // The receiver outlives the workers.
            let _ = finished.send(());
        }
    };
    let crashed = thread::scope(|scope| {
        let workers: Vec<_> = (0..workers)
            .map(|_| {
                let finished = finished.clone();
                scope.spawn(|| work(finished))
            })
            .collect();
        drop(finished);
        for (done, ()) in updates.iter().enumerate() {
            progress(done + 1, jobs.len());
        }
        workers.into_iter().any(|worker| worker.join().is_err())
    });

    if let Some(error) = lock(&failure).take() {
        return Err(error);
    }
    if crashed {
        return Err(DevelopError::Crashed);
    }
    let mut photos = std::mem::take(&mut *lock(&staged));
    if photos.is_empty() {
        return Err(DevelopError::PhotosMissing);
    }
    photos.sort_unstable();
    Ok(Staged {
        film,
        scope: style.scope,
        date_stamp: style.date_stamp,
        photos,
    })
}

/// Looks of single photos that stay ready. Each takes 3 MB.
const MOST_LOOKS: usize = 4;

/// What all workers share.
struct Darkroom<'a> {
    tools: Tools<'a>,
    film: &'a Film,
    /// That of the film; `None` if no photo needs it.
    look: Option<Arc<Look>>,
    date_stamp: bool,
    /// Whether the photos must look exactly as the user wants. Otherwise a
    /// photo whose own film is gone gets that of the roll.
    strict: bool,
    date: &'a LocalDateTime,
    looks: Mutex<Vec<(FilterDetails, Arc<Look>)>>,
    letters: Mutex<Vec<(String, Arc<Letters>)>>,
}

impl Darkroom<'_> {
    fn finish(&self, jpeg: &[u8], name: &str, edits: &Edits) -> Result<Vec<u8>, DevelopError> {
        let codec = self.tools.codec;
        let failed = |source| DevelopError::Image {
            name: name.to_owned(),
            source,
        };
        let size = codec.size(jpeg).map_err(failed)?;
        let draft = Draft::of_film(Some(self.film), size, self.date_stamp).with(edits);
        let look = match (&edits.look, &self.look) {
            (None, Some(look)) => look.clone(),
            (edited, _) => self.look(edited.as_ref().unwrap_or(&draft.look))?,
        };
        let letters = self.letters(&draft)?;
        let drawing = Drawing {
            codec,
            draft: &draft,
            look: &look,
            letters: &letters,
        };
        drawing.finish(jpeg, self.date).map_err(failed)
    }

    fn look(&self, details: &FilterDetails) -> Result<Arc<Look>, DevelopError> {
        let known = |looks: &[(FilterDetails, Arc<Look>)]| {
            let look = looks.iter().find(|(known, _)| known == details);
            look.map(|(_, look)| look.clone())
        };
        if let Some(look) = known(&lock(&self.looks)) {
            return Ok(look);
        }
        // Two workers may do this at once, which only costs time.
        let look = match Look::made(details, self.tools.filters) {
            Ok(look) => Arc::new(look),
            Err(error) => match &self.look {
                Some(look) if !self.strict => {
                    tracing::warn!(%error, "a photo gets the film of its roll");
                    look.clone()
                }
                _ => return Err(error.into()),
            },
        };
        let mut looks = lock(&self.looks);
        if looks.len() >= MOST_LOOKS {
            looks.remove(0);
        }
        looks.push((details.clone(), look.clone()));
        Ok(look)
    }

    fn letters(&self, draft: &Draft) -> Result<Arc<Letters>, DevelopError> {
        let name = draft.date.font();
        let mut letters = lock(&self.letters);
        if let Some((_, letters)) = letters.iter().find(|(known, _)| known == name) {
            return Ok(letters.clone());
        }
        let loaded = Arc::new(Letters::load(name, self.tools.fonts)?);
        letters.push((name.to_owned(), loaded.clone()));
        Ok(loaded)
    }
}

/// `false` if the photo is not on disk, which is not an error.
fn develop_one(room: &Darkroom<'_>, id: &RollId, job: &Job<'_>) -> Result<bool, DevelopError> {
    let store = room.tools.store;
    let jpeg = match store.read(&job.source) {
        Ok(jpeg) => jpeg,
        Err(error) if error.is_missing() => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let developed = room.finish(&jpeg, &job.output, job.edits)?;
    store.stage_developed(id, &job.output, &developed)?;
    Ok(true)
}

/// Develops a single photo without saving it. The style has its edits. `date`
/// is for a photo that does not tell when it was taken.
pub fn develop_photo(
    tools: Tools<'_>,
    style: &Style,
    photo: &Path,
    date: &LocalDateTime,
) -> Result<Vec<u8>, DevelopError> {
    let nothing = Edits::default();
    let edits = match &style.scope {
        Scope::Photos(photos) => photos.first().map(|(_, edits)| edits),
        Scope::Roll => None,
    };
    let edits = edits.unwrap_or(&nothing);
    let look = match edits.look {
        Some(_) => None,
        None => Some(Arc::new(Look::load(&style.film, tools.filters)?)),
    };
    let room = Darkroom {
        tools,
        film: &style.film,
        look,
        date_stamp: style.date_stamp,
        strict: true,
        date,
        looks: Mutex::default(),
        letters: Mutex::default(),
    };
    let name = photo.file_name().unwrap_or_default().to_string_lossy();
    room.finish(&tools.store.read(photo)?, &name, edits)
}

/// Develops a photo in memory. `small` is needed for some effects, see
/// [`crate::film::needs_small`].
pub fn develop_picture(
    look: &Look,
    photo: &Picture,
    small: Option<&Picture>,
    seed: usize,
) -> Picture {
    let view = View::whole((photo.width, photo.height));
    Picture {
        width: photo.width,
        height: photo.height,
        rgb: develop_part(look, view, photo, small, seed),
    }
}

/// Puts the new photos in place and notes them in `roll`, which must be saved
/// next.
///
/// A photo that could not be developed because its JPG is gone keeps the
/// developed version it has. The Flutter app deleted that version.
pub fn commit(
    store: &dyn RollStore,
    id: &RollId,
    roll: &mut Roll,
    staged: Staged,
) -> Result<(), StoreError> {
    let names: Vec<String> = staged.photos.iter().map(|(_, name)| name.clone()).collect();
    store.commit_developed(id, &names)?;

    for (index, name) in staged.photos {
        let Some(frame) = roll.frames.get_mut(index) else {
            continue;
        };
        if let Some(edits) = staged.scope.edits(index, &frame.edits).cloned() {
            frame.edits = edits;
        }
        let path = store.file_path(id, RollFolder::Dev, &name)?;
        let new = IndexMap::from([(staged.film.key().to_owned(), path_text(&path))]);
        for old in std::mem::replace(&mut frame.developed, new).into_values() {
            let old = old.rsplit(['/', '\\']).next().unwrap_or_default();
            if !names.iter().any(|name| name.eq_ignore_ascii_case(old))
                && let Err(error) = store.remove_developed(id, old)
            {
                tracing::warn!(%error, "a replaced photo could not be deleted");
            }
        }
    }
    if staged.scope != Scope::Roll {
        return Ok(());
    }
    roll.developed = true;
    roll.developed_date_stamp = Some(staged.date_stamp);
    roll.ready_at = None;
    roll.developed_film = Some(staged.film.name().to_owned());
    roll.developed_film_label = match &staged.film {
        Film::Own(own) => Some(own.label().to_owned()),
        // The app knows what the others are called.
        _ => None,
    };
    Ok(())
}

/// The file name of a developed photo, for example `SN1_00661.jpg`.
pub fn developed_name(jpg_name: &str) -> String {
    let stem = jpg_name.rsplit_once('.').map_or(jpg_name, |(stem, _)| stem);
    debug_assert_eq!(stem.to_lowercase(), frame_key(jpg_name));
    format!("{stem}.jpg")
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
