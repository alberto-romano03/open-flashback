//! OpenFlashback for the iPhone. This crate only connects the parts.

#[cfg(target_os = "ios")]
mod app;
#[cfg(all(target_os = "ios", not(feature = "demo")))]
mod camera;
#[cfg(all(target_os = "ios", feature = "demo"))]
#[path = "../../app-desktop/src/fake.rs"]
#[allow(dead_code, reason = "the desktop app asks whether it is wanted")]
mod fake;
#[cfg(target_os = "ios")]
#[path = "../../app-desktop/src/logging.rs"]
mod logging;

#[cfg(target_os = "ios")]
fn main() -> std::process::ExitCode {
    app::main()
}

/// So that the workspace can be built elsewhere.
#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("This program is only for the iPhone. See docs/IOS.md.");
}
