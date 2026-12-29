//! A bin for systems that have none: a folder where the user finds what was
//! deleted, and from which old things disappear.
//!
//! ```text
//! Deleted/2026-08-12/roll-2026-08-01-123456789/
//! ```

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use flashback_ports::clock::Clock;
use flashback_ports::trash::{Trash, TrashError};

const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

pub struct FolderBin {
    /// Never empty.
    folders: Vec<PathBuf>,
    clock: Arc<dyn Clock>,
}

impl FolderBin {
    /// `folder` must be on the same storage as what will be deleted.
    pub fn new(folder: PathBuf, clock: Arc<dyn Clock>) -> Self {
        Self {
            folders: vec![folder],
            clock,
        }
    }

    /// Uses another folder for what is beside it, which may be on another
    /// storage.
    #[must_use]
    pub fn with_other(mut self, folder: PathBuf) -> Self {
        self.folders.push(folder);
        self
    }

    fn folder_for(&self, path: &Path) -> &Path {
        let beside = |folder: &&PathBuf| folder.parent().is_some_and(|all| path.starts_with(all));
        let folder = self.folders.iter().find(beside);
        folder.unwrap_or(&self.folders[0])
    }

    /// Erases what was deleted more than 30 days before `now`. Leaves alone
    /// what this bin did not create.
    pub fn erase_old(&self, now: SystemTime) -> io::Result<()> {
        self.folders
            .iter()
            .try_for_each(|folder| erase_old(folder, now))
    }
}

fn erase_old(folder: &Path, now: SystemTime) -> io::Result<()> {
    let days = match fs::read_dir(folder) {
        Ok(days) => days,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for day in days {
        let day = day?;
        // Unlike `metadata` of a path, this does not follow links.
        let about = day.metadata()?;
        let age = now.duration_since(about.modified()?).unwrap_or_default();
        if about.is_dir() && day.file_name().to_str().is_some_and(is_day) && age > KEPT {
            fs::remove_dir_all(day.path())?;
        }
    }
    Ok(())
}

/// True for names like `2026-08-12`.
fn is_day(name: &str) -> bool {
    name.len() == 10
        && name.bytes().enumerate().all(|(place, byte)| match place {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn failed(error: io::Error) -> TrashError {
    TrashError::Failed(error.to_string())
}

impl Trash for FolderBin {
    fn discard(&self, path: &Path) -> Result<(), TrashError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| TrashError::Failed("it has no name".to_owned()))?;
        let (year, month, day) = self.clock.local().date();
        let folder = self
            .folder_for(path)
            .join(format!("{year:04}-{month:02}-{day:02}"));
        fs::create_dir_all(&folder).map_err(failed)?;
        let mut place = folder.join(name);
        let mut number = 2;
        while place.symlink_metadata().is_ok() {
            place = folder.join(format!("{number} {name}"));
            number += 1;
        }
        fs::rename(path, place).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use flashback_ports::datetime::LocalDateTime;

    use super::*;

    struct Noon;

    impl Clock for Noon {
        fn now(&self) -> Duration {
            Duration::ZERO
        }

        fn local(&self) -> LocalDateTime {
            LocalDateTime::new((2026, 8, 12), (12, 0, 0), 0).unwrap()
        }

        fn unix(&self) -> u64 {
            0
        }

        fn sleep(&self, _: Duration) {}
    }

    #[test]
    fn keeps_what_was_deleted_for_a_while() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Deleted");
        let bin = FolderBin::new(folder.clone(), Arc::new(Noon));
        bin.erase_old(SystemTime::now()).unwrap();
        assert!(!folder.exists(), "nothing was deleted yet");

        let roll = temp.path().join("roll");
        for content in ["first", "second"] {
            fs::create_dir(&roll).unwrap();
            fs::write(roll.join("photo.jpg"), content).unwrap();
            bin.discard(&roll).unwrap();
            assert!(!roll.exists());
        }
        let read = |name: &str| {
            let photo = folder.join("2026-08-12").join(name).join("photo.jpg");
            fs::read_to_string(photo).unwrap()
        };
        assert_eq!(
            (read("roll"), read("2 roll")),
            ("first".into(), "second".into())
        );
        assert!(bin.discard(&roll).is_err(), "it is gone already");

        fs::create_dir(folder.join("Mine")).unwrap();
        fs::write(folder.join("2026-01-01"), "a file").unwrap();
        let day = Duration::from_secs(24 * 60 * 60);
        bin.erase_old(SystemTime::now() + 29 * day).unwrap();
        assert_eq!(read("roll"), "first");
        bin.erase_old(SystemTime::now() + 31 * day).unwrap();
        let mut left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["2026-01-01", "Mine"], "not made by the bin");
    }

    #[test]
    fn stays_on_the_same_storage() {
        let temp = tempfile::tempdir().unwrap();
        let [first, second] = ["first", "second"].map(|name| temp.path().join(name));
        let bin = FolderBin::new(first.join("Deleted"), Arc::new(Noon));
        let bin = bin.with_other(second.join("Deleted"));
        for storage in [&first, &second] {
            fs::create_dir_all(storage.join("roll")).unwrap();
            bin.discard(&storage.join("roll")).unwrap();
            assert!(storage.join("Deleted/2026-08-12/roll").exists());
        }
        let later = SystemTime::now() + 2 * KEPT;
        bin.erase_old(later).unwrap();
        assert!(!first.join("Deleted/2026-08-12").exists());
        assert!(!second.join("Deleted/2026-08-12").exists());
    }
}
