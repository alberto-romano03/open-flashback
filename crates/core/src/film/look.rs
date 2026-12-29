//! Applies a film to the colours of a photo.
//!
//! Each film is a table of 64 × 64 × 64 colours, which the user provides as a
//! picture. Red and green take the nearest entry, and blue mixes two of them
//! (see `docs/ARCHITECTURE.md`, "Photos"). All of that depends only on the 6-bit
//! red and green and the 8-bit blue, so the final colours are worked out once
//! and developing a pixel is a single lookup.

use std::hash::{Hash, Hasher};
use std::io::{self, Cursor, ErrorKind};
use std::sync::Arc;

use flashback_ports::filters::{FilterDetails, FilterStore};

use super::Film;

const EDGE: usize = 64;
/// The tables are pictures of 8 × 8 tiles. Blue selects the tile.
const TILES: usize = 8;
const PICTURE: usize = TILES * EDGE;
const COLOURS: usize = 256 * EDGE * EDGE;

/// Why a film cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum LookError {
    #[error("there is no filter for {0:?}")]
    Missing(Film),
    #[error("the filter for {0:?} is not a PNG picture of 512 x 512 pixels")]
    Unusable(Film),
    #[error("the filter for {film:?} cannot be read: {source}")]
    Unreadable { film: Film, source: io::Error },
}

/// A filter that is not saved yet, to see what it does.
#[derive(Debug, Clone)]
pub struct Trial {
    picture: Arc<[u8]>,
    strength: u8,
    grey: bool,
}

impl Trial {
    pub fn new(picture: Arc<[u8]>, details: &FilterDetails) -> Self {
        Self {
            picture,
            strength: details.strength.min(100),
            grey: details.black_and_white,
        }
    }

    pub fn picture(&self) -> &Arc<[u8]> {
        &self.picture
    }

    /// Whether only strength and colour differ.
    pub fn is_same_file(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture)
    }

    fn parts(&self) -> (*const u8, usize, u8, bool) {
        let picture = &self.picture;
        (picture.as_ptr(), picture.len(), self.strength, self.grey)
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
    /// The nearest entry for each 8-bit red or green.
    nearest: [u8; 256],
    /// Final colours, indexed by blue, green entry, red entry.
    colours: Box<[[u8; 3]; COLOURS]>,
    /// How much of the film to use, from 0 to 100.
    strength: u8,
    /// Whether what is left of the photo is grey, like the film.
    grey: bool,
}

impl Look {
    /// Uses the first filter that there is for this film.
    pub fn load(film: &Film, filters: &dyn FilterStore) -> Result<Self, LookError> {
        let unreadable = |source| LookError::Unreadable {
            film: film.clone(),
            source,
        };
        if let Film::Own(own) = film {
            let filter = own.filter();
            let png = match filters.read(&filter.file) {
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return Err(LookError::Missing(film.clone()));
                }
                png => png.map_err(unreadable)?,
            };
            return Self::of_trial(&Trial::new(png.into(), &filter.details))
                .ok_or_else(|| LookError::Unusable(film.clone()));
        }
        for word in film.filters() {
            if let Some(png) = filters.find(word).map_err(unreadable)? {
                return decode(&png)
                    .and_then(|picture| Self::new(film, &picture))
                    .ok_or_else(|| LookError::Unusable(film.clone()));
            }
        }
        match film {
            Film::Sample => Self::new(film, &sample()).ok_or(LookError::Unusable(Film::Sample)),
            _ => Err(LookError::Missing(film.clone())),
        }
    }

    /// `None` if the picture is no filter.
    pub fn of_trial(trial: &Trial) -> Option<Self> {
        let mut look = Self::build(&decode(&trial.picture)?, trial.grey, false)?;
        look.strength = trial.strength;
        Some(look)
    }

    fn new(film: &Film, picture: &[[u8; 3]]) -> Option<Self> {
        let mixes_green = *film == Film::Cine && !has_mixed_green(picture);
        Self::build(picture, film.is_grey(), mixes_green)
    }

    fn build(picture: &[[u8; 3]], is_grey: bool, mixes_green: bool) -> Option<Self> {
        let entry = |tile: usize, green: usize, red: usize| -> [f32; 3] {
            let x = tile % TILES * EDGE + red;
            let y = tile / TILES * EDGE + green;
            picture[y * PICTURE + x].map(f32::from)
        };

        let mut colours = Vec::with_capacity(COLOURS);
        for blue in 0..=255u8 {
            let position = position(blue);
            let below = position as usize;
            let above = (below + 1).min(EDGE - 1);
            let share = position.fract();
            for green in 0..EDGE {
                for red in 0..EDGE {
                    let (low, high) = (entry(below, green, red), entry(above, green, red));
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
        Some(Self {
            nearest: std::array::from_fn(|value| (position(value as u8) + 0.5) as u8),
            colours: colours.try_into().ok()?,
            strength: 100,
            grey: is_grey,
        })
    }

    /// Develops pixels in place. `rgb` holds three bytes per pixel.
    pub fn apply(&self, rgb: &mut [u8]) {
        if self.strength < 100 {
            return self.apply_in_part(rgb);
        }
        for pixel in rgb.as_chunks_mut::<3>().0 {
            let [red, green, blue] = pixel.map(usize::from);
            let red = usize::from(self.nearest[red]);
            let green = usize::from(self.nearest[green]);
            // The remainder never changes the index; it only shows the
            // compiler that no bounds check is needed.
            *pixel = self.colours[((blue * EDGE + green) * EDGE + red) % COLOURS];
        }
    }

    /// Mixes the film with the photo itself, which keeps all its shades.
    fn apply_in_part(&self, rgb: &mut [u8]) {
        let strength = u32::from(self.strength);
        for pixel in rgb.as_chunks_mut::<3>().0 {
            let [red, green, blue] = pixel.map(usize::from);
            let (red, green) = (self.nearest[red], self.nearest[green]);
            let entry = (blue * EDGE + usize::from(green)) * EDGE + usize::from(red);
            let film = self.colours[entry % COLOURS];
            let photo = if self.grey {
                grey(pixel.map(f32::from)).map(|value| (value + 0.5) as u8)
            } else {
                *pixel
            };
            for ((pixel, film), photo) in pixel.iter_mut().zip(film).zip(photo) {
                let mixed = u32::from(film) * strength + u32::from(photo) * (100 - strength);
                // Never more than 255.
                *pixel = ((mixed + 50) / 100) as u8;
            }
        }
    }
}

/// Where an 8-bit value lies between the entries 0 and 63.
fn position(value: u8) -> f32 {
    f32::from(value) / 255.0 * (EDGE - 1) as f32
}

/// Mono has no colour, also with a filter in colour. Grey stays as it is.
fn grey([red, green, blue]: [f32; 3]) -> [f32; 3] {
    [0.2126 * red + 0.7152 * green + 0.0722 * blue; 3]
}

/// What makes Cine out of the filter for Classic.
fn mix_green([red, green, blue]: [f32; 3]) -> [f32; 3] {
    [red, 0.2 * green + 0.8 * blue, blue]
}

/// Whether [`mix_green`] is already part of a filter. After it, green and blue
/// are never further apart than a fifth of the range.
fn has_mixed_green(picture: &[[u8; 3]]) -> bool {
    picture
        .iter()
        .all(|[_, green, blue]| green.abs_diff(*blue) <= 52)
}

/// The filter that comes with the app: a bit more contrast, teal shadows and
/// warm lights. It was made up for this app and has no model.
fn sample() -> Vec<[u8; 3]> {
    const SHADOWS: [f32; 3] = [0.04, 0.11, 0.13];
    const LIGHTS: [f32; 3] = [1.0, 0.94, 0.82];
    const TINT: f32 = 0.28;
    let colour = |x: usize, y: usize| {
        let entry = [x % EDGE, y % EDGE, y / EDGE * TILES + x / EDGE];
        let rgb = entry.map(|value| {
            let value = value as f32 / (EDGE - 1) as f32;
            0.6 * value + 0.4 * value * value * (3.0 - 2.0 * value)
        });
        let [brightness, ..] = grey(rgb);
        std::array::from_fn(|c| {
            let tone = SHADOWS[c] + (LIGHTS[c] - SHADOWS[c]) * brightness;
            ((rgb[c] + (tone - rgb[c]) * TINT) * 255.0 + 0.5) as u8
        })
    };
    (0..PICTURE)
        .flat_map(|y| (0..PICTURE).map(move |x| colour(x, y)))
        .collect()
}

fn decode(png: &[u8]) -> Option<Vec<[u8; 3]>> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (PICTURE, PICTURE) {
        return None;
    }
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let colours = reader.next_frame(&mut bytes).ok()?.color_type;
    let pixels: Vec<_> = match colours {
        png::ColorType::Rgb => bytes.as_chunks::<3>().0.to_vec(),
        png::ColorType::Rgba => {
            let pixels = bytes.as_chunks::<4>().0.iter();
            pixels
                .map(|[red, green, blue, _]| [*red, *green, *blue])
                .collect()
        }
        png::ColorType::Grayscale => bytes.iter().map(|grey| [*grey; 3]).collect(),
        png::ColorType::GrayscaleAlpha => {
            let pixels = bytes.as_chunks::<2>().0.iter();
            pixels.map(|[grey, _]| [*grey; 3]).collect()
        }
        png::ColorType::Indexed => return None,
    };
    (pixels.len() == PICTURE * PICTURE).then_some(pixels)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use flashback_ports::filters::OwnFilter;

    use super::*;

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
        let look = Look::new(&Film::Classic, &decode(&png).unwrap()).unwrap();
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
                &decode(&encode(kind, PICTURE as u32, &bytes)).unwrap(),
            )
            .unwrap();
            assert_eq!(developed(&look, [1, 2, 3]), [9, 9, 9], "{kind:?}");
        }
    }

    #[test]
    fn leftover_bytes_are_left_alone() {
        let mut bytes = [255; 5];
        let png = filter(|_| [0; 3]);
        Look::new(&Film::Mono, &decode(&png).unwrap())
            .unwrap()
            .apply(&mut bytes);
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
