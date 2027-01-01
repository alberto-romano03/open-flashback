//! The films a roll can be developed with.

use std::sync::Arc;

use flashback_ports::filters::{FilterDetails, FilterStore, OwnFilter};
use flashback_ports::library::is_plain_file_name;

/// A film look.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Film {
    Classic,
    Cine,
    Beta,
    Mono,
    Gold,
    RetroHaze,
    /// Made for this app, so that it can develop before the user has added a
    /// filter.
    Sample,
    /// A filter that the user added.
    Own(Arc<OwnFilm>),
}

/// A film that is the user's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OwnFilm {
    key: String,
    label: String,
    filter: OwnFilter,
}

impl OwnFilm {
    /// How a roll remembers the film with this filter. No other film has a
    /// colon in its name.
    pub fn key_for(id: &str) -> String {
        format!("own:{id}")
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn filter(&self) -> &OwnFilter {
        &self.filter
    }
}

/// Takes the endings of a filter off a file name.
fn without_endings(file: &str) -> &str {
    let mut name = file;
    while let Some((stem, end)) = name.rsplit_once('.')
        && !stem.is_empty()
        && ["png", "lut"]
            .iter()
            .any(|known| end.eq_ignore_ascii_case(known))
    {
        name = stem;
    }
    name
}

/// A name for people out of a file name: `sera_d-estate.lut.png` becomes
/// `Sera d estate`.
pub fn readable_name(file: &str) -> String {
    let name = without_endings(file);
    let words: Vec<_> = name
        .split(['_', '-', ' '])
        .filter(|word| !word.is_empty())
        .collect();
    let name = words.join(" ");
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => file.to_owned(),
    }
}

/// A file name, without its ending, out of a name for people.
pub fn file_name(name: &str) -> String {
    const LONGEST: usize = 60;
    /// Windows keeps these for devices, whatever comes after a dot.
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let kept = |c: &char| is_plain_file_name(&format!("a{c}"));
    let name: String = name.chars().filter(kept).take(LONGEST).collect();
    // Otherwise the file would be found under a shorter name.
    let name = without_endings(name.trim_matches(['.', ' '])).trim_end_matches(['.', ' ']);
    let first = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let port = |device: &str| {
        let number = first.strip_prefix(device);
        number.is_some_and(|number| {
            let mut letters = number.chars();
            letters.next().is_some_and(char::is_numeric) && letters.next().is_none()
        })
    };
    if name.is_empty() {
        "Filter".to_owned()
    } else if DEVICES.contains(&&*first) || port("com") || port("lpt") {
        format!("Filter {name}")
    } else {
        name.to_owned()
    }
}

impl Film {
    /// The film with a filter of the user.
    pub fn own(filter: OwnFilter) -> Self {
        let name = filter.details.name.as_str();
        let label = if name.is_empty() {
            readable_name(&filter.id)
        } else {
            name.to_owned()
        };
        Self::Own(Arc::new(OwnFilm {
            key: OwnFilm::key_for(&filter.id),
            label,
            filter,
        }))
    }

    /// The films that every app has, in the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::Classic,
        Self::Cine,
        Self::Beta,
        Self::Mono,
        Self::Gold,
        Self::RetroHaze,
        Self::Sample,
    ];

    /// The films that every app has, then those of the user.
    pub fn list(filters: &dyn FilterStore) -> Vec<Self> {
        let words: Vec<_> = Self::ALL
            .iter()
            .flat_map(|film| film.filters())
            .copied()
            .collect();
        let own = filters.own(&words).unwrap_or_else(|error| {
            tracing::warn!(%error, "the filter folder cannot be read");
            Vec::new()
        });
        Self::ALL
            .into_iter()
            .chain(own.into_iter().map(Self::own))
            .collect()
    }

    /// Finds a film by what is written in a roll or in a recipe.
    pub fn find(name: &str, filters: &dyn FilterStore) -> Option<Self> {
        let listed = || {
            let mut films = Self::list(filters).into_iter();
            films.find(|film| film.key() == name)
        };
        Self::by_name(name).or_else(listed)
    }

    /// What the user wrote about a film of their own.
    pub fn details(&self) -> Option<&FilterDetails> {
        match self {
            Self::Own(own) => Some(&own.filter().details),
            _ => None,
        }
    }

    /// As stored in `roll.json` and sent by the camera.
    pub fn name(&self) -> &str {
        match self {
            Self::Classic => "#flashbackclassic",
            Self::Cine => "#flashbackcine",
            Self::Beta => "#flashbackbeta",
            Self::Mono => "#flashbackmono",
            Self::Gold => "#flashbackgold",
            Self::RetroHaze => "#retrohaze",
            Self::Sample => "#sample",
            Self::Own(own) => own.key(),
        }
    }

    /// Key of the developed photos in `roll.json`: the name without `#`.
    pub fn key(&self) -> &str {
        self.name().trim_start_matches('#')
    }

    /// For people.
    pub fn label(&self) -> &str {
        match self {
            Self::Classic => "Classic",
            Self::Cine => "Cine",
            Self::Beta => "Beta",
            Self::Mono => "Mono",
            Self::Gold => "Gold",
            Self::RetroHaze => "Retro Haze",
            Self::Sample => "Sample",
            Self::Own(own) => own.label(),
        }
    }

    /// What the name of its filter contains. The later ones are used if there
    /// is no other: some films share a filter and differ in what comes after.
    pub fn filters(&self) -> &'static [&'static str] {
        match self {
            Self::Classic => &["classic"],
            Self::Cine => &["cine", "classic"],
            Self::Beta => &["beta"],
            Self::Mono => &["mono", "beta"],
            Self::Gold => &["gold"],
            Self::RetroHaze => &["haze"],
            Self::Sample => &["sample"],
            // It has a file, which needs no search.
            Self::Own(_) => &[],
        }
    }

    /// Photos with this film have no colour.
    pub fn is_grey(&self) -> bool {
        match self {
            Self::Mono => true,
            Self::Own(own) => own.filter.details.black_and_white,
            _ => false,
        }
    }

    /// The key of a film whose name a roll knows, even if there is no such
    /// film any more.
    pub fn key_of(name: &str) -> String {
        Self::by_name(name).map_or_else(|| name.to_owned(), |film| film.key().to_owned())
    }

    /// Finds a film that every app has by its name, key or short name,
    /// ignoring case.
    pub fn by_name(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        let by_short_name = match name.as_str() {
            "classic" => Some(Self::Classic),
            "cine" => Some(Self::Cine),
            "beta" => Some(Self::Beta),
            "mono" => Some(Self::Mono),
            "gold" => Some(Self::Gold),
            "retro" | "haze" => Some(Self::RetroHaze),
            "sample" => Some(Self::Sample),
            _ => None,
        };
        by_short_name.or_else(|| {
            Self::ALL
                .into_iter()
                .find(|film| [film.name(), film.key()].contains(&&*name))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_way_to_name_a_film() {
        for film in Film::ALL {
            assert_eq!(Film::by_name(film.name()).as_ref(), Some(&film));
            assert_eq!(Film::by_name(film.key()).as_ref(), Some(&film));
        }
        for (name, film) in [
            ("gold", Film::Gold),
            (" MONO ", Film::Mono),
            ("#FlashbackCine", Film::Cine),
            ("retro", Film::RetroHaze),
            ("haze", Film::RetroHaze),
            ("retrohaze", Film::RetroHaze),
        ] {
            assert_eq!(Film::by_name(name), Some(film), "{name}");
        }
        for unknown in ["", "#", "#gold", "kodak"] {
            assert_eq!(Film::by_name(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn names_and_file_names() {
        for (file, name) in [
            ("neutral.png", "Neutral"),
            ("golden_hour-2.lut.PNG", "Golden hour 2"),
            ("été", "Été"),
            ("v1.5 warm.png", "V1.5 warm"),
            ("--.png", "--.png"),
        ] {
            assert_eq!(readable_name(file), name);
        }
        for (name, file) in [
            ("Golden Hour", "Golden Hour"),
            ("a/b: c?", "ab c"),
            ("夏", "夏"),
            ("..", "Filter"),
            (" x. ", "x"),
            ("Sunset.png", "Sunset"),
            ("v1.LUT.", "v1"),
            ("v1.5", "v1.5"),
            ("Con", "Filter Con"),
            ("nul.old", "Filter nul.old"),
            ("COM1", "Filter COM1"),
            ("Coma", "Coma"),
            ("Contrast", "Contrast"),
        ] {
            assert_eq!(file_name(name), file, "{name}");
        }
        assert_eq!(file_name(&"x".repeat(300)).len(), 60);
    }
}
