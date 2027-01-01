//! The roll library: what is stored, and how to reach it.
//!
//! The JSON layout is the Flutter app's `roll.json`. Fields that this version
//! does not know are kept in `extra` and written back.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::datetime::LocalDateTime;
use crate::edits::Edits;

/// A downloaded roll of film.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Roll {
    /// Serial number of the camera.
    pub serial: String,
    pub created_at: LocalDateTime,
    /// Chosen by the user; the serial is shown when there is none.
    pub name: Option<String>,
    pub film_type_id: Option<i64>,
    /// For example `#flashbackgold`.
    pub film_type_name: Option<String>,
    /// Number of shots on a full roll.
    pub length: Option<i64>,
    /// Number of photos the camera reported.
    pub captured_media: Option<i64>,
    /// Undeveloped rolls are in the Lab, developed ones in the Gallery.
    #[serde(default, deserialize_with = "null_as_default")]
    pub developed: bool,
    /// Film used the last time the roll was developed.
    pub developed_film: Option<String>,
    /// What that film was called, if its filter was the user's own. The filter
    /// may be gone later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developed_film_label: Option<String>,
    /// Whether the setting for the date was on at that time. The Flutter app
    /// does not know this and ignores it.
    #[serde(
        default,
        deserialize_with = "yes_or_no",
        skip_serializing_if = "Option::is_none"
    )]
    pub developed_date_stamp: Option<bool>,
    /// Since when a roll of the film mode can be developed, in seconds since
    /// 1970. The Flutter app does not know this and ignores it.
    #[serde(
        default,
        deserialize_with = "number_or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub ready_at: Option<u64>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub frames: Vec<Frame>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One photo: its raw file, its camera JPG and its developed versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub index: i64,
    /// Name on the camera; empty if the camera had no raw file.
    pub dng_name: String,
    pub dng_size: Option<i64>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub dng_downloaded: bool,
    /// Name on the camera; empty if the camera had no JPG.
    pub jpg_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub jpg_downloaded: bool,
    /// Film key to the full path of the developed photo.
    #[serde(default, deserialize_with = "null_as_default")]
    pub developed: IndexMap<String, String>,
    /// What the user changed about this photo. The Flutter app does not know
    /// this and ignores it.
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "Edits::is_empty"
    )]
    pub edits: Edits,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The Flutter app reads a missing or `null` value as the default.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

/// Something else than a time must not make the roll unreadable.
fn number_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_u64())
}

fn yes_or_no<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_bool())
}

/// Folder name of a roll, which identifies it. Always a single, safe path
/// component.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RollId(String);

impl RollId {
    /// `None` if the name could point outside the library.
    pub fn new(name: &str) -> Option<Self> {
        is_plain_file_name(name).then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RollId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// True if `name` is one file or folder name on every platform, and not a path.
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.bytes().all(|b| b == b'.')
        && !name.contains(|c: char| r#"<>:"/\|?*"#.contains(c) || u32::from(c) < 0x20)
}

/// The three folders inside a roll. The store knows their names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollFolder {
    /// What the sensor saw, as `.dng`. No film look.
    Raw,
    /// JPEGs as the camera made them, the input for developing. No film look.
    Jpg,
    /// JPEGs with a film look.
    Dev,
}

/// Every roll found, and every roll folder that could not be read.
#[derive(Debug, Default)]
pub struct RollListing {
    pub rolls: Vec<(RollId, Roll)>,
    pub unreadable: Vec<(RollId, StoreError)>,
}

/// The library on disk or something went wrong with it.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("could not access {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} is damaged: {source}")]
    Damaged {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{0:?} is not a file name")]
    BadName(String),
}

impl StoreError {
    /// True if the file or folder does not exist.
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
    }
}

/// A file on its way to the library. It appears there only when it is
/// finished; dropping it earlier leaves nothing behind.
pub trait Download {
    fn write(&mut self, piece: &[u8]) -> Result<(), StoreError>;

    /// Makes sure everything is on the disk, then replaces a file with the
    /// same name.
    fn finish(self: Box<Self>) -> Result<(), StoreError>;
}

/// Enough to tell whether a file is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEnds {
    pub length: u64,
    /// The first four bytes, or fewer if the file is shorter.
    pub head: Vec<u8>,
    /// The last four bytes, or fewer if the file is shorter.
    pub tail: Vec<u8>,
}

/// Access to the roll library.
pub trait RollStore: Send + Sync {
    /// The folder that gets new rolls.
    fn folder(&self) -> PathBuf;

    /// Puts new rolls into this folder from now on. The rolls in the folders
    /// used before stay where they are, and stay part of the library.
    fn use_folder(&self, folder: PathBuf);

    /// Creates the folder if needed, and finds out whether photos can be
    /// written there.
    fn check_folder(&self, folder: &Path) -> Result<(), StoreError>;

    /// Reads all rolls, in no particular order.
    fn list(&self) -> Result<RollListing, StoreError>;

    /// `None` if there is no such roll. A damaged roll is an error, so that it
    /// is never mistaken for a missing one and overwritten.
    fn load(&self, id: &RollId) -> Result<Option<Roll>, StoreError>;

    /// Writes the roll and creates its folders. Either the old or the new
    /// version survives a crash, never a mixture.
    fn save(&self, id: &RollId, roll: &Roll) -> Result<(), StoreError>;

    /// Where a file of the roll belongs. It may not exist yet.
    fn file_path(&self, id: &RollId, folder: RollFolder, name: &str)
    -> Result<PathBuf, StoreError>;

    /// The folder that holds everything of a roll.
    fn roll_dir(&self, id: &RollId) -> PathBuf;

    /// True if there is a file at this path.
    fn exists(&self, path: &Path) -> bool;

    /// Reads a photo.
    fn read(&self, path: &Path) -> Result<Vec<u8>, StoreError>;

    /// Reads only the start of a file, at most this many bytes.
    fn read_start(&self, path: &Path, most: u64) -> Result<Vec<u8>, StoreError>;

    /// Length, first and last bytes of a file; `None` if there is no file.
    fn ends(&self, path: &Path) -> Result<Option<FileEnds>, StoreError>;

    /// Starts to store a file from the camera.
    fn start_download(
        &self,
        id: &RollId,
        folder: RollFolder,
        name: &str,
    ) -> Result<Box<dyn Download>, StoreError>;

    /// Puts a developed photo aside, without touching the current ones.
    fn stage_developed(&self, id: &RollId, name: &str, jpeg: &[u8]) -> Result<(), StoreError>;

    /// Moves staged photos into place, replacing those with the same name.
    fn commit_developed(&self, id: &RollId, names: &[String]) -> Result<(), StoreError>;

    /// Deletes everything that was staged and not committed.
    fn discard_staged(&self, id: &RollId) -> Result<(), StoreError>;

    /// Deletes a developed photo that was replaced by one with another name.
    fn remove_developed(&self, id: &RollId, name: &str) -> Result<(), StoreError>;

    /// Finds a developed photo from the path recorded in [`Frame::developed`].
    /// The roll's own folder comes first, so a library that was moved or
    /// copied uses its own files.
    fn find_developed(&self, id: &RollId, recorded: &str) -> Option<PathBuf>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roll_id_cannot_leave_the_library() {
        for bad in [
            "", ".", "..", "...", "a/b", r"a\b", "C:", "a\0", "a\n", "a?",
        ] {
            assert_eq!(RollId::new(bad), None, "{bad:?}");
        }
        for good in ["123456789_20260812", "Estate è finita", "a..b", ".hidden"] {
            assert_eq!(RollId::new(good).unwrap().as_str(), good);
        }
    }

    #[test]
    fn missing_and_null_fields_are_read_like_the_flutter_app_does() {
        let minimal = r#"{"serial":"1","createdAt":"2026-08-12T12:00:00.000",
            "developed":null,"frames":[{"index":0,"dngName":"a.dng","jpgName":"","developed":null}]}"#;
        let roll: Roll = serde_json::from_str(minimal).unwrap();
        assert!(!roll.developed);
        assert_eq!(roll.name, None);
        assert!(!roll.frames[0].dng_downloaded);
        assert!(roll.frames[0].developed.is_empty());

        let ready_at = |value: &str| {
            let text = minimal.replace(r#""serial""#, &format!(r#""readyAt":{value},"serial""#));
            let roll: Roll = serde_json::from_str(&text).unwrap();
            let saved = serde_json::to_string(&roll).unwrap();
            assert_eq!(saved.contains("readyAt"), roll.ready_at.is_some());
            roll.ready_at
        };
        assert_eq!(ready_at("1786000000"), Some(1_786_000_000));
        assert_eq!((ready_at("null"), ready_at(r#""soon""#)), (None, None));

        let no_serial = r#"{"createdAt":"2026-08-12T12:00:00.000"}"#;
        assert!(serde_json::from_str::<Roll>(no_serial).is_err());
    }
}
