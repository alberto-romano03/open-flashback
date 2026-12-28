//! The films a roll can be developed with.

/// A film look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
}

impl Film {
    /// In the order they are offered.
    pub const ALL: [Self; 7] = [
        Self::Classic,
        Self::Cine,
        Self::Beta,
        Self::Mono,
        Self::Gold,
        Self::RetroHaze,
        Self::Sample,
    ];

    /// As stored in `roll.json` and sent by the camera.
    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "#flashbackclassic",
            Self::Cine => "#flashbackcine",
            Self::Beta => "#flashbackbeta",
            Self::Mono => "#flashbackmono",
            Self::Gold => "#flashbackgold",
            Self::RetroHaze => "#retrohaze",
            Self::Sample => "#sample",
        }
    }

    /// Key of the developed photos in `roll.json`: the name without `#`.
    pub fn key(self) -> &'static str {
        self.name().trim_start_matches('#')
    }

    /// For people.
    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Cine => "Cine",
            Self::Beta => "Beta",
            Self::Mono => "Mono",
            Self::Gold => "Gold",
            Self::RetroHaze => "Retro Haze",
            Self::Sample => "Sample",
        }
    }

    /// What the name of its filter contains. The later ones are used if there
    /// is no other: some films share a filter and differ in what comes after.
    pub fn filters(self) -> &'static [&'static str] {
        match self {
            Self::Classic => &["classic"],
            Self::Cine => &["cine", "classic"],
            Self::Beta => &["beta"],
            Self::Mono => &["mono", "beta"],
            Self::Gold => &["gold"],
            Self::RetroHaze => &["haze"],
            Self::Sample => &["sample"],
        }
    }

    /// Finds a film by its name, key or short name, ignoring case.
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
            assert_eq!(Film::by_name(film.name()), Some(film));
            assert_eq!(Film::by_name(film.key()), Some(film));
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
}
