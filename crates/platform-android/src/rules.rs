//! Decisions that need no phone.

use std::path::{Path, PathBuf};

use flashback_ports::camera::LinkError;

/// The app that offers the files of the phone itself.
const FILES: &str = "com.android.externalstorage.documents";
/// Folders where an app may write without a permission, from Android 11 on.
pub(crate) const SHARED: [&str; 2] = ["Documents", "Download"];

/// The path of a folder that the user chose. `described` is who offers it and
/// its name there. `None` if it is not on the shared storage at `root`.
pub(crate) fn chosen_folder(described: &str, root: &Path) -> Option<PathBuf> {
    let (provider, name) = described.split_once('\n')?;
    if provider != FILES {
        return None;
    }
    let (volume, folder) = name.split_once(':')?;
    let base = match volume {
        "primary" => root.to_owned(),
        // What some phones call the folder Documents.
        "home" => root.join("Documents"),
        // A memory card.
        _ => return None,
    };
    // Joining an empty name would add a slash.
    Some(if folder.is_empty() {
        base
    } else {
        base.join(folder)
    })
}

/// The opposite: how the app for files calls a folder.
pub(crate) fn document_name(folder: &Path, root: &Path) -> Option<String> {
    let inside = folder.strip_prefix(root).ok()?;
    Some(format!("primary:{}", inside.to_str()?))
}

/// Whether the app may write into a folder of the shared storage.
pub(crate) fn may_write(folder: &Path, root: &Path) -> bool {
    SHARED
        .iter()
        .any(|shared| folder.starts_with(root.join(shared)))
}

/// A name that is free in `folder`: `a.png`, then `a (2).png`.
pub(crate) fn free_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut file = folder.join(name);
    let mut number = 2;
    while file.exists() {
        file = folder.join(format!("{stem} ({number}).{ending}"));
        number += 1;
    }
    file
}

/// A name from another app, without anything that leads to another folder.
pub(crate) fn plain_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let last = last.trim_start_matches('.').trim();
    if last.is_empty() {
        "filter.png".to_owned()
    } else {
        last.to_owned()
    }
}

/// What a status of Android's Bluetooth means. Codes of the camera and of
/// Android itself share one range of numbers.
pub(crate) fn check_status(status: i32) -> Result<(), LinkError> {
    /// Android's own: a failure inside, and one without a reason.
    const INTERNAL: i32 = 0x81;
    const ERROR: i32 = 0x85;
    match status {
        0 => Ok(()),
        INTERNAL | ERROR => Err(LinkError::Unreachable),
        code => Err(match u8::try_from(code) {
            Ok(code) => LinkError::Refused(code),
            Err(_) => LinkError::Other(format!("Android reports {code}")),
        }),
    }
}

/// The way Java writes the number of a service.
pub(crate) fn uuid(id: u128) -> String {
    let digits = format!("{id:032x}");
    let parts = [
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..],
    ];
    parts.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/storage/emulated/0";

    #[test]
    fn chosen_folders_become_paths() {
        let path = |described: &str| chosen_folder(described, Path::new(ROOT));
        let expected = |folder: &str| Some(Path::new(ROOT).join(folder));
        let documents = format!("{FILES}\nprimary:Documents/My photos");
        assert_eq!(path(&documents), expected("Documents/My photos"));
        assert_eq!(path(&format!("{FILES}\nhome:")), expected("Documents"));
        assert_eq!(
            path(&format!("{FILES}\nprimary:")),
            Some(PathBuf::from(ROOT))
        );
        assert_eq!(path(&format!("{FILES}\n1A2B-3C4D:Photos")), None);
        assert_eq!(path("com.example.cloud\nprimary:Documents"), None);
        assert_eq!(path(""), None);
    }

    #[test]
    fn folders_have_a_name_for_other_apps() {
        let root = Path::new(ROOT);
        let folder = root.join("Documents");
        assert_eq!(
            document_name(&folder, root).as_deref(),
            Some("primary:Documents")
        );
        assert_eq!(document_name(Path::new("/data/user/0/app"), root), None);
    }

    #[test]
    fn only_some_folders_can_be_written_to() {
        let root = Path::new(ROOT);
        assert!(may_write(&root.join("Documents/OpenFlashback"), root));
        assert!(may_write(&root.join("Download/x"), root));
        assert!(!may_write(&root.join("Downloads"), root));
        assert!(!may_write(&root.join("Music"), root));
        assert!(!may_write(root, root));
    }

    #[test]
    fn nothing_is_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        let first = free_name(folder.path(), "a.png");
        assert_eq!(first, folder.path().join("a.png"));
        std::fs::write(first, "").unwrap();
        let second = free_name(folder.path(), "a.png");
        assert_eq!(second, folder.path().join("a (2).png"));
    }

    #[test]
    fn names_of_other_apps_stay_in_the_folder() {
        assert_eq!(plain_name("Gold 200.png"), "Gold 200.png");
        assert_eq!(plain_name("../../settings.json"), "settings.json");
        assert_eq!(plain_name("a\\b.png"), "b.png");
        assert_eq!(plain_name(".."), "filter.png");
    }

    #[test]
    fn the_camera_can_refuse() {
        assert_eq!(check_status(0), Ok(()));
        // See docs/PROTOCOL.md: another owner, and a shutter that is not wound.
        assert_eq!(check_status(0x08), Err(LinkError::Refused(0x08)));
        assert_eq!(check_status(0x82), Err(LinkError::Refused(0x82)));
        assert_eq!(check_status(0x85), Err(LinkError::Unreachable));
        assert!(matches!(check_status(257), Err(LinkError::Other(_))));
    }

    #[test]
    fn numbers_of_services_look_like_in_java() {
        assert_eq!(
            uuid(0x0046_246f_52c9_f249_a682_1bd6_8f02_298c),
            "0046246f-52c9-f249-a682-1bd68f02298c"
        );
    }
}
