//! Developing a roll: every camera JPG gets the look of a film.
//!
//! The new photos are prepared next to the old ones and replace them only when
//! all are done, so a roll never shows two films at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::filters::FilterStore;
use flashback_ports::image::{ImageCodec, ImageError};
use flashback_ports::library::{Roll, RollFolder, RollId, RollStore, StoreError};
use indexmap::IndexMap;

use crate::film::{Digits, Film, Look, LookError, Stamp, StampError};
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
    /// Position in [`Roll::frames`] and the name of the new file.
    photos: Vec<(usize, String)>,
}

impl Staged {
    /// The film that was used.
    pub fn film(&self) -> &Film {
        &self.film
    }
}

/// One photo to develop.
struct Job {
    frame: usize,
    source: PathBuf,
    output: String,
}

/// Where photos and films come from.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub store: &'a dyn RollStore,
    pub codec: &'a dyn ImageCodec,
    pub filters: &'a dyn FilterStore,
}

/// How a roll is developed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub film: Film,
    /// Print year and month on every photo.
    pub date_stamp: bool,
    /// Use the look that comes with the app if this film has no filter.
    pub or_sample: bool,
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
    let Tools {
        store,
        codec,
        filters,
    } = tools;
    let mut jobs = Vec::new();
    for (frame, photo) in roll.frames.iter().enumerate() {
        // An empty name means the camera had no JPG.
        let Some(name) = local_name(&photo.jpg_name) else {
            continue;
        };
        jobs.push(Job {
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
    let (film, look) = match Look::load(&style.film, filters) {
        Err(LookError::Missing(film)) if style.or_sample => {
            tracing::info!(?film, "no filter yet, using the sample");
            (Film::Sample, Look::load(&Film::Sample, filters)?)
        }
        look => (style.film, look?),
    };
    let digits = style.date_stamp.then(Digits::new).transpose()?;
    let print = digits.as_ref().map(|digits| Print {
        digits,
        film: &film,
        // For photos that do not tell when they were taken.
        date: &roll.created_at,
    });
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
                develop_one(store, codec, id, job, &look, print.as_ref())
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
    Ok(Staged { film, photos })
}

/// What the date on the photos needs.
struct Print<'a> {
    digits: &'a Digits,
    film: &'a Film,
    date: &'a LocalDateTime,
}

/// `false` if the photo is not on disk, which is not an error.
fn develop_one(
    store: &dyn RollStore,
    codec: &dyn ImageCodec,
    id: &RollId,
    job: &Job,
    look: &Look,
    print: Option<&Print<'_>>,
) -> Result<bool, DevelopError> {
    let jpeg = match store.read(&job.source) {
        Ok(jpeg) => jpeg,
        Err(error) if error.is_missing() => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let failed = |source| DevelopError::Image {
        name: job.output.clone(),
        source,
    };
    let stamp = match print {
        Some(print) => {
            let taken = codec.taken(&jpeg);
            let date = taken.as_ref().unwrap_or(print.date);
            let size = codec.size(&jpeg).map_err(failed)?;
            Some(Stamp::new(print.digits, print.film, date, size))
        }
        None => None,
    };
    let mut edit = |first_row: usize, rgb: &mut [u8]| {
        look.apply(rgb);
        if let Some(stamp) = &stamp {
            stamp.apply(first_row, rgb);
        }
    };
    let developed = codec.edit(&jpeg, &mut edit).map_err(failed)?;
    store.stage_developed(id, &job.output, &developed)?;
    Ok(true)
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
    roll.developed = true;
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
