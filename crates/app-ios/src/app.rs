//! ```text
//! Documents/                            what the app Files shows
//!   roll-2026-08-12-123456789/
//!   Deleted/  Exported/  Filters/  Fonts/  Logs/
//! Library/Application Support/OpenFlashback/settings.json
//! Library/Caches/OpenFlashback/         thumbnails and shared files
//! ```

use std::env;
use std::fs;
#[cfg(feature = "demo")]
use std::io;
use std::panic;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;

use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::folder_bin::FolderBin;
use flashback_adapters::fonts_fs::FsFonts;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::Services;
use flashback_platform_ios::clock::SystemClock;
use flashback_platform_ios::folders::IosFolders;
use flashback_platform_ios::gallery::IosGallery;
use flashback_platform_ios::notifier::IosNotifier;
use flashback_platform_ios::share_sheet::IosShareSheet;
use flashback_platform_ios::system::{Background, open_settings};
use flashback_ui::System;

use crate::logging;

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("iOS gives the app no folder")]
    Folder,
    #[error("the iPhone has no valid date")]
    Clock,
    #[cfg(feature = "demo")]
    #[error("the simulated camera does not start: {0}")]
    Fake(io::Error),
    #[error("the window could not be shown: {0}")]
    Window(#[from] flashback_ui::PlatformError),
}

pub fn main() -> ExitCode {
    // iOS sets it to the folder of this app.
    let home = env::var_os("HOME").map(PathBuf::from);
    let documents = home.as_ref().map(|home| home.join("Documents"));
    // There people can find it without a Mac. It has no keys, passwords or
    // names of networks.
    let logs = documents.as_ref().map(|folder| folder.join("Logs"));
    let log_error = logging::init(logs.as_deref()).err();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    if let Some(error) = log_error {
        tracing::warn!(%error, "no log file");
    }
    panic::set_hook(Box::new(|crash| tracing::error!(%crash, "crashed")));
    match start(home) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the app cannot start");
            ExitCode::FAILURE
        }
    }
}

fn start(home: Option<PathBuf>) -> Result<(), StartError> {
    let services = services(&home.ok_or(StartError::Folder)?)?;
    Ok(flashback_ui::run(&services, Rc::new(Phone::default()))?)
}

#[derive(Default)]
struct Phone {
    background: Background,
}

impl System for Phone {
    fn set_busy(&self, busy: bool) {
        self.background.set_busy(busy);
    }

    fn open_settings(&self) {
        if let Err(error) = open_settings() {
            tracing::warn!(%error, "the settings do not open");
        }
    }
}

fn services(home: &Path) -> Result<Services, StartError> {
    let photos = home.join("Documents");
    let library = home.join("Library");
    let data = library.join("Application Support").join("OpenFlashback");
    let caches = library.join("Caches").join("OpenFlashback");
    let filters = photos.join("Filters");
    // So that people find it in the app Files before they add the first one.
    if let Err(error) = fs::create_dir_all(&filters) {
        tracing::warn!(%error, "no folder for filters");
    }
    let clock = Arc::new(SystemClock::new().ok_or(StartError::Clock)?);
    let bin = Arc::new(FolderBin::new(photos.join("Deleted"), clock.clone()));
    let share_sheet = Arc::new(IosShareSheet::new(caches.join("shared")));
    thread::spawn({
        let (bin, share_sheet) = (bin.clone(), share_sheet.clone());
        move || {
            if let Err(error) = bin.erase_old(SystemTime::now()) {
                tracing::warn!(%error, "old deleted rolls could not be erased");
            }
            share_sheet.tidy_up();
        }
    });
    Ok(Services {
        store: Arc::new(FsRollStore::new(photos.clone())),
        codec: Arc::new(JpegCodec),
        fonts: Arc::new(FsFonts::new(photos.join("Fonts"))),
        filters: Arc::new(FsFilters::new(filters)),
        thumbnails: Arc::new(FsThumbnailCache::new(caches.join("thumbnails"))),
        trash: bin,
        folders: Arc::new(IosFolders::new(photos)),
        exporter: Arc::new(FsExporter),
        gallery: Some(Arc::new(IosGallery)),
        share_sheet,
        settings: Arc::new(FsSettings::new(data.join("settings.json"))),
        notifier: Arc::new(IosNotifier),
        #[cfg(feature = "demo")]
        camera: crate::fake::camera_services(clock).map_err(StartError::Fake)?,
        #[cfg(not(feature = "demo"))]
        camera: crate::camera::camera_services(clock),
    })
}
