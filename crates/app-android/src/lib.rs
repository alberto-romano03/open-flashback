//! OpenFlashback for Android. This crate only connects the parts.
//!
//! The camera is simulated so far, and everything is kept in the private
//! storage of the app.
#![cfg(target_os = "android")]

#[path = "../../app-desktop/src/fake.rs"]
#[allow(dead_code, reason = "the desktop app asks whether it is wanted")]
mod fake;

use std::io;
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;

use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::fake::FakeFilters;
use flashback_adapters::folder_bin::FolderBin;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::Services;
use flashback_platform_android::clock::SystemClock;
use flashback_platform_android::missing::Missing;
use flashback_ui::AndroidApp;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Android calls this on a new thread whenever it opens the app, also when the
/// process of the last time is still there.
// SAFETY: no other library in the app has a function of this name.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    start_log();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    let result = services(&app)
        .and_then(|services| flashback_ui::run(app, &services).map_err(StartError::from));
    match result {
        Ok(()) => tracing::info!("closed normally"),
        Err(error) => tracing::error!(%error, "the app cannot start"),
    }
}

/// What goes to the error output ends up in the log of the phone.
fn start_log() {
    let filter = Targets::new()
        .with_default(LevelFilter::WARN)
        .with_target("openflashback_android", LevelFilter::INFO)
        .with_target("flashback_", LevelFilter::INFO);
    let layer = fmt::layer()
        .with_ansi(false)
        .without_time()
        .with_writer(io::stderr);
    // Fails if it was started earlier in this process, which is fine.
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(layer)
        .try_init();
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("Android gives the app no storage")]
    Storage,
    #[error("the phone has no valid date")]
    Clock,
    #[error("the simulated camera does not start: {0}")]
    Fake(io::Error),
    #[error("the window could not be shown: {0}")]
    Window(#[from] flashback_ui::PlatformError),
}

fn services(app: &AndroidApp) -> Result<Services, StartError> {
    let data = app.internal_data_path().ok_or(StartError::Storage)?;
    let clock = Arc::new(SystemClock::new().ok_or(StartError::Clock)?);
    let photos = data.join("photos");
    let bin = Arc::new(FolderBin::new(photos.join("Deleted"), clock.clone()));
    thread::spawn({
        let bin = bin.clone();
        move || {
            if let Err(error) = bin.erase_old(SystemTime::now()) {
                tracing::warn!(%error, "old deleted rolls could not be erased");
            }
        }
    });
    Ok(Services {
        store: Arc::new(FsRollStore::new(photos)),
        codec: Arc::new(JpegCodec),
        filters: Arc::new(FakeFilters),
        thumbnails: Arc::new(FsThumbnailCache::new(data.join("thumbnails"))),
        trash: bin,
        folders: Arc::new(Missing),
        exporter: Arc::new(FsExporter),
        share_sheet: Arc::new(Missing),
        settings: Arc::new(FsSettings::new(data.join("settings.json"))),
        notifier: Arc::new(Missing),
        camera: fake::camera_services(clock).map_err(StartError::Fake)?,
    })
}
