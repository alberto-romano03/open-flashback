//! Deleting in a way the user can undo.

use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum TrashError {
    #[error("deleting was cancelled")]
    Cancelled,
    #[error("it could not be deleted: {0}")]
    Failed(String),
}

/// The system's Recycle Bin.
pub trait Trash: Send + Sync {
    /// Moves a file, or a folder and everything in it, to the bin.
    fn discard(&self, path: &Path) -> Result<(), TrashError>;
}
