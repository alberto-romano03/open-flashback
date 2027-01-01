//! The roll library as folders on disk:
//!
//! ```text
//! roll-2026-08-12-123456789/roll.json
//!                           Original DNG/  Original JPEG/  Developed/
//! ```
//!
//! The Flutter app and version 1.0.0 named it `123456789_20260812`, with the
//! folders `raw`, `jpg` and `dev`. Rolls that have these names keep them.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, RwLock};

use flashback_ports::library::{
    Download, FileEnds, Roll, RollFolder, RollId, RollListing, RollStore, StoreError,
    is_plain_file_name,
};

const INDEX: &str = "roll.json";
const INDEX_TEMP: &str = "roll.json.tmp";
const STAGED: &str = ".part";
/// Only there for a moment, to see whether a folder can be used.
const PROBE: &str = ".openflashback-test";

/// A roll library. New rolls go into one folder; older ones may be in others.
#[derive(Debug)]
pub struct FsRollStore {
    /// Never empty. The first one gets new rolls.
    roots: RwLock<Vec<PathBuf>>,
    /// Saves share one temporary file name per roll, so they take turns.
    saving: Mutex<()>,
}

impl FsRollStore {
    /// Uses `root`, which does not have to exist yet.
    pub fn new(root: PathBuf) -> Self {
        Self {
            roots: RwLock::new(vec![root]),
            saving: Mutex::new(()),
        }
    }

    /// Also shows the rolls in this folder, if it exists.
    #[must_use]
    pub fn with_older(self, folder: PathBuf) -> Self {
        let mut roots = self.roots();
        if !roots.contains(&folder) {
            roots.push(folder);
        }
        Self {
            roots: RwLock::new(roots),
            ..self
        }
    }

    fn roots(&self) -> Vec<PathBuf> {
        let roots = self.roots.read().unwrap_or_else(PoisonError::into_inner);
        roots.clone()
    }

    /// The rolls in one of the folders.
    fn ids(root: &Path) -> Result<Vec<RollId>, StoreError> {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(io_error(root, source)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| io_error(root, source))?;
            ids.extend(entry.file_name().to_str().and_then(RollId::new));
        }
        Ok(ids)
    }

    /// One of the folders of a roll. Older names are used where they exist, also
    /// for new files, so that a kind of photo is never in two places.
    fn photo_folder(&self, id: &RollId, folder: RollFolder) -> PathBuf {
        let dir = self.roll_dir(id);
        let (name, older) = folder_names(folder);
        let (path, older) = (dir.join(name), dir.join(older));
        if !path.is_dir() && older.is_dir() {
            older
        } else {
            path
        }
    }

    /// Where a developed photo waits until the whole roll is done.
    fn staged_path(&self, id: &RollId, name: &str) -> Result<PathBuf, StoreError> {
        let mut path = self.file_path(id, RollFolder::Dev, name)?.into_os_string();
        path.push(STAGED);
        Ok(path.into())
    }
}

impl RollStore for FsRollStore {
    fn folder(&self) -> PathBuf {
        self.roots().into_iter().next().unwrap_or_default()
    }

    fn use_folder(&self, folder: PathBuf) {
        let mut roots = self.roots.write().unwrap_or_else(PoisonError::into_inner);
        roots.retain(|root| *root != folder);
        roots.insert(0, folder);
    }

    fn check_folder(&self, folder: &Path) -> Result<(), StoreError> {
        let probe = folder.join(PROBE);
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&probe, "test"))
            .and_then(|()| fs::remove_file(&probe))
            .map_err(|source| io_error(folder, source))
    }

    fn list(&self) -> Result<RollListing, StoreError> {
        let mut listing = RollListing::default();
        let mut ids = BTreeSet::new();
        for (index, root) in self.roots().iter().enumerate() {
            match Self::ids(root) {
                Ok(found) => ids.extend(found),
                Err(error) if index == 0 => return Err(error),
                // For example on a drive that is not connected.
                Err(error) => tracing::warn!(%error, "an older photo folder cannot be read"),
            }
        }
        for id in ids {
            match self.load(&id) {
                Ok(Some(roll)) => listing.rolls.push((id, roll)),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(roll = %id, %error, "skipping an unreadable roll");
                    listing.unreadable.push((id, error));
                }
            }
        }
        Ok(listing)
    }

    fn load(&self, id: &RollId) -> Result<Option<Roll>, StoreError> {
        let path = self.roll_dir(id).join(INDEX);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            // Also covers a plain file lying between the roll folders.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(source) => return Err(StoreError::Io { path, source }),
        };
        match serde_json::from_slice(&bytes) {
            Ok(roll) => Ok(Some(roll)),
            Err(source) => Err(StoreError::Damaged { path, source }),
        }
    }

    fn save(&self, id: &RollId, roll: &Roll) -> Result<(), StoreError> {
        let dir = self.roll_dir(id);
        let path = dir.join(INDEX);
        let json = serde_json::to_vec_pretty(roll).map_err(|error| StoreError::Io {
            path: path.clone(),
            source: error.into(),
        })?;

        let _turn = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        for folder in [RollFolder::Raw, RollFolder::Jpg, RollFolder::Dev] {
            let folder = self.photo_folder(id, folder);
            fs::create_dir_all(&folder).map_err(|source| io_error(&folder, source))?;
        }
        let temp = dir.join(INDEX_TEMP);
        replace_file(&temp, &path, &json).map_err(|source| {
            // The previous roll.json is still in place.
            let _ = fs::remove_file(&temp);
            StoreError::Io { path, source }
        })
    }

    fn file_path(
        &self,
        id: &RollId,
        folder: RollFolder,
        name: &str,
    ) -> Result<PathBuf, StoreError> {
        if !is_plain_file_name(name) {
            return Err(StoreError::BadName(name.to_owned()));
        }
        Ok(self.photo_folder(id, folder).join(name))
    }

    fn roll_dir(&self, id: &RollId) -> PathBuf {
        let roots = self.roots();
        let mut folders = roots.iter().map(|root| root.join(id.as_str()));
        let first = folders.next().unwrap_or_default();
        if roots.len() == 1 || first.join(INDEX).is_file() {
            return first;
        }
        folders
            .find(|folder| folder.join(INDEX).is_file())
            .unwrap_or(first)
    }

    fn exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, StoreError> {
        fs::read(path).map_err(|source| io_error(path, source))
    }

    fn read_start(&self, path: &Path, most: u64) -> Result<Vec<u8>, StoreError> {
        let mut start = Vec::new();
        File::open(path)
            .and_then(|file| file.take(most).read_to_end(&mut start))
            .map_err(|source| io_error(path, source))?;
        Ok(start)
    }

    fn ends(&self, path: &Path) -> Result<Option<FileEnds>, StoreError> {
        let read = || -> io::Result<FileEnds> {
            let mut file = File::open(path)?;
            let length = file.metadata()?.len();
            let mut head = Vec::new();
            (&mut file).take(4).read_to_end(&mut head)?;
            file.seek(SeekFrom::Start(length.saturating_sub(4)))?;
            let mut tail = Vec::new();
            file.take(4).read_to_end(&mut tail)?;
            Ok(FileEnds { length, head, tail })
        };
        match read() {
            Ok(ends) => Ok(Some(ends)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io_error(path, source)),
        }
    }

    fn start_download(
        &self,
        id: &RollId,
        folder: RollFolder,
        name: &str,
    ) -> Result<Box<dyn Download>, StoreError> {
        let path = self.file_path(id, folder, name)?;
        let mut part = path.clone().into_os_string();
        part.push(STAGED);
        let part = PathBuf::from(part);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|source| io_error(folder, source))?;
        }
        let file = File::create(&part).map_err(|source| io_error(&part, source))?;
        Ok(Box::new(FsDownload {
            file: Some(file),
            part,
            path,
        }))
    }

    fn stage_developed(&self, id: &RollId, name: &str, jpeg: &[u8]) -> Result<(), StoreError> {
        let path = self.staged_path(id, name)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|source| io_error(folder, source))?;
        }
        fs::write(&path, jpeg).map_err(|source| io_error(&path, source))
    }

    fn commit_developed(&self, id: &RollId, names: &[String]) -> Result<(), StoreError> {
        for name in names {
            let path = self.file_path(id, RollFolder::Dev, name)?;
            fs::rename(self.staged_path(id, name)?, &path)
                .map_err(|source| io_error(&path, source))?;
        }
        Ok(())
    }

    fn discard_staged(&self, id: &RollId) -> Result<(), StoreError> {
        let folder = self.photo_folder(id, RollFolder::Dev);
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(source) => return Err(io_error(&folder, source)),
        };
        for entry in entries {
            let path = entry.map_err(|source| io_error(&folder, source))?.path();
            if path.to_str().is_some_and(|path| path.ends_with(STAGED)) {
                fs::remove_file(&path).map_err(|source| io_error(&path, source))?;
            }
        }
        Ok(())
    }

    fn remove_developed(&self, id: &RollId, name: &str) -> Result<(), StoreError> {
        let path = self.file_path(id, RollFolder::Dev, name)?;
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => Err(io_error(&path, source)),
            _ => Ok(()),
        }
    }

    fn find_developed(&self, id: &RollId, recorded: &str) -> Option<PathBuf> {
        // The path may come from another system, so both separators count.
        let name = recorded.rsplit(['/', '\\']).next()?;
        self.file_path(id, RollFolder::Dev, name)
            .ok()
            .into_iter()
            .chain([PathBuf::from(recorded)])
            .find(|path| path.is_file())
    }
}

/// The name of a folder, and the one it had before.
fn folder_names(folder: RollFolder) -> (&'static str, &'static str) {
    match folder {
        RollFolder::Raw => ("Original DNG", "raw"),
        RollFolder::Jpg => ("Original JPEG", "jpg"),
        RollFolder::Dev => ("Developed", "dev"),
    }
}

/// Writes everything to `temp` and to the disk itself, then swaps it in.
fn replace_file(temp: &Path, path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = File::create(temp)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

fn io_error(path: &Path, source: io::Error) -> StoreError {
    StoreError::Io {
        path: path.to_owned(),
        source,
    }
}

struct FsDownload {
    /// `None` once it is finished.
    file: Option<File>,
    part: PathBuf,
    path: PathBuf,
}

impl Download for FsDownload {
    fn write(&mut self, piece: &[u8]) -> Result<(), StoreError> {
        match &mut self.file {
            Some(file) => file
                .write_all(piece)
                .map_err(|source| io_error(&self.part, source)),
            None => Ok(()),
        }
    }

    fn finish(mut self: Box<Self>) -> Result<(), StoreError> {
        if let Some(file) = &self.file {
            // The camera's copy may be deleted next.
            file.sync_all()
                .map_err(|source| io_error(&self.part, source))?;
        }
        self.file = None;
        fs::rename(&self.part, &self.path).map_err(|source| io_error(&self.path, source))
    }
}

impl Drop for FsDownload {
    fn drop(&mut self) {
        // Windows cannot delete an open file.
        self.file = None;
        if let Err(error) = fs::remove_file(&self.part)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "an unfinished file could not be deleted");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout of a real file from the Flutter app, with invented values
    /// and three fields that this version does not know.
    const FLUTTER_ROLL: &str = r##"{
  "serial": "123456789",
  "createdAt": "2026-08-12T12:15:27.427952",
  "name": "Été 🌞",
  "filmTypeId": 5,
  "filmTypeName": "#flashbackgold",
  "length": 27,
  "capturedMedia": null,
  "developed": true,
  "developedFilm": "#flashbackmono",
  "frames": [
    {
      "index": 0,
      "dngName": "SN123456789_00001.dng",
      "dngSize": 15997888,
      "dngDownloaded": true,
      "jpgName": "SN123456789_00001.JPG",
      "jpgDownloaded": true,
      "developed": {
        "flashbackmono": "C:\\Users\\someone\\Documents\\rolls\\123456789_20260812\\dev\\SN123456789_00001.jpg"
      },
      "rating": 4.5
    },
    {
      "index": 1,
      "dngName": "SN123456789_00002.dng",
      "dngSize": null,
      "dngDownloaded": false,
      "jpgName": "",
      "jpgDownloaded": false,
      "developed": {}
    }
  ],
  "zebra": [],
  "album": {
    "b": 1,
    "a": null
  }
}"##;

    fn store() -> (tempfile::TempDir, FsRollStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = FsRollStore::new(dir.path().join("rolls"));
        (dir, store)
    }

    fn id(name: &str) -> RollId {
        RollId::new(name).unwrap()
    }

    fn put(store: &FsRollStore, name: &str, json: &str) -> PathBuf {
        let dir = store.folder().join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(INDEX), json).unwrap();
        dir
    }

    #[test]
    fn a_flutter_roll_is_saved_back_byte_for_byte() {
        let (_dir, store) = store();
        let dir = put(&store, "a", FLUTTER_ROLL);
        let roll = store.load(&id("a")).unwrap().unwrap();
        assert_eq!(roll.extra.len(), 2);
        assert_eq!(roll.frames[0].extra["rating"], 4.5);

        store.save(&id("a"), &roll).unwrap();
        assert_eq!(fs::read_to_string(dir.join(INDEX)).unwrap(), FLUTTER_ROLL);
        assert!(!dir.join(INDEX_TEMP).exists());
    }

    const NEW_NAMES: [&str; 3] = ["Developed", "Original DNG", "Original JPEG"];
    const OLD_NAMES: [&str; 3] = ["dev", "jpg", "raw"];

    fn folders(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap().map(Result::unwrap);
        let folders = entries.filter(|entry| entry.path().is_dir());
        let mut names: Vec<_> = folders
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn older_rolls_keep_their_folders() {
        let (_dir, store) = store();
        let roll: Roll = serde_json::from_str(FLUTTER_ROLL).unwrap();
        store.save(&id("new"), &roll).unwrap();
        assert_eq!(folders(&store.roll_dir(&id("new"))), NEW_NAMES);

        let dir = put(&store, "old", FLUTTER_ROLL);
        for name in OLD_NAMES {
            fs::create_dir(dir.join(name)).unwrap();
        }
        let old = id("old");
        fs::write(dir.join("raw").join("1.dng"), "photo").unwrap();
        store.save(&old, &roll).unwrap();
        let mut download = store
            .start_download(&old, RollFolder::Jpg, "1.jpg")
            .unwrap();
        download.write(b"photo").unwrap();
        download.finish().unwrap();
        store.stage_developed(&old, "1.jpg", b"photo").unwrap();
        store.commit_developed(&old, &["1.jpg".to_owned()]).unwrap();
        assert_eq!(folders(&dir), OLD_NAMES);
        let recorded = dir.join("dev").join("1.jpg");
        let recorded = recorded.to_str().unwrap();

        // Whoever wants the new names can rename the folders by hand.
        let files = [
            (RollFolder::Raw, "1.dng"),
            (RollFolder::Jpg, "1.jpg"),
            (RollFolder::Dev, "1.jpg"),
        ];
        for (folder, file) in files {
            let path = store.file_path(&old, folder, file).unwrap();
            assert_eq!(store.read(&path).unwrap(), b"photo");
            let (name, older) = folder_names(folder);
            fs::rename(dir.join(older), dir.join(name)).unwrap();
            let path = store.file_path(&old, folder, file).unwrap();
            assert_eq!(store.read(&path).unwrap(), b"photo");
        }
        assert!(store.find_developed(&old, recorded).is_some());
        store.save(&old, &roll).unwrap();
        assert_eq!(folders(&dir), NEW_NAMES);
    }

    #[test]
    fn a_library_that_does_not_exist_is_empty() {
        let (_dir, store) = store();
        let listing = store.list().unwrap();
        assert!(listing.rolls.is_empty() && listing.unreadable.is_empty());
        assert!(store.load(&id("a")).unwrap().is_none());
        assert!(!store.folder().exists(), "looking must not create anything");
    }

    #[test]
    fn one_damaged_roll_does_not_hide_the_others() {
        let (_dir, store) = store();
        put(&store, "good", FLUTTER_ROLL);
        put(&store, "cut off", &FLUTTER_ROLL[..200]);
        put(&store, "wrong", r#"{"serial": 5}"#);
        fs::create_dir(store.folder().join("no index")).unwrap();
        fs::write(store.folder().join("desktop.ini"), "").unwrap();

        let listing = store.list().unwrap();
        assert_eq!(listing.rolls.len(), 1);
        assert_eq!(listing.rolls[0].0, id("good"));
        let mut unreadable: Vec<_> = listing
            .unreadable
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        unreadable.sort_unstable();
        assert_eq!(unreadable, ["cut off", "wrong"]);
        assert!(matches!(
            store.load(&id("wrong")),
            Err(StoreError::Damaged { .. })
        ));
    }

    #[test]
    fn a_failed_save_keeps_the_old_file() {
        let (_dir, store) = store();
        let dir = put(&store, "a", FLUTTER_ROLL);
        let mut roll = store.load(&id("a")).unwrap().unwrap();
        // A folder in the way of the temporary file makes the write fail.
        fs::create_dir(dir.join(INDEX_TEMP)).unwrap();
        roll.name = None;
        assert!(matches!(
            store.save(&id("a"), &roll),
            Err(StoreError::Io { .. })
        ));
        assert_eq!(fs::read_to_string(dir.join(INDEX)).unwrap(), FLUTTER_ROLL);
    }

    #[test]
    fn leftovers_of_a_crash_are_ignored_and_replaced() {
        let (_dir, store) = store();
        let dir = put(&store, "a", FLUTTER_ROLL);
        fs::write(dir.join(INDEX_TEMP), "{ half").unwrap();
        let roll = store.load(&id("a")).unwrap().unwrap();
        store.save(&id("a"), &roll).unwrap();
        assert!(!dir.join(INDEX_TEMP).exists());
    }

    #[test]
    fn paths_stay_inside_the_roll() {
        let (_dir, store) = store();
        let path = store.file_path(&id("a"), RollFolder::Raw, "1.dng").unwrap();
        assert_eq!(
            path,
            store.folder().join("a").join("Original DNG").join("1.dng")
        );
        for bad in ["..", "../1.dng", r"..\1.dng", "C:1.dng", ""] {
            let result = store.file_path(&id("a"), RollFolder::Raw, bad);
            assert!(matches!(result, Err(StoreError::BadName(_))), "{bad}");
        }
    }

    #[test]
    fn downloads_appear_only_when_finished() {
        let (_dir, store) = store();
        let id = id("a");
        let path = store.file_path(&id, RollFolder::Raw, "1.dng").unwrap();
        let start = || store.start_download(&id, RollFolder::Raw, "1.dng").unwrap();
        assert_eq!(store.ends(&path).unwrap(), None);

        let mut download = start();
        download.write(b"abc").unwrap();
        drop(download);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 0);

        let mut download = start();
        download.write(b"abc").unwrap();
        download.write(b"defg").unwrap();
        assert!(!path.exists());
        download.finish().unwrap();
        let ends = store.ends(&path).unwrap().unwrap();
        assert_eq!(
            (ends.length, &*ends.head, &*ends.tail),
            (7, &b"abcd"[..], &b"defg"[..])
        );

        let mut download = start();
        download.write(b"x").unwrap();
        download.finish().unwrap();
        let ends = store.ends(&path).unwrap().unwrap();
        assert_eq!(
            (ends.length, &*ends.head, &*ends.tail),
            (1, &b"x"[..], &b"x"[..])
        );
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn staged_photos_replace_the_old_ones_only_when_committed() {
        let (_dir, store) = store();
        let id = id("a");
        let path = store.file_path(&id, RollFolder::Dev, "1.jpg").unwrap();
        store.discard_staged(&id).unwrap();

        store.stage_developed(&id, "1.jpg", b"first").unwrap();
        assert!(store.read(&path).unwrap_err().is_missing());
        store.commit_developed(&id, &["1.jpg".to_owned()]).unwrap();
        assert_eq!(store.read(&path).unwrap(), b"first");

        store.stage_developed(&id, "1.jpg", b"second").unwrap();
        store.discard_staged(&id).unwrap();
        assert!(store.commit_developed(&id, &["1.jpg".to_owned()]).is_err());
        assert_eq!(store.read(&path).unwrap(), b"first");

        store.remove_developed(&id, "1.jpg").unwrap();
        store.remove_developed(&id, "1.jpg").unwrap();
        assert!(!path.exists());
        assert!(store.remove_developed(&id, "../roll.json").is_err());
    }

    #[test]
    fn developed_photos_are_found_after_the_library_moved() {
        let (temp, store) = store();
        let own = store.file_path(&id("a"), RollFolder::Dev, "1.jpg").unwrap();
        let elsewhere = temp.path().join("1.jpg");
        fs::write(&elsewhere, "old place").unwrap();
        let recorded = elsewhere.to_str().unwrap();

        // Only the recorded file exists.
        assert_eq!(
            store.find_developed(&id("a"), recorded),
            Some(elsewhere.clone())
        );
        // The roll has its own copy.
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "new place").unwrap();
        assert_eq!(store.find_developed(&id("a"), recorded), Some(own.clone()));
        assert_eq!(
            store.find_developed(&id("a"), r"D:\gone\dev\1.jpg"),
            Some(own)
        );
        assert_eq!(store.find_developed(&id("a"), r"D:\gone\dev\2.jpg"), None);
    }

    #[test]
    fn older_folders_stay_part_of_the_library() {
        let temp = tempfile::tempdir().unwrap();
        let [first, second] = ["first", "second"].map(|name| temp.path().join(name));
        let roll: Roll = serde_json::from_str(FLUTTER_ROLL).unwrap();
        let [old, new] = ["old", "new"].map(|name| RollId::new(name).unwrap());
        FsRollStore::new(first.clone()).save(&old, &roll).unwrap();

        let store = FsRollStore::new(second.clone()).with_older(first.clone());
        let names = || {
            let rolls = store.list().unwrap().rolls;
            let names = rolls.iter().map(|(id, _)| id.to_string());
            names.collect::<Vec<_>>()
        };
        assert_eq!(names(), ["old"], "the new folder does not exist yet");
        store.save(&new, &roll).unwrap();
        store.save(&old, &roll).unwrap();
        assert_eq!(names(), ["new", "old"]);
        assert_eq!(store.roll_dir(&old), first.join("old"), "it does not move");
        assert_eq!(store.roll_dir(&new), second.join("new"));

        store.use_folder(first.clone());
        assert_eq!((store.folder(), names().len()), (first, 2));
        let another = RollId::new("another").unwrap();
        assert!(store.roll_dir(&another).starts_with(store.folder()));

        let third = temp.path().join("a").join("third");
        store.check_folder(&third).unwrap();
        assert_eq!(fs::read_dir(&third).unwrap().count(), 0);
        fs::write(temp.path().join("file"), "").unwrap();
        assert!(store.check_folder(&temp.path().join("file")).is_err());
    }
}
