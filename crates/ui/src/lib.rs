//! The Slint frontend. It shows state and forwards what the user does; it
//! makes no decisions of its own.

mod album;
#[cfg(target_os = "android")]
mod android;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod backend;
mod camera;
mod controller;
mod editor;
mod filter_form;
#[cfg(target_os = "ios")]
mod ios;
mod paint;
mod portrait;
mod reveal;
mod rows;
mod scene;
mod self_timer;
mod sharing;
mod sunburst;
mod texts;
mod viewer;

mod generated {
    // Code produced by the Slint compiler does not follow our lint rules.
    #![allow(
        clippy::all,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo
    )]
    slint::include_modules!();
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use flashback_core::app::Services;
use slint::{ComponentHandle, ModelRc, VecModel};

#[cfg(target_os = "android")]
pub use android::{AndroidApp, System, run};
pub use controller::connect;
pub use generated::*;
#[cfg(target_os = "ios")]
pub use ios::{System, run};
pub use slint::PlatformError;

/// Creates the main window without showing it.
pub fn main_window() -> Result<AppWindow, PlatformError> {
    let window = AppWindow::new()?;
    match sunburst::frames() {
        Ok(frames) => window.set_sunburst_frames(ModelRc::new(VecModel::from(frames))),
        // Decoration only: the app works without it.
        Err(error) => tracing::warn!(%error, "the sunburst could not be drawn"),
    }
    let theme = window.global::<Theme>();
    theme.set_mobile(cfg!(any(target_os = "android", target_os = "ios")));
    theme.set_iphone(cfg!(target_os = "ios"));
    reveal::connect(&window);
    window.global::<Theme>().on_portrait(portrait::portrait);
    window.global::<Theme>().on_one75(portrait::one75);
    Ok(window)
}

/// Opens the main window and blocks until the user closes it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn run(services: &Services) -> Result<(), PlatformError> {
    backend::select()?;
    let window = main_window()?;
    connect(&window, services);
    window.set_splash(true);
    window.run()
}
