//! The colour tables of the film looks. They are not part of the app: the
//! user provides them.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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
}

impl Default for FilterDetails {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            author: String::new(),
            strength: 100,
            black_and_white: false,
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

    /// Where the user puts the filters. It may not exist yet.
    fn folder(&self) -> PathBuf;

    /// Looks for filters in this folder from now on.
    fn use_folder(&self, folder: PathBuf);

    /// Creates the folder if needed.
    fn create_folder(&self) -> io::Result<()>;
}
