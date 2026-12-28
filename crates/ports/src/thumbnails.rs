//! Small versions of photos, kept between runs of the app.

use std::path::Path;

/// Only saves time: losing everything in it does no harm, so nothing here
/// reports errors.
pub trait ThumbnailCache: Send + Sync {
    /// The small JPEG stored for this photo, unless the photo changed since.
    fn load(&self, photo: &Path) -> Option<Vec<u8>>;

    fn store(&self, photo: &Path, jpeg: &[u8]);
}
