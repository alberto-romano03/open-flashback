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

/// A new photo that shows a part of another one, with or without a margin. All
/// numbers are pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sheet {
    pub size: (u32, u32),
    /// Left and upper edge of the part in the upright photo, or in what is used instead.
    pub from: (u32, u32),
    /// Width and height of the part.
    pub part: (u32, u32),
    /// Where the part lies on the sheet.
    pub place: (u32, u32),
}

impl Sheet {
    /// The whole photo of this size, without a margin.
    pub fn whole(size: (u32, u32)) -> Self {
        Self {
            size,
            from: (0, 0),
            part: size,
            place: (0, 0),
        }
    }
}

/// Changes a group of rows: gets the number of the first one and the RGB bytes.
pub type EditRows<'a> = &'a mut dyn FnMut(usize, &mut [u8]);

/// Reads, changes and writes JPEG photos.
pub trait ImageCodec: Send + Sync {
    /// Decodes `jpeg`, puts a part of it on a sheet and encodes that.
    ///
    /// The result is upright and keeps the photo's metadata. `edit_part` gets
    /// the rows of the part and `edit_sheet` those of the whole sheet, both from top to
    /// bottom, one group after the other. The margin is black before. If
    /// `instead` is given, its pixels are used and not those of `jpeg`.
    fn compose(
        &self,
        jpeg: &[u8],
        instead: Option<&Picture>,
        sheet: &Sheet,
        edit_part: EditRows<'_>,
        edit_sheet: EditRows<'_>,
    ) -> Result<Vec<u8>, ImageError>;

    /// The same for the whole photo in its size.
    fn edit(&self, jpeg: &[u8], edit: EditRows<'_>) -> Result<Vec<u8>, ImageError> {
        let sheet = Sheet::whole(self.size(jpeg)?);
        self.compose(jpeg, None, &sheet, edit, &mut |_, _| {})
    }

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
