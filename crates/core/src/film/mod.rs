//! Film looks.

mod catalog;
mod effects;
mod grade;
mod look;
mod stamp;
mod table;

pub use catalog::{Film, OwnFilm, file_name, readable_name};
pub use effects::{Finish, View, needs_photo, needs_small, small_copy, small_copy_of_jpeg};
pub use grade::grade;
pub use look::{Look, LookError, Trial, colours_of, cook, finished};
pub use stamp::{FONT_SIZE, Letters, Line, MARGIN, PHOTO, Place, Stamp, StampError};
pub use table::Table;
