//! Handing photos to other apps.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use flashback_ports::sharing::{ShareError, ShareSheet};
use objc2::MainThreadOnly as _;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_ui_kit::UIActivityViewController;

use crate::main_thread::{front, on_main};

/// Nobody knows when the other app has read everything.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

pub struct IosShareSheet {
    /// For files that exist only to be shared.
    folder: PathBuf,
    last: AtomicU64,
}

fn failed(reason: &str) -> ShareError {
    ShareError::Failed(reason.to_owned())
}

impl IosShareSheet {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            last: AtomicU64::new(0),
        }
    }

    /// Deletes what was shared more than a day ago.
    pub fn tidy_up(&self) {
        let Ok(folders) = fs::read_dir(&self.folder) else {
            // Nothing was shared yet.
            return;
        };
        for folder in folders.flatten() {
            let age = folder
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map(|time| time.elapsed().unwrap_or_default());
            if age.is_ok_and(|age| age > KEEP)
                && let Err(error) = fs::remove_dir_all(folder.path())
            {
                tracing::warn!(%error, "files that were shared are still there");
            }
        }
    }

    fn new_folder(&self) -> io::Result<PathBuf> {
        self.tidy_up();
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
        let number = self.last.fetch_add(1, Ordering::Relaxed);
        let folder = self.folder.join(format!("{}-{number}", now.as_secs()));
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }
}

impl ShareSheet for IosShareSheet {
    fn folder(&self) -> Result<PathBuf, ShareError> {
        let folder = self.new_folder();
        folder.map_err(|error| ShareError::Failed(error.to_string()))
    }

    /// Other apps get photos of the library itself, but may only read them.
    fn show(&self, _title: &str, files: &[PathBuf]) -> Result<(), ShareError> {
        let files = files.to_vec();
        let shown = on_main(move |main| {
            let front = front(main).ok_or_else(|| failed("the app has no window"))?;
            let items: Vec<Retained<AnyObject>> = files
                .iter()
                .filter_map(|file| file.to_str())
                .map(|file| NSURL::fileURLWithPath(&NSString::from_str(file)).into())
                .collect();
            let items = NSArray::from_retained_slice(&items);
            // SAFETY: addresses of files are among what iOS can share.
            let sheet = unsafe {
                UIActivityViewController::initWithActivityItems_applicationActivities(
                    UIActivityViewController::alloc(main),
                    &items,
                    None,
                )
            };
            front.presentViewController_animated_completion(&sheet, true, None);
            Ok(())
        });
        shown.unwrap_or_else(|| Err(failed("iOS did not open the share sheet")))
    }
}
