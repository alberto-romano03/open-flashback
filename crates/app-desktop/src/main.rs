//! OpenFlashback for the desktop. This crate only connects the parts.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "fake-camera")]
mod fake;
mod logging;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::random_tokens::RandomTokens;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::{CameraServices, Services};
use flashback_core::ports::filters::FilterStore;
use flashback_platform_windows::bluetooth::WindowsBluetooth;
use flashback_platform_windows::clock::SystemClock;
use flashback_platform_windows::folder_picker::WindowsFolderPicker;
use flashback_platform_windows::known_folders::{self, KnownFolderError};
use flashback_platform_windows::network_store::ProtectedNetworks;
use flashback_platform_windows::notifier::WindowsNotifier;
use flashback_platform_windows::recycle_bin::RecycleBin;
use flashback_platform_windows::share_sheet::WindowsShareSheet;
use flashback_platform_windows::token_store::ProtectedTokens;
use flashback_platform_windows::wifi::WindowsWifi;

/// The name and the picture of the app in notifications.
const APP_ID: &str = if cfg!(feature = "fake-camera") {
    "OpenFlashback.Tests"
} else {
    "OpenFlashback"
};
const PICTURE: &[u8] = include_bytes!("../notification.png");

/// Uses another folder for the rolls, to try things without risk.
const LIBRARY_VARIABLE: &str = "OPENFLASHBACK_LIBRARY";
/// Where to look for the user's `filters` folder, if not next to the program.
/// `cargo run` sets it, see `.cargo/config.toml`.
const APP_FOLDER_VARIABLE: &str = "OPENFLASHBACK_FOLDER";

fn main() -> ExitCode {
    let data = known_folders::local_app_data().map(|folder| folder.join("OpenFlashback"));
    let log_folder = data.as_ref().ok().map(|folder| folder.join("logs"));
    let log_error = logging::init(log_folder.as_deref()).err();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    if let Some(error) = log_error {
        tracing::warn!(%error, "no log file; logging to the console only");
    }

    let services = match data.map_err(StartError::from).and_then(services) {
        Ok(services) => services,
        Err(error) => {
            tracing::error!(%error, "the app cannot start");
            return ExitCode::FAILURE;
        }
    };
    match flashback_ui::run(&services) {
        Ok(()) => {
            tracing::info!("closed normally");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(%error, "the window could not be shown");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Folder(#[from] KnownFolderError),
    #[error("the folder of the app is unknown: {0}")]
    AppFolder(std::io::Error),
    #[error("Windows has no valid date")]
    Clock,
    #[cfg(feature = "fake-camera")]
    #[error("the simulated camera does not start: {0}")]
    Fake(std::io::Error),
}

fn services(data: PathBuf) -> Result<Services, StartError> {
    let library = match env::var_os(LIBRARY_VARIABLE) {
        Some(folder) => FsRollStore::new(PathBuf::from(folder)),
        // New photos belong to the pictures. The older rolls are where the
        // Flutter app and the first versions of this one kept them.
        None => FsRollStore::new(known_folders::pictures()?.join("OpenFlashback"))
            .with_older(known_folders::documents()?.join("rolls")),
    };
    let app = app_folder().map_err(StartError::AppFolder)?;
    Ok(Services {
        store: Arc::new(library),
        codec: Arc::new(JpegCodec),
        filters: filters(&app),
        thumbnails: Arc::new(FsThumbnailCache::new(data.join("cache"))),
        trash: Arc::new(RecycleBin),
        folders: Arc::new(WindowsFolderPicker),
        exporter: Arc::new(FsExporter),
        share_sheet: Arc::new(WindowsShareSheet::new(data.join("shared"))),
        settings: Arc::new(FsSettings::new(data.join(settings_file()))),
        notifier: Arc::new(WindowsNotifier::new(
            APP_ID,
            "OpenFlashback",
            data.join("notification.png"),
            PICTURE,
        )),
        camera: camera_services(&data)?,
    })
}

fn app_folder() -> std::io::Result<PathBuf> {
    if let Some(folder) = env::var_os(APP_FOLDER_VARIABLE) {
        return Ok(PathBuf::from(folder));
    }
    let mut path = env::current_exe()?;
    path.pop();
    Ok(path)
}

fn filters(app: &Path) -> Arc<dyn FilterStore> {
    #[cfg(feature = "fake-camera")]
    if fake::wanted() {
        return Arc::new(flashback_adapters::fake::FakeFilters);
    }
    Arc::new(FsFilters::new(app.join("filters")))
}

/// Trying things without a camera must not change the user's own choices.
fn settings_file() -> &'static str {
    if cfg!(feature = "fake-camera") {
        "settings-of-tests.json"
    } else {
        "settings.json"
    }
}

fn camera_services(data: &Path) -> Result<CameraServices, StartError> {
    let clock = Arc::new(SystemClock::new().ok_or(StartError::Clock)?);
    #[cfg(feature = "fake-camera")]
    if fake::wanted() {
        return fake::camera_services(clock).map_err(StartError::Fake);
    }
    let old_apps = known_folders::roaming_app_data()?.join("com.example");
    let imports = ["OpenFlashback", "flashback_app"]
        .map(|app| old_apps.join(app).join("flutter_secure_storage.dat"));
    Ok(CameraServices {
        bluetooth: Arc::new(WindowsBluetooth),
        web: Arc::new(HttpCamera::new()),
        wifi: Some(Arc::new(WindowsWifi)),
        clock,
        tokens: Arc::new(ProtectedTokens::new(data.join("owner.dat"), imports.into())),
        new_tokens: Arc::new(RandomTokens),
        networks: Arc::new(ProtectedNetworks::new(data.join("networks.dat"))),
    })
}
