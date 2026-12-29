//! The colour tables of the film looks. They are not part of the app: the
//! user provides them.

use std::io;
use std::path::PathBuf;

pub trait FilterStore: Send + Sync {
    /// The file whose name contains `word`, or `None` if there is none.
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>>;

    /// Where the user puts the filters. It may not exist yet.
    fn folder(&self) -> PathBuf;

    /// Looks for filters in this folder from now on.
    fn use_folder(&self, folder: PathBuf);

    /// Creates the folder if needed.
    fn create_folder(&self) -> io::Result<()>;
}
