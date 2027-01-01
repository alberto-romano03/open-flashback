//! The colour tables of the film looks. They are not part of the app: the
//! user provides them.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::edits::{Border, DateStyle, Ratio};

/// What the user wrote about a filter, kept in a `.json` file next to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterDetails {
    /// Empty if the name of the file says it all.
    pub name: String,
    pub description: String,
    pub author: String,
    /// How much of the filter to use, from 0 to 100.
    pub strength: u8,
    pub black_and_white: bool,
    pub effects: Effects,
    /// Cuts every photo to this shape, around its middle.
    pub crop: Option<Ratio>,
    /// Puts a frame around every photo.
    pub border: Option<Border>,
    /// Prints the date on every photo.
    pub date: Option<DateStyle>,
    /// How the filter was made, if it was made in the app.
    pub recipe: Option<Recipe>,
}

/// What a table of colours cannot do, because it depends on where a pixel is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Effects {
    /// Bright parts shine into their surroundings.
    pub bloom: bool,
    /// The edges of the photo have fringes of colour.
    pub aberration: bool,
    /// The corners are darker.
    pub vignette: bool,
    /// Bright parts have a red rim.
    pub halation: bool,
    pub grain: bool,
}

/// A film and what was changed about its colours.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Recipe {
    /// The key of the film; `None` for the colours of the camera.
    pub from: Option<String>,
    pub adjustments: Adjustments,
}

/// Changes of the colours, from -100 to 100. 0 changes nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Adjustments {
    pub exposure: i8,
    pub contrast: i8,
    pub highlights: i8,
    pub shadows: i8,
    pub black_point: i8,
    pub saturation: i8,
    pub temperature: i8,
    pub tint: i8,
}

impl Default for FilterDetails {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            author: String::new(),
            strength: 100,
            black_and_white: false,
            effects: Effects::default(),
            crop: None,
            border: None,
            date: None,
            recipe: None,
        }
    }
}

impl FilterDetails {
    /// Without words, crop, frame and date: only what changes colours and
    /// light.
    #[must_use]
    pub fn only_look(self) -> Self {
        Self {
            strength: self.strength,
            black_and_white: self.black_and_white,
            effects: self.effects,
            recipe: self.recipe,
            ..Self::default()
        }
    }
}

/// A filter that belongs to none of the films the app knows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OwnFilter {
    /// The name of the file without its ending. No other filter has it.
    pub id: String,
    pub file: PathBuf,
    /// The file with the details, if there is one.
    pub details_file: Option<PathBuf>,
    /// When the picture was changed last, to notice a new one.
    pub changed: Option<SystemTime>,
    pub details: FilterDetails,
}

pub trait FilterStore: Send + Sync {
    /// The file whose name contains `word`, or `None` if there is none. Leaves
    /// out filters with details, which are the user's own.
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>>;

    /// All filters that [`find`](Self::find) returns for none of these words,
    /// in the order of their names.
    fn own(&self, words: &[&str]) -> io::Result<Vec<OwnFilter>>;

    /// A filter in any folder.
    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;

    /// Saves a new filter with its details and returns its id. That is `name`,
    /// with a number if there is a filter of that name.
    fn add(&self, name: &str, picture: &[u8], details: &FilterDetails) -> io::Result<String>;

    /// Changes the details of a filter that is there.
    fn describe(&self, filter: &OwnFilter, details: &FilterDetails) -> io::Result<()>;

    /// Changes the picture of a filter too.
    fn replace(
        &self,
        filter: &OwnFilter,
        picture: &[u8],
        details: &FilterDetails,
    ) -> io::Result<()>;

    /// Writes a filter to any file, also over an old one.
    fn write(&self, file: &Path, picture: &[u8]) -> io::Result<()>;

    /// Where the user puts the filters. It may not exist yet.
    fn folder(&self) -> PathBuf;

    /// Looks for filters in this folder from now on.
    fn use_folder(&self, folder: PathBuf);

    /// Creates the folder if needed.
    fn create_folder(&self) -> io::Result<()>;
}
