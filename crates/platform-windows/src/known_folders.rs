//! Standard user folders. Asking Windows, rather than reading environment
//! variables, also handles folders the user has moved (for example to OneDrive).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOLDERID_LocalAppData, FOLDERID_Pictures, FOLDERID_RoamingAppData,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

/// Windows could not say where a standard folder is.
#[derive(Debug, thiserror::Error)]
#[error("could not locate a standard folder: {0}")]
pub struct KnownFolderError(#[from] windows::core::Error);

/// The per-user folder for caches and logs (`%LOCALAPPDATA%`).
pub fn local_app_data() -> Result<PathBuf, KnownFolderError> {
    locate(&FOLDERID_LocalAppData)
}

/// The per-user folder that the Flutter app uses (`%APPDATA%`).
pub fn roaming_app_data() -> Result<PathBuf, KnownFolderError> {
    locate(&FOLDERID_RoamingAppData)
}

/// The user's Documents folder.
pub fn documents() -> Result<PathBuf, KnownFolderError> {
    locate(&FOLDERID_Documents)
}

/// The user's Pictures folder.
pub fn pictures() -> Result<PathBuf, KnownFolderError> {
    locate(&FOLDERID_Pictures)
}

#[allow(unsafe_code)]
fn locate(folder: &'static GUID) -> Result<PathBuf, KnownFolderError> {
    // SAFETY: the folder id is a valid static GUID and no access token is
    // passed. On success Windows returns a NUL-terminated string that we own;
    // it is copied before being released exactly once.
    unsafe {
        let raw = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None)?;
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.as_ptr().cast_const().cast()));
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_folders_exist() {
        for path in [local_app_data(), documents(), pictures()] {
            let path = path.unwrap();
            assert!(path.is_absolute());
            assert!(path.is_dir());
        }
    }
}
