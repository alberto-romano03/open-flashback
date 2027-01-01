//! Edits of a single photo: its look, its crop, its frame and its date.

pub mod crop;
mod draw;
mod layout;
mod turn;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::{Border, Crop, CropShape, DateStamp, DateStyle, Edits, Part};
use flashback_ports::filters::{FilterDetails, Recipe};

use crop::Like as _;
pub(crate) use draw::develop_part;
pub use draw::{Drawing, Photo};
pub use layout::Layout;
pub(crate) use turn::hide_corners;
pub use turn::{turned, turned_size};

use crate::film::Film;

/// Everything about how a photo will look, without gaps. An editor changes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Draft {
    /// Only what changes colours and light.
    pub look: FilterDetails,
    pub crop: Crop,
    pub border: Border,
    pub date: DateStamp,
}

impl Draft {
    /// What a photo of this size gets from a film alone. `dated` prints the
    /// usual date if the film has none of its own.
    pub fn of_film(film: Option<&Film>, photo: (u32, u32), dated: bool) -> Self {
        let details = film.and_then(Film::details);
        let date = details.and_then(|details| details.date.clone());
        Self {
            look: FilterDetails {
                effects: details.map(|details| details.effects).unwrap_or_default(),
                recipe: Some(Recipe {
                    from: film.map(|film| film.key().to_owned()),
                    ..Recipe::default()
                }),
                ..FilterDetails::default()
            },
            crop: details
                .and_then(|details| details.crop)
                .map_or_else(Crop::default, |ratio| {
                    crop::shaped(&Crop::default(), CropShape::Ratio(ratio), None, photo)
                }),
            border: details
                .and_then(|details| details.border)
                .unwrap_or_default(),
            date: DateStamp {
                printed: date.is_some() || dated,
                style: date.unwrap_or_default(),
            },
        }
    }

    /// With the changes of the user.
    #[must_use]
    pub fn with(self, edits: &Edits) -> Self {
        let edits = edits.clone();
        Self {
            look: edits.look.unwrap_or(self.look),
            crop: edits.crop.unwrap_or(self.crop),
            border: edits.border.unwrap_or(self.border),
            date: edits.date.unwrap_or(self.date),
        }
    }

    /// What differs from `film`, which the film brings by itself.
    pub fn edits(&self, film: &Self) -> Edits {
        fn changed<T: Clone + PartialEq>(new: &T, old: &T) -> Option<T> {
            (new != old).then(|| new.clone())
        }
        Edits {
            look: changed(&self.look, &film.look),
            crop: changed(&self.crop, &film.crop),
            border: changed(&self.border, &film.border),
            date: changed(&self.date, &film.date),
        }
    }

    /// Starts again from another film, which may bring its own effects, crop,
    /// frame and date. What it does not bring stays.
    pub fn start_from(&mut self, film: Option<&Film>, photo: (u32, u32)) {
        let brought = Self::of_film(film, photo, false);
        let recipe = self.look.recipe.get_or_insert_default();
        recipe.from = film.map(|film| film.key().to_owned());
        let Some(details) = film.and_then(Film::details) else {
            return;
        };
        self.look.effects = details.effects;
        if details.crop.is_some() {
            // Which way is up does not depend on the film.
            let turned = Crop {
                turn: self.crop.turn,
                ..Crop::default()
            };
            self.crop = crop::shaped(&turned, brought.crop.shape, None, photo);
        }
        if details.border.is_some() {
            self.border = brought.border;
        }
        if details.date.is_some() {
            self.date = brought.date;
        }
    }

    /// The film that the look starts from.
    pub fn start(&self) -> Option<&str> {
        self.look.recipe.as_ref()?.from.as_deref()
    }

    /// A filter that does the same to every photo. Only a crop with a fixed
    /// shape fits others.
    pub fn filter(&self) -> FilterDetails {
        FilterDetails {
            crop: match self.crop.shape {
                CropShape::Ratio(ratio) => Some(ratio),
                CropShape::Original | CropShape::Free => None,
            },
            border: Some(self.border).filter(Border::is_there),
            date: self.date.printed.then(|| self.date.style.clone()),
            ..self.look.clone()
        }
    }

    /// The draft of a filter that is there already.
    pub fn of_filter(details: &FilterDetails, photo: (u32, u32)) -> Self {
        let crop = details
            .crop
            .map(|ratio| crop::shaped(&Crop::default(), CropShape::Ratio(ratio), None, photo));
        Self {
            look: details.clone().only_look(),
            crop: crop.unwrap_or_default(),
            border: details.border.unwrap_or_default(),
            date: DateStamp {
                printed: details.date.is_some(),
                style: details.date.clone().unwrap_or_default(),
            },
        }
    }
}

/// Which parts of a draft to paste onto another photo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Parts {
    pub look: bool,
    pub crop: bool,
    pub border: bool,
    pub date: bool,
}

impl Parts {
    /// What differs between two drafts of the same photo.
    pub fn changed(new: &Draft, old: &Draft) -> Self {
        Self {
            look: new.look != old.look,
            crop: new.crop != old.crop,
            border: new.border != old.border,
            date: new.date != old.date,
        }
    }

    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// `onto` with parts of another photo. `from_size` and `onto_size` are those of
/// the photos: a crop moves to the middle if one is upright and the other not.
pub fn paste(
    from: &Draft,
    from_size: (u32, u32),
    onto: &Draft,
    onto_size: (u32, u32),
    parts: Parts,
) -> Draft {
    let mut pasted = onto.clone();
    if parts.look {
        pasted.look = from.look.clone();
    }
    if parts.crop {
        let same = (from_size.0 > from_size.1) == (onto_size.0 > onto_size.1);
        pasted.crop = match from.crop.shape {
            CropShape::Ratio(_) if same => {
                crop::shaped(&from.crop, from.crop.shape, from.crop.tall, onto_size)
                    .like(&from.crop, from_size, onto_size)
            }
            CropShape::Ratio(_) => {
                let middle = Crop {
                    part: Part::WHOLE,
                    ..from.crop
                };
                crop::shaped(&middle, from.crop.shape, from.crop.tall, onto_size)
            }
            CropShape::Original | CropShape::Free => {
                crop::shaped(&from.crop, from.crop.shape, from.crop.tall, onto_size)
                    .like(&from.crop, from_size, onto_size)
            }
        };
    }
    if parts.border {
        pasted.border = from.border;
    }
    if parts.date {
        pasted.date = from.date.clone();
    }
    pasted
}

/// Year, month and day as they are printed, one word each.
pub fn words(style: &DateStyle, date: &LocalDateTime) -> Vec<String> {
    use flashback_ports::edits::DateFormat;

    let (year, month, day) = date.date();
    let (year, month, day) = (
        format!("'{:02}", year % 100),
        format!("{month:02}"),
        format!("{day:02}"),
    );
    match style.format {
        DateFormat::YearMonth => vec![year, month],
        DateFormat::YearMonthDay => vec![year, month, day],
        DateFormat::DayMonthYear => vec![day, month, year],
        DateFormat::MonthDayYear => vec![month, day, year],
    }
}

#[cfg(test)]
mod tests {
    use flashback_ports::edits::{Colour, Ratio};
    use flashback_ports::filters::{Effects, OwnFilter};

    use super::*;

    const WIDE: (u32, u32) = (4144, 3088);
    const TALL: (u32, u32) = (3088, 4144);

    fn film() -> Film {
        Film::own(OwnFilter {
            id: "Postcard".to_owned(),
            file: "Postcard.png".into(),
            details_file: None,
            changed: None,
            details: FilterDetails {
                effects: Effects {
                    grain: true,
                    ..Effects::default()
                },
                crop: Some(Ratio(3, 2)),
                border: Some(Border {
                    size: 6,
                    bottom: 16,
                    colour: Colour::WHITE,
                }),
                date: Some(DateStyle::default()),
                ..FilterDetails::default()
            },
        })
    }

    #[test]
    fn only_differences_from_the_film_are_edits() {
        let plain = Draft::of_film(Some(&Film::Gold), WIDE, false);
        assert!(plain.edits(&plain).is_empty() && !plain.date.printed);
        assert!(Draft::of_film(Some(&Film::Gold), WIDE, true).date.printed);

        let film = Draft::of_film(Some(&film()), WIDE, false);
        assert_eq!(film.border.size, 6);
        let without = Draft {
            border: Border::default(),
            ..film.clone()
        };
        let edits = without.edits(&film);
        assert_eq!(edits.border, Some(Border::default()));
        assert!(edits.look.is_none() && edits.crop.is_none() && edits.date.is_none());
        assert_eq!(film.clone().with(&edits), without);
        // With another film, the rest is as that film says.
        let other = plain.with(&edits);
        assert_eq!((other.border.size, other.crop), (0, Crop::default()));
    }

    #[test]
    fn a_film_brings_only_what_it_has() {
        let mut draft = Draft::of_film(None, WIDE, false);
        draft.border.size = 9;
        draft.start_from(Some(&Film::Gold), WIDE);
        assert_eq!(
            (draft.start(), draft.border.size),
            (Some("flashbackgold"), 9)
        );
        draft.start_from(Some(&film()), WIDE);
        assert_eq!(
            (draft.start(), draft.border.size),
            (Some("own:Postcard"), 6)
        );
        assert!(draft.look.effects.grain && draft.date.printed);
        assert_eq!(draft.crop.shape, CropShape::Ratio(Ratio(3, 2)));
        draft.start_from(None, WIDE);
        assert_eq!((draft.start(), draft.border.size), (None, 6));
    }

    #[test]
    fn a_filter_keeps_only_the_shape_of_the_crop() {
        let mut draft = Draft::of_film(Some(&film()), WIDE, false);
        draft.crop = crop::moved(&draft.crop, 0.0, -0.05, WIDE);
        let filter = draft.filter();
        assert_eq!(
            (filter.crop, filter.border.unwrap().bottom),
            (Some(Ratio(3, 2)), 16)
        );
        let again = Draft::of_filter(&filter, TALL);
        assert!(again.crop.part.left > 0 && again.crop.part.top == 0);
        assert_eq!(
            (again.border, again.date),
            (draft.border, draft.date.clone())
        );
        draft.crop.shape = CropShape::Free;
        assert_eq!(draft.filter().crop, None);
    }

    #[test]
    fn pasting_takes_only_the_chosen_parts() {
        let from = Draft::of_film(Some(&film()), WIDE, false);
        let onto = Draft::of_film(Some(&Film::Mono), WIDE, false);
        let parts = Parts::changed(&from, &onto);
        assert_eq!(
            parts,
            Parts {
                look: true,
                crop: true,
                border: true,
                date: true
            }
        );
        let only = Parts {
            crop: true,
            ..Parts::default()
        };
        let pasted = paste(&from, WIDE, &onto, WIDE, only);
        assert_eq!((pasted.crop, pasted.border), (from.crop, onto.border));
        assert_eq!(pasted.look, onto.look);

        // The place is kept, except on a photo that stands.
        let moved = Draft {
            crop: crop::moved(&from.crop, 0.0, 1.0, WIDE),
            ..from
        };
        let pasted = paste(&moved, WIDE, &onto, WIDE, only);
        assert_eq!(pasted.crop, moved.crop);
        let pasted = paste(&moved, WIDE, &onto, TALL, only).crop.part;
        assert!(
            pasted.height == 1_000_000 && pasted.left.abs_diff(52_690) < 20,
            "{pasted:?}"
        );
    }

    #[test]
    fn dates_have_four_orders() {
        use flashback_ports::edits::DateFormat;
        let date = LocalDateTime::parse("2026-08-02T10:00:00").unwrap();
        let text = DateFormat::ALL.map(|format| {
            let style = DateStyle {
                format,
                ..DateStyle::default()
            };
            words(&style, &date).join(" ")
        });
        assert_eq!(text, ["'26 08", "'26 08 02", "02 08 '26", "08 02 '26"]);
    }
}
