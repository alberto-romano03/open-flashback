//! The fonts that the user adds for the date on photos.

use std::io;
use std::path::Path;

pub trait FontStore: Send + Sync {
    /// The file names of all fonts, sorted.
    fn list(&self) -> io::Result<Vec<String>>;

    fn read(&self, name: &str) -> io::Result<Vec<u8>>;

    /// Reads a font from anywhere.
    fn open(&self, file: &Path) -> io::Result<Vec<u8>>;

    /// Puts a font with this file name to the others and returns its name
    /// there. A font that is there already is not added again.
    fn add(&self, name: &str, font: &[u8]) -> io::Result<String>;
}
