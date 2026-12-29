//! The window on Android, where the system owns it.

use std::cell::RefCell;
use std::rc::Rc;

use flashback_core::app::Services;
use slint::android::android_activity::{MainEvent, PollEvent};
use slint::{ComponentHandle as _, PlatformError, Weak};

pub use slint::android::AndroidApp;

use crate::{AppWindow, connect, main_window};

/// Shows the app until Android takes its window away for good. Every start gets
/// a thread of its own from Android, and Slint keeps its state per thread, so
/// this works several times in one process.
pub fn run(app: AndroidApp, services: &Services) -> Result<(), PlatformError> {
    let shown: Rc<RefCell<Weak<AppWindow>>> = Rc::default();
    slint::android::init_with_event_listener(app, {
        let shown = shown.clone();
        move |event| {
            let away = match event {
                PollEvent::Main(MainEvent::Start) => false,
                PollEvent::Main(MainEvent::Stop) => true,
                _ => return,
            };
            if let Some(window) = shown.borrow().upgrade() {
                window.set_away(away);
            }
        }
    })
    .map_err(|error| PlatformError::Other(error.to_string()))?;
    let window = main_window()?;
    shown.replace(window.as_weak());
    connect(&window, services);
    window.set_splash(true);
    window.run()
}
