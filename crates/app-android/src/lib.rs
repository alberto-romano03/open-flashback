//! OpenFlashback for Android. This crate only connects the parts.
#![cfg(target_os = "android")]

#[cfg(feature = "demo")]
#[path = "../../app-desktop/src/fake.rs"]
#[allow(dead_code, reason = "the desktop app asks whether it is wanted")]
mod fake;

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::folder_bin::FolderBin;
use flashback_adapters::fonts_fs::FsFonts;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::random_tokens::RandomTokens;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::{CameraServices, Services};
use flashback_platform_android::activity::Activity;
use flashback_platform_android::bluetooth::AndroidBluetooth;
use flashback_platform_android::clock::SystemClock;
use flashback_platform_android::folders::AndroidFolders;
use flashback_platform_android::gallery::AndroidGallery;
use flashback_platform_android::keystore::KeyStore;
use flashback_platform_android::notifier::AndroidNotifier;
use flashback_platform_android::secrets::{SecretNetworks, SecretToken};
use flashback_platform_android::share_sheet::AndroidShareSheet;
use flashback_platform_android::storage;
use flashback_platform_android::wifi::AndroidWifi;
use flashback_ports::clock::Clock;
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
    #[cfg(feature = "demo")]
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

    fn set_busy(&self, busy: bool) {
        // Without it the work still goes on as long as the app can be seen.
        if let Err(error) = self.activity.set_busy(busy) {
            tracing::warn!(%error, "Android may stop the work in the background");
        }
    }

    fn free_memory(&self) {
        self.on_main_thread(Activity::free_memory);
    }

    fn open_settings(&self) {
        if let Err(error) = self.activity.open_settings() {
            tracing::warn!(%error, "the settings do not open");
        }
    }
}

/// The shared folder `Documents/OpenFlashback`, if the app may write there.
fn shared_folder(root: &Path) -> Option<PathBuf> {
    let folder = root.join("Documents").join("OpenFlashback");
    match storage::prepare(&folder) {
        Ok(()) => Some(folder),
        Err(error) => {
            tracing::warn!(%error, "photos stay in the app: Documents cannot be used");
            None
        }
    }
}

fn services(app: &AndroidApp, activity: &Arc<Activity>) -> Result<Services, StartError> {
    let demo = cfg!(feature = "demo") && activity.is_demo()?;
    let mut data = app.internal_data_path().ok_or(StartError::Storage)?;
    if demo {
        data = data.join("demo");
    }
    let clock = Arc::new(SystemClock::new().ok_or(StartError::Clock)?);
    let root = activity.shared_storage()?;
    let private = data.join("photos");
    // The simulated photos would only be in the way there.
    let shared = if demo { None } else { shared_folder(&root) };
    let photos = shared.as_ref().unwrap_or(&private);
    let deleted = photos.join("Deleted");
    let filters = shared.as_ref().map(|folder| folder.join("Filters"));
    for hidden in filters.iter().chain(shared.is_some().then_some(&deleted)) {
        if let Err(error) = storage::prepare_hidden(hidden) {
            tracing::warn!(%error, "the gallery app may show too much");
        }
    }
    let bin = FolderBin::new(deleted, clock.clone()).with_other(private.join("Deleted"));
    let bin = Arc::new(bin);
    // Phones where `Documents` was not available earlier.
    let store = FsRollStore::new(photos.clone()).with_older(private);
    let filters = filters.unwrap_or_else(|| data.join("filters"));
    let fonts = match &shared {
        Some(folder) => folder.join("Fonts"),
        None => data.join("fonts"),
    };
    let share_sheet = Arc::new(AndroidShareSheet::new(activity.clone())?);
    thread::spawn({
        let (bin, share_sheet) = (bin.clone(), share_sheet.clone());
        move || {
            if let Err(error) = bin.erase_old(SystemTime::now()) {
                tracing::warn!(%error, "old deleted rolls could not be erased");
            }
            share_sheet.tidy_up();
        }
    });
    let copies = data.join("chosen");
    Ok(Services {
        store: Arc::new(store),
        codec: Arc::new(JpegCodec),
        fonts: Arc::new(FsFonts::new(fonts)),
        filters: Arc::new(FsFilters::new(filters)),
        thumbnails: Arc::new(FsThumbnailCache::new(data.join("thumbnails"))),
        trash: bin,
        folders: Arc::new(AndroidFolders::new(activity.clone(), root, copies)),
        exporter: Arc::new(FsExporter),
        gallery: Some(Arc::new(AndroidGallery::new(activity.clone()))),
        share_sheet,
        settings: Arc::new(FsSettings::new(data.join("settings.json"))),
        notifier: Arc::new(AndroidNotifier::new(activity.clone())),
        camera: camera_services(&data, activity, clock, demo)?,
    })
}

#[cfg_attr(
    not(feature = "demo"),
    allow(
        unused_variables,
        clippy::unnecessary_wraps,
        reason = "only the simulated camera can be wanted, and fail"
    )
)]
fn camera_services(
    data: &Path,
    activity: &Arc<Activity>,
    clock: Arc<dyn Clock>,
    demo: bool,
) -> Result<CameraServices, StartError> {
    #[cfg(feature = "demo")]
    if demo {
        return fake::camera_services(clock).map_err(StartError::Fake);
    }
    let keys = Arc::new(KeyStore::new(activity.clone()));
    Ok(CameraServices {
        bluetooth: Arc::new(AndroidBluetooth::new(activity.clone())),
        web: Arc::new(HttpCamera::new()),
        wifi: Some(Arc::new(AndroidWifi::new(activity.clone()))),
        clock,
        tokens: Arc::new(SecretToken::new(data.join("owner.dat"), keys.clone())),
        new_tokens: Arc::new(RandomTokens),
        networks: Arc::new(SecretNetworks::new(data.join("networks.dat"), keys)),
    })
}
