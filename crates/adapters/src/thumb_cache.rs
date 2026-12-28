//! Thumbnails as files in a cache folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use flashback_ports::thumbnails::ThumbnailCache;

/// About 3000 thumbnails.
const LIMIT: u64 = 200 * 1024 * 1024;

/// A folder with one small JPEG per photo.
#[derive(Debug)]
pub struct FsThumbnailCache {
    folder: PathBuf,
    limit: u64,
    cleaned: Once,
    /// Makes the names of unfinished files unique.
    writes: AtomicU64,
}

impl FsThumbnailCache {
    /// Uses `folder`, which does not have to exist yet.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            limit: LIMIT,
            cleaned: Once::new(),
            writes: AtomicU64::new(0),
        }
    }

    /// The name depends on the photo's path, size and date, so a changed photo
    /// gets a new thumbnail.
    fn file_for(&self, photo: &Path) -> Option<PathBuf> {
        let details = fs::metadata(photo).ok()?;
        let changed = details
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let mut hash = Fnv::default();
        hash.add(photo.as_os_str().as_encoded_bytes());
        hash.add(&details.len().to_le_bytes());
        hash.add(&changed.to_le_bytes());
        Some(self.folder.join(format!("{:016x}.jpg", hash.0)))
    }

    /// Deletes the oldest thumbnails until a quarter of the space is free.
    fn clean(&self) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let details = entry.metadata().ok().filter(fs::Metadata::is_file)?;
                Some((details.modified().ok()?, details.len(), entry.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        if total <= self.limit {
            return;
        }
        files.sort();
        for (_, size, path) in files {
            if total <= self.limit / 4 * 3 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

impl ThumbnailCache for FsThumbnailCache {
    fn load(&self, photo: &Path) -> Option<Vec<u8>> {
        fs::read(self.file_for(photo)?).ok()
    }

    fn store(&self, photo: &Path, jpeg: &[u8]) {
        let Some(path) = self.file_for(photo) else {
            return;
        };
        // Once per run keeps the cache bounded without counting all the time.
        self.cleaned.call_once(|| self.clean());
        let number = self.writes.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .folder
            .join(format!("{}-{number}.tmp", std::process::id()));
        let result = fs::create_dir_all(&self.folder)
            .and_then(|()| fs::write(&temp, jpeg))
            .and_then(|()| fs::rename(&temp, path));
        if let Err(error) = result {
            tracing::debug!(%error, "a thumbnail was not saved");
            let _ = fs::remove_file(temp);
        }
    }
}

/// The 64-bit FNV-1a hash: the same in every version of the app.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_photo_loses_its_thumbnail() {
        let temp = tempfile::tempdir().unwrap();
        let cache = FsThumbnailCache::new(temp.path().join("cache"));
        let photo = temp.path().join("1.jpg");
        assert_eq!(cache.load(&photo), None);
        cache.store(&photo, b"of a missing photo");

        fs::write(&photo, "photo").unwrap();
        cache.store(&photo, b"small");
        assert_eq!(cache.load(&photo).unwrap(), b"small");
        fs::write(&photo, "another photo").unwrap();
        assert_eq!(cache.load(&photo), None);
        assert_eq!(fs::read_dir(temp.path().join("cache")).unwrap().count(), 1);
    }

    #[test]
    fn the_cache_stays_small() {
        let temp = tempfile::tempdir().unwrap();
        let mut cache = FsThumbnailCache::new(temp.path().to_owned());
        cache.limit = 100;
        for i in 0..20 {
            fs::write(temp.path().join(format!("{i}.jpg")), [0; 10]).unwrap();
        }
        cache.clean();
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 7);
    }
}
