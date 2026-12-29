//! OpenFlashback for Android. This crate only connects the parts.
//!
//! The camera and the filters are simulated so far.
#![cfg(target_os = "android")]

#[path = "../../app-desktop/src/fake.rs"]
#[allow(dead_code, reason = "the desktop app asks whether it is wanted")]
mod fake;

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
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
use flashback_platform_android::activity::Activity;
use flashback_platform_android::clock::SystemClock;
use flashback_platform_android::missing::Missing;
use flashback_platform_android::storage;
use flashback_ui::{AndroidApp, System};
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
    match start(app) {
        Ok(()) => tracing::info!("closed normally"),
        Err(error) => tracing::error!(%error, "the app cannot start"),
    }
}

fn start(app: AndroidApp) -> Result<(), StartError> {
    let phone = Phone::new(&app)?;
    let services = services(&app, &phone.activity)?;
    Ok(flashback_ui::run(app, &services, Rc::new(phone))?)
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
    #[error("Android does not answer: {0}")]
    Java(#[from] jni::errors::Error),
    #[error("the window could not be shown: {0}")]
    Window(#[from] flashback_ui::PlatformError),
}

struct Phone {
    app: AndroidApp,
    activity: Arc<Activity>,
}

impl Phone {
    #[allow(unsafe_code)]
    fn new(app: &AndroidApp) -> Result<Self, jni::errors::Error> {
        // SAFETY: both come from Android and stay valid while `app` exists.
        let activity = unsafe { Activity::new(app.vm_as_ptr(), app.activity_as_ptr()) }?;
        Ok(Self {
            app: app.clone(),
            activity: Arc::new(activity),
        })
    }

    /// Android allows changes of the window only on its main thread.
    fn on_main_thread(
        &self,
        work: impl FnOnce(&Activity) -> Result<(), jni::errors::Error> + Send + 'static,
    ) {
        let activity = self.activity.clone();
        self.app.run_on_java_main_thread(Box::new(move || {
            if let Err(error) = work(&activity) {
                tracing::warn!(%error, "Android refused a change of the window");
            }
        }));
    }
}

impl System for Phone {
    fn to_background(&self) {
        self.on_main_thread(Activity::to_background);
    }

    fn set_dark_icons(&self, status: bool, navigation: bool) {
        self.on_main_thread(move |activity| activity.set_dark_icons(status, navigation));
    }
}

/// The shared folder `Documents/OpenFlashback`, if the app may write there.
fn shared_folder(activity: &Activity) -> Option<PathBuf> {
    let folder = match activity.documents() {
        Ok(documents) => documents.join("OpenFlashback"),
        Err(error) => {
            tracing::warn!(%error, "Android does not say where Documents is");
            return None;
        }
    };
    match storage::prepare(&folder) {
        Ok(()) => Some(folder),
        Err(error) => {
            tracing::warn!(%error, "photos stay in the app: Documents cannot be used");
            None
        }
    }
}

fn services(app: &AndroidApp, activity: &Activity) -> Result<Services, StartError> {
    let data = app.internal_data_path().ok_or(StartError::Storage)?;
    let clock = Arc::new(SystemClock::new().ok_or(StartError::Clock)?);
    let private = data.join("photos");
    let shared = shared_folder(activity);
    let photos = shared.as_ref().unwrap_or(&private);
    let deleted = photos.join("Deleted");
    if shared.is_some()
        && let Err(error) = storage::prepare_hidden(&deleted)
    {
        tracing::warn!(%error, "the gallery app may show deleted photos");
    }
    let bin = FolderBin::new(deleted, clock.clone()).with_other(private.join("Deleted"));
    let bin = Arc::new(bin);
    // Earlier versions, and phones where `Documents` was not available.
    let store = FsRollStore::new(photos.clone()).with_older(private);
    thread::spawn({
        let bin = bin.clone();
        move || {
            if let Err(error) = bin.erase_old(SystemTime::now()) {
                tracing::warn!(%error, "old deleted rolls could not be erased");
            }
        }
    });
    Ok(Services {
        store: Arc::new(store),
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
