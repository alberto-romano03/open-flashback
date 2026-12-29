//! The Slint frontend. It shows state and forwards what the user does; it
//! makes no decisions of its own.

mod album;
#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod backend;
mod camera;
mod controller;
mod darkroom;
mod editor;
mod filter_form;
mod paint;
mod portrait;
mod reveal;
mod rows;
mod scene;
mod self_timer;
mod sharing;
mod splash;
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

#[cfg(not(target_os = "android"))]
use flashback_core::app::Services;
use slint::{ComponentHandle, ModelRc, VecModel};

#[cfg(target_os = "android")]
pub use android::{AndroidApp, System, run};
pub use controller::connect;
pub use generated::*;
pub use slint::PlatformError;

/// Creates the main window without showing it.
pub fn main_window() -> Result<AppWindow, PlatformError> {
    let window = AppWindow::new()?;
    match sunburst::frames() {
        Ok(frames) => window.set_sunburst_frames(ModelRc::new(VecModel::from(frames))),
        // Decoration only: the app works without it.
        Err(error) => tracing::warn!(%error, "the sunburst could not be drawn"),
    }
    window.on_splash_stripe(splash::stripe);
    window
        .global::<Theme>()
        .set_mobile(cfg!(target_os = "android"));
    reveal::connect(&window);
    window.global::<Theme>().on_portrait(portrait::portrait);
    Ok(window)
}

/// Opens the main window and blocks until the user closes it.
#[cfg(not(target_os = "android"))]
pub fn run(services: &Services) -> Result<(), PlatformError> {
    backend::select()?;
    let window = main_window()?;
    connect(&window, services);
    window.set_splash(true);
    window.run()
}
