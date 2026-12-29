//! Finds the filters in a folder where the user puts them.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::{PoisonError, RwLock};

use flashback_ports::filters::FilterStore;

/// Real filters have less than 1 MB.
const LARGEST: u64 = 16 * 1024 * 1024;

pub struct FsFilters {
    folder: RwLock<PathBuf>,
}

impl FsFilters {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder: RwLock::new(folder),
        }
    }
}

impl FilterStore for FsFilters {
    /// `gold.png` comes before all others, then the first one in the alphabet,
    /// such as `Flashback Gold.lut.png`.
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>> {
        let entries = match fs::read_dir(self.folder()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            entries => entries?,
        };
        let exact = format!("{word}.png");
        let mut found: Vec<_> = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = name.to_lowercase();
            let ending = [".png", ".lut"].iter().any(|end| name.ends_with(end));
            if ending && name.contains(word) {
                found.push((name != exact, name, path));
            }
        }
        let Some((_, _, path)) = found.into_iter().min() else {
            return Ok(None);
        };
        if fs::metadata(&path)?.len() > LARGEST {
            return Err(io::Error::from(ErrorKind::FileTooLarge));
        }
        fs::read(path).map(Some)
    }

    fn folder(&self) -> PathBuf {
        let folder = self.folder.read().unwrap_or_else(PoisonError::into_inner);
        folder.clone()
    }

    fn use_folder(&self, folder: PathBuf) {
        *self.folder.write().unwrap_or_else(PoisonError::into_inner) = folder;
    }

    fn create_folder(&self) -> io::Result<()> {
        fs::create_dir_all(self.folder())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_by_a_word_in_their_name() {
        let folder = tempfile::tempdir().unwrap();
        let filters = FsFilters::new(folder.path().join("filters"));
        assert_eq!(filters.find("gold").unwrap(), None, "no folder");

        let put = |name: &str| fs::write(folder.path().join("filters").join(name), name).unwrap();
        filters.create_folder().unwrap();
        for name in ["README.md", "gold.txt", "Flashback Gold.lut.PNG"] {
            put(name);
        }
        let found = |word| {
            let bytes = filters.find(word).unwrap();
            bytes.map(|bytes| String::from_utf8(bytes).unwrap())
        };
        assert_eq!(found("gold").as_deref(), Some("Flashback Gold.lut.PNG"));
        assert_eq!(found("mono"), None);
        put("Mono.png.lut");
        assert_eq!(found("mono").as_deref(), Some("Mono.png.lut"));
        put("another gold.png");
        assert_eq!(found("gold").as_deref(), Some("another gold.png"));
        put("gold.png");
        assert_eq!(found("gold").as_deref(), Some("gold.png"));

        let other = folder.path().join("a").join("b");
        filters.use_folder(other.clone());
        assert_eq!(found("gold"), None);
        filters.create_folder().unwrap();
        assert!(filters.folder() == other && other.is_dir());
    }
}
