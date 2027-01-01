//! Copies photos to a folder and packs them into a zip file.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use flashback_ports::sharing::{Export, Exporter, ShareError};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const BUFFER: usize = 256 * 1024;

pub struct FsExporter;

impl Exporter for FsExporter {
    fn export(
        &self,
        export: &Export,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(usize),
    ) -> Result<(), ShareError> {
        fs::create_dir_all(&export.folder).map_err(|error| failed(&export.folder, error))?;
        let mut work = Work {
            cancel,
            progress,
            done: 0,
            buffer: vec![0; BUFFER],
        };
        for source in &export.copies {
            let name = file_name(source)?;
            work.write(&export.folder.join(name), |work, target| {
                work.copy(source, target)?;
                Ok(())
            })?;
            work.finished_one();
        }
        if let Some((name, files)) = &export.archive {
            work.write(&export.folder.join(name), |work, target| {
                work.zip(files, target)
            })?;
        }
        Ok(())
    }

    fn write(&self, file: &Path, content: &[u8]) -> Result<(), ShareError> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
        }
        let mut work = Work {
            cancel: &AtomicBool::new(false),
            progress: &mut |_| {},
            done: 0,
            buffer: Vec::new(),
        };
        work.write(file, |_, target| {
            target
                .write_all(content)
                .map_err(|error| failed(file, error))
        })
    }
}

fn failed(path: &Path, error: impl std::fmt::Display) -> ShareError {
    ShareError::Failed(format!("{}: {error}", path.display()))
}

fn file_name(path: &Path) -> Result<&str, ShareError> {
    let name = path.file_name().and_then(|name| name.to_str());
    name.ok_or_else(|| failed(path, "this name cannot be used"))
}

struct Work<'a> {
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(usize),
    done: usize,
    buffer: Vec<u8>,
}

impl Work<'_> {
    fn finished_one(&mut self) {
        self.done += 1;
        (self.progress)(self.done);
    }

    /// Lets `fill` write a temporary file and renames it at the end.
    fn write(
        &mut self,
        path: &Path,
        fill: impl FnOnce(&mut Self, &mut BufWriter<File>) -> Result<(), ShareError>,
    ) -> Result<(), ShareError> {
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let file = File::create(&part).map_err(|error| failed(&part, error))?;
        let mut target = BufWriter::new(file);
        let result = fill(self, &mut target)
            .and_then(|()| target.flush().map_err(|error| failed(path, error)));
        // Windows cannot rename or delete an open file.
        drop(target);
        let result =
            result.and_then(|()| fs::rename(&part, path).map_err(|error| failed(path, error)));
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result
    }

    fn copy(&mut self, source: &Path, target: &mut impl Write) -> Result<(), ShareError> {
        let mut file = File::open(source).map_err(|error| failed(source, error))?;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(ShareError::Cancelled);
            }
            let count = match file.read(&mut self.buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(failed(source, error)),
            };
            target
                .write_all(&self.buffer[..count])
                .map_err(|error| failed(source, error))?;
        }
    }

    fn zip(&mut self, files: &[PathBuf], target: &mut BufWriter<File>) -> Result<(), ShareError> {
        // JPEGs do not get smaller, so packing them would only take time.
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zip = ZipWriter::new(target);
        for source in files {
            zip.start_file(file_name(source)?, options)
                .map_err(|error| failed(source, error))?;
            self.copy(source, &mut zip)?;
            self.finished_one();
        }
        zip.finish()
            .map_err(|error| ShareError::Failed(error.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Export) {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, content).unwrap();
            path
        };
        let big = vec![7; 3 * BUFFER + 5];
        let export = Export {
            folder: folder.path().join("new").join("Summer"),
            copies: vec![file("a.jpg", b"first"), file("b.jpg", &big)],
            archive: Some(("Summer_originals.zip".to_owned(), vec![file("c.JPG", &big)])),
        };
        (folder, export)
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn copies_and_zips() {
        let (_folder, export) = setup();
        let mut steps = Vec::new();
        FsExporter
            .export(&export, &AtomicBool::new(false), &mut |done| {
                steps.push(done)
            })
            .unwrap();
        assert_eq!(steps, [1, 2, 3]);
        assert_eq!(
            names(&export.folder),
            ["Summer_originals.zip", "a.jpg", "b.jpg"]
        );
        assert_eq!(fs::read(export.folder.join("a.jpg")).unwrap(), b"first");

        let zip = File::open(export.folder.join("Summer_originals.zip")).unwrap();
        let mut zip = zip::ZipArchive::new(zip).unwrap();
        assert_eq!(zip.len(), 1);
        let mut content = Vec::new();
        zip.by_name("c.JPG")
            .unwrap()
            .read_to_end(&mut content)
            .unwrap();
        assert_eq!(content, vec![7; 3 * BUFFER + 5]);
    }

    #[test]
    fn stopping_leaves_no_half_files() {
        let (_folder, export) = setup();
        let cancel = AtomicBool::new(false);
        let mut stop = |_| cancel.store(true, Ordering::Relaxed);
        let result = FsExporter.export(&export, &cancel, &mut stop);
        assert!(matches!(result, Err(ShareError::Cancelled)));
        assert_eq!(names(&export.folder), ["a.jpg"]);
    }

    #[test]
    fn a_missing_photo_is_an_error() {
        let (folder, mut export) = setup();
        export.copies.insert(0, folder.path().join("gone.jpg"));
        let result = FsExporter.export(&export, &AtomicBool::new(false), &mut |_| {});
        assert!(matches!(result, Err(ShareError::Failed(text)) if text.contains("gone.jpg")));
        assert!(names(&export.folder).is_empty());
    }
}
