//! The user's fonts for the date, in a folder of their own.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use flashback_ports::fonts::FontStore;
use flashback_ports::library::is_plain_file_name;

/// Fonts for all languages of Asia have about 20 MB.
const LARGEST: u64 = 48 * 1024 * 1024;
const ENDINGS: [&str; 2] = [".ttf", ".otf"];

pub struct FsFonts {
    folder: PathBuf,
}

fn is_font(name: &str) -> bool {
    let name = name.to_lowercase();
    !name.starts_with('.') && ENDINGS.iter().any(|ending| name.ends_with(ending))
}

fn read(file: &Path) -> io::Result<Vec<u8>> {
    if fs::metadata(file)?.len() > LARGEST {
        return Err(io::Error::from(ErrorKind::FileTooLarge));
    }
    fs::read(file)
}

impl FsFonts {
    /// The folder does not have to exist.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }
}

impl FontStore for FsFonts {
    fn list(&self) -> io::Result<Vec<String>> {
        let files = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            files => files?,
        };
        let mut names = Vec::new();
        for file in files {
            let name = file?.file_name();
            names.extend(
                name.to_str()
                    .filter(|name| is_font(name))
                    .map(str::to_owned),
            );
        }
        names.sort_by_cached_key(|name| name.to_lowercase());
        Ok(names)
    }

    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        // The name comes from a file that anybody can write.
        if !is_plain_file_name(name) {
            return Err(ErrorKind::InvalidInput.into());
        }
        read(&self.folder.join(name))
    }

    fn open(&self, file: &Path) -> io::Result<Vec<u8>> {
        read(file)
    }

    fn add(&self, name: &str, font: &[u8]) -> io::Result<String> {
        if !is_plain_file_name(name) {
            return Err(ErrorKind::InvalidInput.into());
        }
        // Only files with these endings are listed.
        let parts = name.rsplit_once('.').filter(|_| is_font(name));
        let (stem, ending) = parts.unwrap_or((name, "ttf"));
        fs::create_dir_all(&self.folder)?;
        let mut number = 1;
        loop {
            let name = match number {
                1 => format!("{stem}.{ending}"),
                _ => format!("{stem} {number}.{ending}"),
            };
            let target = self.folder.join(&name);
            if !target.exists() {
                let part = self.folder.join(".new");
                fs::write(&part, font)?;
                fs::rename(part, target)?;
                return Ok(name);
            }
            if read(&target)? == font {
                return Ok(name);
            }
            number += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_one_copy_of_every_font() {
        let folder = tempfile::tempdir().unwrap();
        let fonts = FsFonts::new(folder.path().join("fonts"));
        assert_eq!(fonts.list().unwrap(), [""; 0], "no folder");
        assert_eq!(fonts.add("Type.TTF", b"one").unwrap(), "Type.TTF");
        assert_eq!(fonts.add("Type.TTF", b"one").unwrap(), "Type.TTF");
        assert_eq!(fonts.add("Type.TTF", b"two").unwrap(), "Type 2.TTF");
        fs::write(folder.path().join("fonts").join("license.txt"), "").unwrap();
        assert_eq!(fonts.list().unwrap(), ["Type 2.TTF", "Type.TTF"]);
        // A phone may not tell the ending.
        assert_eq!(fonts.add("document 7", b"two").unwrap(), "document 7.ttf");
        assert_eq!(fonts.read("Type 2.TTF").unwrap(), b"two");
        assert!(fonts.read("../Type.TTF").is_err());
    }
}
