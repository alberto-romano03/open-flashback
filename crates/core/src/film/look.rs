//! Applies a film to the colours of a photo.
//!
//! Each film is a [`Table`] of 64 × 64 × 64 colours, which the user provides as
//! a picture. Blue mixes two entries. For the films of the camera, red and green
//! take the nearest one (see `docs/ARCHITECTURE.md`, "Photos"). All of that
//! depends only on the 6-bit red and green and the 8-bit blue, so the final
//! colours are worked out once and developing a pixel is a single lookup. The
//! user's own filters mix the entries for red and green too, because strong
//! changes would show steps in a clear sky.

use std::hash::{Hash, Hasher};
use std::io::{self, ErrorKind};
use std::sync::Arc;

use flashback_ports::filters::{Effects, FilterDetails, FilterStore, Recipe};

use super::Film;
use super::grade;
use super::table::{EDGE, Table};

const COLOURS: usize = 256 * EDGE * EDGE;

/// Why a film cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum LookError {
    #[error("there is no filter for {0:?}")]
    Missing(Film),
    #[error("the filter for {0:?} is not a PNG picture of 512 x 512 pixels")]
    Unusable(Film),
    /// Something was made from a film that is not there any more.
    #[error("there is no film {0}")]
    Gone(String),
    #[error("the filter for {film:?} cannot be read: {source}")]
    Unreadable { film: Film, source: io::Error },
}

/// A filter that is not saved yet, to see what it does.
#[derive(Debug, Clone)]
pub struct Trial {
    picture: Arc<[u8]>,
    strength: u8,
    grey: bool,
    effects: Effects,
}

impl Trial {
    pub fn new(picture: Arc<[u8]>, details: &FilterDetails) -> Self {
        Self {
            picture,
            strength: details.strength.min(100),
            grey: details.black_and_white,
            effects: details.effects,
        }
    }

    pub fn picture(&self) -> &Arc<[u8]> {
        &self.picture
    }

    /// Whether only strength and colour differ.
    pub fn is_same_file(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture)
    }

    fn parts(&self) -> (*const u8, usize, u8, bool, Effects) {
        let picture = &self.picture;
        (
            picture.as_ptr(),
            picture.len(),
            self.strength,
            self.grey,
            self.effects,
        )
    }
}

/// Only looks at whether the picture is the same one in memory, because
/// comparing all of it would take long.
impl PartialEq for Trial {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for Trial {}

impl Hash for Trial {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

/// A film that is ready to use. Takes 3 MB, so drop it after developing.
pub struct Look {
    /// The entry below each 8-bit red or green, and how close the next one is,
    /// from 0 to 256.
    places: [(u8, u16); 256],
    /// Final colours, indexed by blue, green entry, red entry.
    colours: Box<[[u8; 3]]>,
    /// Mix the entries for red and green.
    smooth: bool,
    /// How much of the film to use, from 0 to 100.
    strength: u8,
    /// Whether what is left of the photo is grey, like the film.
    grey: bool,
    /// Whether the photo will have no colours at all.
    colourless: bool,
    effects: Effects,
}

/// The table of a film as it is in its file, or the one that comes with the app.
fn open(film: &Film, filters: &dyn FilterStore) -> Result<Table, LookError> {
    let unreadable = |source| LookError::Unreadable {
        film: film.clone(),
        source,
    };
    let unusable = || LookError::Unusable(film.clone());
    if let Film::Own(own) = film {
        return match filters.read(&own.filter().file) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Err(LookError::Missing(film.clone()))
            }
            png => Table::decode(&png.map_err(unreadable)?).ok_or_else(unusable),
        };
    }
    for word in film.filters() {
        if let Some(png) = filters.find(word).map_err(unreadable)? {
            return Table::decode(&png).ok_or_else(unusable);
        }
    }
    match film {
        Film::Sample => Ok(sample()),
        _ => Err(LookError::Missing(film.clone())),
    }
}

/// All colours of a film, as a photo gets them.
pub fn colours_of(film: &Film, filters: &dyn FilterStore) -> Result<Table, LookError> {
    let table = open(film, filters)?;
    Ok(match film {
        Film::Own(own) => finished(&table, &own.filter().details),
        _ if film.is_grey() => table.map(|_, colour| grey(colour)),
        _ if mixes_green(film, &table) => table.map(|_, colour| mix_green(colour)),
        _ => table,
    })
}

/// The film that a recipe starts from, if there is one.
fn start_of(recipe: &Recipe, filters: &dyn FilterStore) -> Result<Option<Film>, LookError> {
    let find = |key: &String| Film::find(key, filters).ok_or_else(|| LookError::Gone(key.clone()));
    recipe.from.as_ref().map(find).transpose()
}

/// The colours that a recipe leads to.
pub fn cook(recipe: &Recipe, filters: &dyn FilterStore) -> Result<Table, LookError> {
    let film = start_of(recipe, filters)?;
    let colours = film.map(|film| colours_of(&film, filters));
    let colours = colours.transpose()?.unwrap_or_else(Table::neutral);
    Ok(grade(&colours, &recipe.adjustments))
}

/// A table that needs no details any more, except for the effects.
pub fn finished(table: &Table, details: &FilterDetails) -> Table {
    if details.strength >= 100 && !details.black_and_white {
        return table.clone();
    }
    let share = f32::from(details.strength.min(100)) / 100.0;
    table.map(|photo, film| {
        let (photo, film) = if details.black_and_white {
            (grey(photo), grey(film))
        } else {
            (photo, film)
        };
        std::array::from_fn(|c| photo[c] + (film[c] - photo[c]) * share)
    })
}

impl Look {
    /// Uses the first filter that there is for this film.
    pub fn load(film: &Film, filters: &dyn FilterStore) -> Result<Self, LookError> {
        let table = open(film, filters)?;
        Ok(match film {
            Film::Own(own) => Self::of_table(&table, &own.filter().details),
            _ => Self::new(film, &table),
        })
    }

    /// A look that the user made for a single photo.
    pub fn made(details: &FilterDetails, filters: &dyn FilterStore) -> Result<Self, LookError> {
        let film = match &details.recipe {
            Some(recipe) => start_of(recipe, filters)?,
            None => None,
        };
        let colours = film.as_ref().map(|film| colours_of(film, filters));
        let colours = colours.transpose()?.unwrap_or_else(Table::neutral);
        Ok(Self::cooked(film.as_ref(), &colours, details))
    }

    /// The same if the film and its colours are known already.
    pub fn cooked(film: Option<&Film>, colours: &Table, details: &FilterDetails) -> Self {
        let recipe = details.recipe.as_ref();
        let adjustments = recipe.map(|recipe| recipe.adjustments).unwrap_or_default();
        let look = Self::of_table(&grade(colours, &adjustments), details);
        Self {
            colourless: look.colourless || film.is_some_and(Film::is_grey),
            ..look
        }
    }

    /// `None` if the picture is no filter.
    pub fn of_trial(trial: &Trial) -> Option<Self> {
        let details = FilterDetails {
            strength: trial.strength,
            black_and_white: trial.grey,
            effects: trial.effects,
            ..FilterDetails::default()
        };
        Some(Self::of_table(&Table::decode(&trial.picture)?, &details))
    }

    /// The look of a user's own filter.
    pub fn of_table(table: &Table, details: &FilterDetails) -> Self {
        Self {
            smooth: true,
            strength: details.strength.min(100),
            effects: details.effects,
            ..Self::build(table, details.black_and_white, false)
        }
    }

    fn new(film: &Film, table: &Table) -> Self {
        Self::build(table, film.is_grey(), mixes_green(film, table))
    }

    fn build(table: &Table, is_grey: bool, mixes_green: bool) -> Self {
        let mut colours = Vec::with_capacity(COLOURS);
        for blue in 0..=255u8 {
            let position = position(blue);
            let below = position as usize;
            let above = (below + 1).min(EDGE - 1);
            let share = position.fract();
            for green in 0..EDGE {
                for red in 0..EDGE {
                    let low = table.entry([red, green, below]);
                    let high = table.entry([red, green, above]);
                    let mixed = [0, 1, 2].map(|c| low[c] + (high[c] - low[c]) * share);
                    let finished = if is_grey {
                        grey(mixed)
                    } else if mixes_green {
                        mix_green(mixed)
                    } else {
                        mixed
                    };
                    // `as` keeps the value between 0 and 255.
                    colours.push(finished.map(|value| (value + 0.5) as u8));
                }
            }
        }
        Self {
            places: std::array::from_fn(|value| {
                let position = position(value as u8);
                let below = (position as u8).min(EDGE as u8 - 2);
                (below, ((position - f32::from(below)) * 256.0 + 0.5) as u16)
            }),
            colours: colours.into(),
            smooth: false,
            strength: 100,
            grey: is_grey,
            colourless: is_grey,
            effects: Effects::default(),
        }
    }

    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// Whether photos lose their colours.
    pub fn is_colourless(&self) -> bool {
        self.colourless
    }

    /// Gives pixels the colours of the film. `rgb` holds three bytes for each.
    pub fn apply(&self, rgb: &mut [u8]) {
        if self.smooth {
            return self.apply_smoothly(rgb);
        }
        // The nearest entry for each value.
        let nearest = self
            .places
            .map(|(below, share)| usize::from(below) + usize::from(share >= 128));
        for pixel in rgb.as_chunks_mut::<3>().0 {
            let [red, green, blue] = pixel.map(usize::from);
            let (red, green) = (nearest[red], nearest[green]);
            *pixel = self.colours[(blue * EDGE + green) * EDGE + red];
        }
    }

    /// Mixes neighbouring entries, and the film with the photo itself.
    fn apply_smoothly(&self, rgb: &mut [u8]) {
        let strength = u32::from(self.strength);
        for pixel in rgb.as_chunks_mut::<3>().0 {
            let [red, green, blue] = pixel.map(usize::from);
            let ((red, right), (green, down)) = (self.places[red], self.places[green]);
            let (right, down) = (u32::from(right), u32::from(down));
            let first = (blue * EDGE + usize::from(green)) * EDGE + usize::from(red);
            let entry = |further: usize| self.colours[first + further];
            let corners = [entry(0), entry(1), entry(EDGE), entry(EDGE + 1)];
            let photo = if self.grey {
                grey(pixel.map(f32::from)).map(|value| (value + 0.5) as u8)
            } else {
                *pixel
            };
            for (c, value) in pixel.iter_mut().enumerate() {
                let [a, b, below_a, below_b] = corners.map(|colour| u32::from(colour[c]));
                let above = a * (256 - right) + b * right;
                let below = below_a * (256 - right) + below_b * right;
                // Times 65536.
                let film = above * (256 - down) + below * down;
                let mixed = u64::from(film) * u64::from(strength)
                    + (u64::from(photo[c]) << 16) * u64::from(100 - strength);
                // Never more than 255.
                *value = ((mixed + (50 << 16)) / (100 << 16)) as u8;
            }
        }
    }
}

/// Where an 8-bit value lies between the entries 0 and 63.
fn position(value: u8) -> f32 {
    f32::from(value) / 255.0 * (EDGE - 1) as f32
}

/// Mono has no colour, also with a filter in colour. Grey stays as it is.
pub(super) fn grey([red, green, blue]: [f32; 3]) -> [f32; 3] {
    [0.2126 * red + 0.7152 * green + 0.0722 * blue; 3]
}

/// What makes Cine out of the filter for Classic.
fn mix_green([red, green, blue]: [f32; 3]) -> [f32; 3] {
    [red, 0.2 * green + 0.8 * blue, blue]
}

/// Whether [`mix_green`] is needed and not yet part of the filter. After it,
/// green and blue are never further apart than a fifth of the range.
fn mixes_green(film: &Film, table: &Table) -> bool {
    let mixed = |[_, green, blue]: &[u8; 3]| green.abs_diff(*blue) <= 52;
    *film == Film::Cine && !table.colours().iter().all(mixed)
}

/// The filter that comes with the app: a bit more contrast, teal shadows and
/// warm lights. It was made up for this app and has no model.
fn sample() -> Table {
    const SHADOWS: [f32; 3] = [0.04, 0.11, 0.13];
    const LIGHTS: [f32; 3] = [1.0, 0.94, 0.82];
    const TINT: f32 = 0.28;
    Table::new(|colour| {
        let rgb = colour.map(|value| 0.6 * value + 0.4 * value * value * (3.0 - 2.0 * value));
        let [brightness, ..] = grey(rgb);
        std::array::from_fn(|c| {
            let tone = SHADOWS[c] + (LIGHTS[c] - SHADOWS[c]) * brightness;
            rgb[c] + (tone - rgb[c]) * TINT
        })
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use flashback_ports::filters::OwnFilter;

    use super::*;

    const TILES: usize = 8;
    const PICTURE: usize = TILES * EDGE;

    struct Folder(Vec<(&'static str, Vec<u8>)>);

    impl FilterStore for Folder {
        fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>> {
            let found = self.0.iter().find(|(name, _)| *name == word);
            Ok(found.map(|(_, png)| png.clone()))
        }

        fn own(&self, _: &[&str]) -> io::Result<Vec<OwnFilter>> {
            Ok(Vec::new())
        }

        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            let found = self.find(&file.to_string_lossy())?;
            found.ok_or_else(|| ErrorKind::NotFound.into())
        }

        fn add(&self, _: &str, _: &[u8], _: &FilterDetails) -> io::Result<String> {
            Err(ErrorKind::Unsupported.into())
        }

        fn describe(&self, _: &OwnFilter, _: &FilterDetails) -> io::Result<()> {
            Err(ErrorKind::Unsupported.into())
        }

        fn replace(&self, _: &OwnFilter, _: &[u8], _: &FilterDetails) -> io::Result<()> {
            Err(ErrorKind::Unsupported.into())
        }

        fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
            Err(ErrorKind::Unsupported.into())
        }

        fn folder(&self) -> std::path::PathBuf {
            std::path::PathBuf::new()
        }

        fn use_folder(&self, _: std::path::PathBuf) {}

        fn create_folder(&self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A filter with a colour for each red, green and blue from 0 to 63.
    fn filter(colour: impl Fn([u8; 3]) -> [u8; 3]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for y in 0..PICTURE {
            for x in 0..PICTURE {
                let blue = y / EDGE * TILES + x / EDGE;
                let entry = [x % EDGE, y % EDGE, blue].map(|value| value as u8);
                bytes.extend(colour(entry));
            }
        }
        encode(png::ColorType::Rgb, PICTURE as u32, &bytes)
    }

    fn encode(kind: png::ColorType, side: u32, bytes: &[u8]) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, side, side);
        encoder.set_color(kind);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(bytes).unwrap();
        writer.finish().unwrap();
        file
    }

    fn developed(look: &Look, pixel: [u8; 3]) -> [u8; 3] {
        let mut pixel = pixel;
        look.apply(&mut pixel);
        pixel
    }

    #[test]
    fn reads_every_entry_from_its_place() {
        // Times four, and colours swapped so that a mix-up shows.
        let png = filter(|[red, green, blue]| [blue * 4, red * 4, green * 4]);
        let look = Look::new(&Film::Classic, &Table::decode(&png).unwrap());
        assert_eq!(developed(&look, [0, 0, 0]), [0, 0, 0]);
        assert_eq!(developed(&look, [255, 255, 255]), [252, 252, 252]);
        // Entries 10, 20 and 40 of 63.
        assert_eq!(developed(&look, [40, 81, 162]), [160, 40, 80]);
        // Red and green take the nearest entry, blue lies between two.
        assert_eq!(developed(&look, [42, 79, 164]), [162, 40, 80]);
    }

    #[test]
    fn mono_is_grey_with_any_filter() {
        let folder = Folder(vec![("beta", filter(|colour| colour.map(|c| c * 4)))]);
        let look = Look::load(&Film::Mono, &folder).unwrap();
        let [red, green, blue] = developed(&look, [200, 90, 30]);
        assert!(red == green && green == blue);
        assert!(developed(&look, [0, 255, 0])[0] > developed(&look, [0, 0, 255])[0]);
    }

    #[test]
    fn cine_mixes_green_only_once() {
        let classic = filter(|colour| colour.map(|c| c * 4));
        let done = filter(|colour| {
            let mixed = mix_green(colour.map(|c| f32::from(c) * 4.0));
            mixed.map(|value| (value + 0.5) as u8)
        });
        let own = Look::load(&Film::Cine, &Folder(vec![("cine", done)])).unwrap();
        let made = Look::load(&Film::Cine, &Folder(vec![("classic", classic)])).unwrap();
        for pixel in [[0, 255, 0], [255, 255, 0], [10, 200, 255], [81, 162, 40]] {
            let (own, made) = (developed(&own, pixel), developed(&made, pixel));
            assert!(own.iter().zip(made).all(|(a, b)| a.abs_diff(b) <= 1));
        }
        assert_eq!(developed(&made, [0, 255, 0]), [0, 50, 0]);
    }

    #[test]
    fn says_what_is_wrong_with_a_filter() {
        let load = |files| Look::load(&Film::Gold, &Folder(files)).map(|_| ());
        assert!(matches!(load(vec![]), Err(LookError::Missing(Film::Gold))));
        let small = encode(png::ColorType::Rgb, 64, &[0; 64 * 64 * 3]);
        for png in [small, b"not a picture".to_vec()] {
            let result = load(vec![("gold", png)]);
            assert!(matches!(result, Err(LookError::Unusable(Film::Gold))));
        }
    }

    #[test]
    fn reads_other_kinds_of_png() {
        let pixels = PICTURE * PICTURE;
        for (kind, bytes) in [
            (png::ColorType::Rgba, [9, 9, 9, 255].repeat(pixels)),
            (png::ColorType::Grayscale, vec![9; pixels]),
            (png::ColorType::GrayscaleAlpha, [9, 255].repeat(pixels)),
        ] {
            let look = Look::new(
                &Film::Gold,
                &Table::decode(&encode(kind, PICTURE as u32, &bytes)).unwrap(),
            );
            assert_eq!(developed(&look, [1, 2, 3]), [9, 9, 9], "{kind:?}");
        }
    }

    #[test]
    fn leftover_bytes_are_left_alone() {
        let mut bytes = [255; 5];
        let png = filter(|_| [0; 3]);
        Look::new(&Film::Mono, &Table::decode(&png).unwrap()).apply(&mut bytes);
        assert_eq!(bytes, [0, 0, 0, 255, 255]);
    }

    #[test]
    fn the_sample_needs_no_file_but_uses_one() {
        let look = Look::load(&Film::Sample, &Folder(Vec::new())).unwrap();
        let [black, grey, white] = [[0; 3], [128; 3], [255; 3]].map(|grey| developed(&look, grey));
        assert!(black.iter().zip(grey).all(|(a, b)| *a < b));
        assert!(grey.iter().zip(white).all(|(a, b)| *a < b));
        assert!(black[2] > black[0], "cold shadows: {black:?}");
        assert!(white[0] > white[2], "warm lights: {white:?}");

        let own = Folder(vec![("sample", filter(|_| [1, 2, 3]))]);
        let look = Look::load(&Film::Sample, &own).unwrap();
        assert_eq!(developed(&look, [90; 3]), [1, 2, 3]);
    }

    fn own(strength: u8, black_and_white: bool) -> Film {
        Film::own(OwnFilter {
            id: "warm".to_owned(),
            file: "warm".into(),
            details_file: None,
            changed: None,
            details: FilterDetails {
                strength,
                black_and_white,
                ..FilterDetails::default()
            },
        })
    }

    #[test]
    fn own_filters_have_a_strength() {
        let folder = Folder(vec![("warm", filter(|_| [200, 100, 0]))]);
        let develop = |strength, grey, pixel| {
            developed(&Look::load(&own(strength, grey), &folder).unwrap(), pixel)
        };
        assert_eq!(develop(100, false, [9, 9, 9]), [200, 100, 0]);
        assert_eq!(develop(50, false, [100, 100, 100]), [150, 100, 50]);
        // Every shade of the photo survives, not only 64 of them.
        let none = Look::load(&own(0, false), &folder).unwrap();
        for shade in 0..=255 {
            assert_eq!(developed(&none, [shade; 3]), [shade; 3]);
        }
        for strength in [0, 40, 100] {
            let [red, green, blue] = develop(strength, true, [250, 20, 90]);
            assert!(red == green && green == blue, "{strength}");
        }
    }

    #[test]
    fn own_filters_keep_every_shade() {
        let neutral = Folder(vec![("warm", Table::neutral().encode().unwrap())]);
        let look = Look::load(&own(100, false), &neutral).unwrap();
        for shade in 0..=255u8 {
            let pixel = [shade, 255 - shade, shade / 2];
            let developed = developed(&look, pixel);
            let apart = pixel.iter().zip(developed).map(|(a, b)| a.abs_diff(b));
            assert!(apart.max().unwrap() <= 1, "{pixel:?} {developed:?}");
        }
    }

    /// An exported table does the same as the filter with its details.
    #[test]
    fn a_finished_table_needs_no_details() {
        let folder = Folder(vec![(
            "warm",
            Table::new(|[red, green, blue]| [red.sqrt(), green, blue * blue])
                .encode()
                .unwrap(),
        )]);
        for (strength, black_and_white) in [(100, false), (40, false), (100, true), (70, true)] {
            let film = own(strength, black_and_white);
            let look = Look::load(&film, &folder).unwrap();
            let table = colours_of(&film, &folder).unwrap();
            let finished = Look::of_table(&table, &FilterDetails::default());
            for pixel in [[0; 3], [255; 3], [200, 90, 30], [20, 130, 240]] {
                let (a, b) = (developed(&look, pixel), developed(&finished, pixel));
                assert!(
                    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2),
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn says_what_is_wrong_with_an_own_filter() {
        let film = own(100, false);
        let load = |files| Look::load(&film, &Folder(files)).map(|_| ());
        assert!(matches!(load(vec![]), Err(LookError::Missing(missing)) if missing == film));
        let photo = load(vec![("warm", b"no".to_vec())]);
        assert!(matches!(photo, Err(LookError::Unusable(unusable)) if unusable == film));
    }

    #[test]
    fn a_trial_is_the_same_only_with_the_same_picture_and_details() {
        let picture: Arc<[u8]> = vec![1, 2, 3].into();
        let trial = |strength| {
            let details = FilterDetails {
                strength,
                ..FilterDetails::default()
            };
            Trial::new(picture.clone(), &details)
        };
        assert_eq!(trial(50), trial(50));
        assert_ne!(trial(50), trial(60));
        assert_ne!(
            trial(50),
            Trial::new(
                vec![1, 2, 3].into(),
                &FilterDetails {
                    strength: 50,
                    ..FilterDetails::default()
                }
            )
        );
    }
}
