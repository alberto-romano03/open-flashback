//! Reading and writing photos.

use std::fmt;

use crate::datetime::LocalDateTime;

/// A photo could not be processed.
#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("the photo cannot be read: {0}")]
    Decode(String),
    #[error("the photo cannot be written: {0}")]
    Encode(String),
}

/// A decoded photo, or a small version of one.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Three bytes per pixel, row by row from the top.
    pub rgb: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// A part of a picture, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Reads, changes and writes JPEG photos.
pub trait ImageCodec: Send + Sync {
    /// Decodes `jpeg`, lets `edit` change the pixels, and encodes the result.
    ///
    /// The result is upright, has the original size and keeps the photo's
    /// metadata. `edit` gets the upright photo from top to bottom, one group of
    /// rows after the other: the number of the first row and the RGB bytes.
    fn edit(
        &self,
        jpeg: &[u8],
        edit: &mut dyn FnMut(usize, &mut [u8]),
    ) -> Result<Vec<u8>, ImageError>;

    /// When the photo was taken, if its metadata tells.
    fn taken(&self, jpeg: &[u8]) -> Option<LocalDateTime>;

    /// Width and height of a photo when it is upright, without decoding it.
    fn size(&self, jpeg: &[u8]) -> Result<(u32, u32), ImageError>;

    /// Decodes a photo, upright. If `at_least` is given, the result may be
    /// smaller than the photo to save time and memory, but not smaller than
    /// this width and height, unless the photo itself is.
    fn decode(&self, jpeg: &[u8], at_least: Option<(u32, u32)>) -> Result<Picture, ImageError>;

    /// Scales a part of a picture smoothly to a new size.
    fn resize(
        &self,
        picture: &Picture,
        area: Area,
        size: (u32, u32),
    ) -> Result<Picture, ImageError>;

    /// Writes a picture without metadata.
    fn encode(&self, picture: &Picture) -> Result<Vec<u8>, ImageError>;
}
