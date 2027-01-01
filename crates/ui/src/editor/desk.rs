//! What lies on the desk while the editor is open: photos with their drafts,
//! and the films they can start from. Knows nothing about the page.

use std::path::PathBuf;

use flashback_core::app::{Editable, Workspace};
use flashback_core::edit::{Draft, Parts, crop, paste};
use flashback_core::film::Film;
use flashback_core::ports::datetime::LocalDateTime;
use flashback_core::ports::edits::{Crop, CropShape, Edits};
use flashback_core::ports::filters::{FilterDetails, Recipe};
use flashback_core::ports::library::RollId;
use flashback_core::studio::Subject;

/// A photo with what the user does to it.
pub(super) struct Sheet {
    /// `None` until the user has chosen one.
    pub(super) subject: Option<Subject>,
    /// The place in the roll.
    pub(super) index: usize,
    /// The file that the roll shows now.
    pub(super) shown: Option<PathBuf>,
    pub(super) size: (u32, u32),
    pub(super) taken: Option<LocalDateTime>,
    /// Without any changes.
    pub(super) plain: Draft,
    pub(super) saved: Draft,
    pub(super) draft: Draft,
}

impl Sheet {
    fn of_roll(photo: Editable) -> Self {
        Self {
            subject: Some(Subject::File(photo.original)),
            index: photo.index,
            shown: Some(photo.shown),
            size: photo.size,
            taken: Some(photo.taken),
            plain: photo.plain,
            draft: photo.saved.clone(),
            saved: photo.saved,
        }
    }

    pub(super) fn is_changed(&self) -> bool {
        self.draft != self.saved
    }
}

pub(super) enum Task {
    Roll {
        id: RollId,
        film: Film,
    },
    Filter {
        /// The key of the filter that is changed; `None` for a new one.
        editing: Option<String>,
        /// Its name, description and author.
        words: FilterDetails,
    },
}

/// What was copied.
pub(super) struct Clip {
    pub(super) from: usize,
    size: (u32, u32),
    draft: Draft,
    pub(super) parts: Parts,
}

pub(super) struct Desk {
    pub(super) task: Task,
    /// Never empty. A filter has only one.
    pub(super) sheets: Vec<Sheet>,
    pub(super) current: usize,
    /// All films to start from.
    pub(super) starts: Vec<Film>,
    pub(super) clip: Option<Clip>,
    /// The photos that get what was copied. `None` while nobody pastes.
    pub(super) picked: Option<Vec<bool>>,
    /// The crop when the user took hold of it.
    pub(super) held: Crop,
    tilted: Option<Tilted>,
}

/// The last crop that the angle has changed. Tilting starts from what was there
/// before, so that nothing is lost on the way back.
struct Tilted {
    photo: usize,
    before: Crop,
    after: Crop,
}

impl Desk {
    /// `None` if there is no photo at all.
    pub(super) fn of_roll(roll: Workspace, original: &std::path::Path) -> Option<Self> {
        let current = roll
            .photos
            .iter()
            .position(|photo| photo.original == original);
        let sheets: Vec<_> = roll.photos.into_iter().map(Sheet::of_roll).collect();
        (!sheets.is_empty()).then(|| Self {
            starts: vec![roll.film.clone()],
            task: Task::Roll {
                id: roll.id,
                film: roll.film,
            },
            sheets,
            current: current.unwrap_or(0),
            clip: None,
            picked: None,
            held: Crop::default(),
            tilted: None,
        })
    }

    pub(super) fn of_filter(
        editing: Option<String>,
        subject: Option<Subject>,
        from: Option<Film>,
        mut details: FilterDetails,
    ) -> Self {
        // Until the photo is there.
        let size = (4, 3);
        details.recipe.get_or_insert_with(|| Recipe {
            from: from.as_ref().map(|film| film.key().to_owned()),
            ..Recipe::default()
        });
        let draft = Draft::of_filter(&details, size);
        Self {
            sheets: vec![Sheet {
                subject,
                index: 0,
                shown: None,
                size,
                taken: None,
                plain: Draft::default(),
                saved: draft.clone(),
                draft,
            }],
            current: 0,
            starts: from.into_iter().collect(),
            task: Task::Filter {
                editing,
                words: FilterDetails {
                    name: details.name,
                    description: details.description,
                    author: details.author,
                    ..FilterDetails::default()
                },
            },
            clip: None,
            picked: None,
            held: Crop::default(),
            tilted: None,
        }
    }

    pub(super) fn sheet(&self) -> Option<&Sheet> {
        self.sheets.get(self.current)
    }

    pub(super) fn sheet_mut(&mut self) -> Option<&mut Sheet> {
        self.sheets.get_mut(self.current)
    }

    pub(super) fn is_roll(&self) -> bool {
        matches!(self.task, Task::Roll { .. })
    }

    /// The draft as it is without the user. A filter keeps the film that it
    /// starts from, because nothing else says which one it was.
    pub(super) fn plain(&self) -> Draft {
        let Some(sheet) = self.sheet() else {
            return Draft::default();
        };
        let mut plain = sheet.plain.clone();
        if !self.is_roll() {
            plain.look.recipe = Some(Recipe {
                from: sheet.draft.start().map(str::to_owned),
                ..Recipe::default()
            });
        }
        plain
    }

    pub(super) fn film(&self, draft: &Draft) -> Option<Film> {
        let key = draft.start()?;
        let known = self.starts.iter().find(|film| film.key() == key);
        known.cloned().or_else(|| match &self.task {
            // Its filter is gone.
            Task::Roll { film, .. } => Some(film.clone()),
            Task::Filter { .. } => None,
        })
    }

    /// A draft that starts from what the user sees, even if its filter is gone.
    pub(super) fn settled(&self, draft: &Draft) -> Draft {
        let mut settled = draft.clone();
        let film = self.film(draft);
        if let Some(recipe) = &mut settled.look.recipe {
            recipe.from = film.map(|film| film.key().to_owned());
        }
        settled
    }

    /// The film is not there any more, so the photo starts from another one.
    pub(super) fn forget_film(&mut self, gone: &Film) {
        self.starts.retain(|film| film.key() != gone.key());
        let other = match &self.task {
            Task::Roll { film, .. } if film.key() != gone.key() => Some(film.key().to_owned()),
            _ => None,
        };
        if let Some(sheet) = self.sheet_mut()
            && let Some(recipe) = &mut sheet.draft.look.recipe
        {
            recipe.from = other;
        }
    }

    pub(super) fn is_changed(&self) -> bool {
        self.sheets.iter().any(Sheet::is_changed)
    }

    /// The photos to save, with their places in the roll.
    pub(super) fn changes(&self) -> Vec<(usize, Edits)> {
        let changed = self.sheets.iter().filter(|sheet| sheet.is_changed());
        changed
            .map(|sheet| (sheet.index, self.settled(&sheet.draft).edits(&sheet.plain)))
            .collect()
    }

    /// A filter that does what was done to this photo.
    pub(super) fn filter(&self) -> FilterDetails {
        let filter = self
            .sheet()
            .map(|sheet| self.settled(&sheet.draft).filter())
            .unwrap_or_default();
        match &self.task {
            Task::Roll { .. } => filter,
            Task::Filter { words, .. } => FilterDetails {
                name: words.name.clone(),
                description: words.description.clone(),
                author: words.author.clone(),
                ..filter
            },
        }
    }

    /// The photo of a filter has this size. Its crop is always in the middle.
    pub(super) fn measured(&mut self, size: (u32, u32)) -> bool {
        if self.is_roll() {
            return false;
        }
        let Some(sheet) = self.sheet_mut().filter(|sheet| sheet.size != size) else {
            return false;
        };
        sheet.size = size;
        for draft in [&mut sheet.saved, &mut sheet.draft] {
            if draft.crop.shape != CropShape::Original {
                let shape = draft.crop.shape;
                draft.crop = crop::shaped(&Crop::default(), shape, None, size);
            }
        }
        true
    }

    /// Tilts the open photo by this angle, in tenths of a degree.
    pub(super) fn tilt(&mut self, tenths: i16) {
        let photo = self.current;
        let Some(sheet) = self.sheets.get_mut(photo) else {
            return;
        };
        let now = sheet.draft.crop;
        let known = self.tilted.as_ref();
        let known = known.filter(|last| last.photo == photo && last.after == now);
        let before = known.map_or(now, |last| last.before);
        let after = crop::tilted(&before, tenths, sheet.size);
        sheet.draft.crop = after;
        self.tilted = Some(Tilted {
            photo,
            before,
            after,
        });
    }

    pub(super) fn copy(&mut self) {
        let Some(sheet) = self.sheet() else { return };
        let mut parts = Parts::changed(&sheet.draft, &sheet.plain);
        parts.look |= !parts.any();
        self.clip = Some(Clip {
            from: self.current,
            size: sheet.size,
            draft: sheet.draft.clone(),
            parts,
        });
        self.picked = Some(vec![false; self.sheets.len()]);
    }

    /// The draft of a photo after pasting.
    pub(super) fn pasted(&self, index: usize) -> Option<Draft> {
        let (clip, sheet) = (self.clip.as_ref()?, self.sheets.get(index)?);
        let onto = (&sheet.draft, sheet.size);
        Some(paste(&clip.draft, clip.size, onto.0, onto.1, clip.parts))
    }

    /// The photos that can get what was copied.
    pub(super) fn others(&self) -> Vec<usize> {
        let from = self.clip.as_ref().map(|clip| clip.from);
        (0..self.sheets.len())
            .filter(|index| Some(*index) != from)
            .collect()
    }

    pub(super) fn is_picked(&self, index: usize) -> bool {
        let picked = self.picked.as_ref();
        picked.is_some_and(|picked| picked.get(index) == Some(&true))
    }
}
