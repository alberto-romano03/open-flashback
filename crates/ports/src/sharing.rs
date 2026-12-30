//! Handing photos to the user, outside the library.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Files and folders outside the app.
pub trait FolderPicker: Send + Sync {
    /// Asks the user for a folder. Waits for the answer.
    ///
    /// `None` if the user changed their mind.
    fn pick(&self, title: &str) -> Result<Option<PathBuf>, ShareError>;

    /// Asks for the picture of a filter in the same way.
    fn pick_filter(&self, title: &str) -> Result<Option<PathBuf>, ShareError>;

    /// Asks where to save a filter. `name` is the suggestion, with its ending.
    fn save_filter(&self, title: &str, name: &str) -> Result<Option<PathBuf>, ShareError>;

    /// Shows a folder in the file manager.
    fn show(&self, folder: &Path) -> Result<(), ShareError>;
}

/// What to write where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// Created if needed. Other files in it stay.
    pub folder: PathBuf,
    /// Copied under their own names.
    pub copies: Vec<PathBuf>,
    /// Name and content of a zip file.
    pub archive: Option<(String, Vec<PathBuf>)>,
}

pub trait Exporter: Send + Sync {
    /// Reports how many files are done. Files appear only when they are
    /// complete.
    fn export(
        &self,
        export: &Export,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), ShareError>;
}

/// The pictures of the device, which its own app shows.
pub trait PhotoGallery: Send + Sync {
    /// Adds a copy of a JPEG. It replaces an earlier one with the same name.
    fn add(&self, photo: &Path, name: &str) -> Result<(), ShareError>;
}

/// The window of the system that hands files to other apps and to people.
pub trait ShareSheet: Send + Sync {
    /// An empty folder for files that exist only to be shared. They stay until
    /// the next time, because nobody knows when the other app has read them.
    fn folder(&self) -> Result<PathBuf, ShareError>;

    /// Opens the window and does not wait for the user. Must run on the thread
    /// of the app's window.
    fn show(&self, title: &str, files: &[PathBuf]) -> Result<(), ShareError>;
}

#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}
