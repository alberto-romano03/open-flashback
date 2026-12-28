//! The photo files on a camera: which ones to fetch, and whether they arrived
//! intact.

use std::fmt::Write as _;

use flashback_ports::library::is_plain_file_name;

use super::http::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Raw `.dng` negative.
    Raw,
    /// Unprocessed `.jpg`, the input for developing.
    Jpg,
}

impl MediaKind {
    /// The folder on the camera, with a slash at both ends.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Raw => "/files/",
            Self::Jpg => "/files/UNPROCESSED_JPG/",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Raw => ".dng",
            Self::Jpg => ".jpg",
        }
    }
}

/// A photo file on the camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub kind: MediaKind,
    /// Exactly as the camera wrote it.
    pub name: String,
    /// In bytes, if the camera says so.
    pub size: Option<u64>,
}

impl RemoteFile {
    /// Picks the files of one kind out of a listing of [`MediaKind::folder`].
    pub fn select(kind: MediaKind, listing: Vec<Entry>) -> Vec<Self> {
        listing
            .into_iter()
            .filter(|e| !e.is_folder && e.name.to_ascii_lowercase().ends_with(kind.extension()))
            // Some firmware may list 0 for "unknown".
            .map(|e| Self {
                kind,
                name: e.name,
                size: e.size.filter(|size| *size > 0),
            })
            .collect()
    }

    /// The files of one photo have the same name without the extension.
    pub fn same_photo(&self, other: &Self) -> bool {
        let photo = |file: &Self| {
            let name = file.name.to_ascii_lowercase();
            name.strip_suffix(file.kind.extension()).map(str::to_owned)
        };
        photo(self).is_some_and(|name| Some(name) == photo(other))
    }

    /// The path for downloading or deleting this file. The name is encoded, so
    /// it can never address anything else.
    pub fn url_path(&self) -> String {
        let mut path = self.kind.folder().to_owned();
        for byte in self.name.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                path.push(char::from(byte));
            } else {
                // Writing to a String cannot fail.
                let _ = write!(path, "%{byte:02X}");
            }
        }
        path
    }

    /// Checks a finished download. Only a file that passes may be recorded as
    /// downloaded, and only then may it be deleted from the camera.
    ///
    /// `head` and `tail` are the first and last bytes, at least four each if
    /// the file has that many.
    pub fn verify(&self, length: u64, head: &[u8], tail: &[u8]) -> Result<(), BadFile> {
        if length == 0 {
            return Err(BadFile::Empty);
        }
        if let Some(expected) = self.size.filter(|size| *size != length) {
            return Err(BadFile::WrongSize {
                expected,
                actual: length,
            });
        }
        match self.kind {
            MediaKind::Raw if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") => Ok(()),
            MediaKind::Raw => Err(BadFile::NotDng),
            MediaKind::Jpg if !head.starts_with(&[0xFF, 0xD8, 0xFF]) => Err(BadFile::NotJpeg),
            // Without a size to compare, only the end marker shows that the
            // last part arrived too.
            MediaKind::Jpg if self.size.is_none() && !tail.ends_with(&[0xFF, 0xD9]) => {
                Err(BadFile::CutOff)
            }
            MediaKind::Jpg => Ok(()),
        }
    }
}

/// Why a downloaded file cannot be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadFile {
    #[error("the file is empty")]
    Empty,
    #[error("the file has {actual} bytes instead of {expected}")]
    WrongSize { expected: u64, actual: u64 },
    #[error("the file is not a DNG photo")]
    NotDng,
    #[error("the file is not a JPEG photo")]
    NotJpeg,
    #[error("the end of the photo is missing")]
    CutOff,
}

/// The name a camera file gets on disk: characters that are not allowed become
/// `_`. `None` if nothing usable is left.
pub fn local_name(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .map(|c| {
            if r#"<>:"/\|?*"#.contains(c) || u32::from(c) < 0x20 {
                '_'
            } else {
                c
            }
        })
        .collect();
    is_plain_file_name(&clean).then_some(clean)
}

/// Files with the same key belong to the same photo: the name without its
/// extension, ignoring case.
pub fn frame_key(name: &str) -> String {
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(kind: MediaKind, name: &str, size: Option<u64>) -> RemoteFile {
        RemoteFile {
            kind,
            name: name.to_owned(),
            size,
        }
    }

    #[test]
    fn selects_files_of_one_kind() {
        let entry = |name: &str, is_folder, size| Entry {
            name: name.to_owned(),
            is_folder,
            size,
        };
        let listing = vec![
            entry("A.DNG", false, Some(10)),
            entry("b.dng", false, Some(0)),
            entry("c.jpg", false, None),
            entry("folder.dng", true, None),
        ];
        assert_eq!(
            RemoteFile::select(MediaKind::Raw, listing.clone()),
            [
                file(MediaKind::Raw, "A.DNG", Some(10)),
                file(MediaKind::Raw, "b.dng", None)
            ]
        );
        assert_eq!(
            RemoteFile::select(MediaKind::Jpg, listing),
            [file(MediaKind::Jpg, "c.jpg", None)]
        );
    }

    #[test]
    fn urls() {
        let path = |kind, name| file(kind, name, None).url_path();
        assert_eq!(
            path(MediaKind::Raw, "SN1_00661.dng"),
            "/files/SN1_00661.dng"
        );
        assert_eq!(
            path(MediaKind::Jpg, "SN1.JPG"),
            "/files/UNPROCESSED_JPG/SN1.JPG"
        );
        assert_eq!(
            path(MediaKind::Raw, "../a b?.dng"),
            "/files/..%2Fa%20b%3F.dng"
        );
    }

    #[test]
    fn verifies_raw_files() {
        let raw = file(MediaKind::Raw, "a.dng", Some(100));
        assert_eq!(raw.verify(100, b"II*\0", b"...."), Ok(()));
        assert_eq!(raw.verify(100, b"MM\0*", b"...."), Ok(()));
        assert_eq!(raw.verify(0, b"", b""), Err(BadFile::Empty));
        assert_eq!(
            raw.verify(99, b"II*\0", b"...."),
            Err(BadFile::WrongSize {
                expected: 100,
                actual: 99
            })
        );
        assert_eq!(
            raw.verify(100, b"\xFF\xD8\xFF\xE0", b"...."),
            Err(BadFile::NotDng)
        );
        assert_eq!(
            file(MediaKind::Raw, "a.dng", None).verify(1, b"I", b"I"),
            Err(BadFile::NotDng)
        );
    }

    #[test]
    fn verifies_jpg_files() {
        let jpg = file(MediaKind::Jpg, "a.jpg", None);
        assert_eq!(
            jpg.verify(100, b"\xFF\xD8\xFF\xE1", b"\x01\x02\xFF\xD9"),
            Ok(())
        );
        assert_eq!(
            jpg.verify(100, b"\xFF\xD8\xFF\xE1", b"\x01\x02\x03\x04"),
            Err(BadFile::CutOff)
        );
        assert_eq!(jpg.verify(100, b"<htm", b"tml>"), Err(BadFile::NotJpeg));

        // The size already proves it is complete, so padding is harmless.
        let sized = file(MediaKind::Jpg, "a.jpg", Some(100));
        assert_eq!(sized.verify(100, b"\xFF\xD8\xFF\xE1", b"\0\0\0\0"), Ok(()));
        assert_eq!(
            sized.verify(99, b"\xFF\xD8\xFF\xE1", b"\0\0\xFF\xD9"),
            Err(BadFile::WrongSize {
                expected: 100,
                actual: 99
            })
        );
    }

    #[test]
    fn names_on_disk() {
        assert_eq!(local_name("SN1_00661.dng").unwrap(), "SN1_00661.dng");
        assert_eq!(local_name("a/b\\c:d*.dng").unwrap(), "a_b_c_d_.dng");
        assert_eq!(local_name("../x\n.jpg").unwrap(), ".._x_.jpg");
        assert_eq!(local_name(".."), None);
        assert_eq!(local_name(""), None);
    }

    #[test]
    fn a_raw_and_a_jpg_share_a_key() {
        assert_eq!(frame_key("SN1_00661.dng"), frame_key("sn1_00661.JPG"));
        assert_eq!(frame_key("a.b.dng"), "a.b");
        assert_eq!(frame_key("noextension"), "noextension");
    }

    proptest! {
        #[test]
        fn hostile_names_stay_in_their_folder(name in any::<String>()) {
            if let Some(local) = local_name(&name) {
                prop_assert!(is_plain_file_name(&local));
            }
            let path = file(MediaKind::Raw, &name, None).url_path();
            prop_assert_eq!(path.matches('/').count(), 2);
            prop_assert!(!path.contains(['?', '#', ' ']));
        }
    }
}
