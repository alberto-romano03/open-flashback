//! The colour tables of the film looks. They are not part of the app: the
//! user provides them.

use std::io;

pub trait FilterStore: Send + Sync {
    /// The file whose name contains `word`, or `None` if there is none.
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>>;
}
