//! The window on Android, where the system owns it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use flashback_core::app::Services;
use slint::android::android_activity::{MainEvent, PollEvent};
use slint::platform::WindowEvent;
use slint::{ComponentHandle as _, PlatformError, Timer, Weak};

pub use slint::android::AndroidApp;

use crate::{AppWindow, Camera, Theme, connect, main_window};

/// What Slint does not do itself.
pub trait System {
    /// The user leaves the app, which goes on in the background.
    fn to_background(&self);
    /// Whether the status bar and the navigation bar need dark icons.
    fn set_dark_icons(&self, status: bool, navigation: bool);
    /// Whether the app has work that must go on in the background.
    fn set_busy(&self, busy: bool);
    /// Gives back what was only kept in case it is drawn again.
    fn free_memory(&self);
    /// Shows what the user allowed this app to do.
    fn open_settings(&self);
}

/// Shows the app until Android takes its window away for good. Every start gets
/// a thread of its own from Android, and Slint keeps its state per thread, so
/// this works several times in one process.
pub fn run(
    app: AndroidApp,
    services: &Services,
    system: Rc<dyn System>,
) -> Result<(), PlatformError> {
    let shown: Rc<RefCell<Weak<AppWindow>>> = Rc::default();
    slint::android::init_with_event_listener(app, {
        let shown = shown.clone();
        move |event| {
            let PollEvent::Main(event) = event else {
                return;
            };
            let Some(window) = shown.borrow().upgrade() else {
                return;
            };
            match event {
                MainEvent::Start => window.set_away(false),
                MainEvent::Stop => window.set_away(true),
                MainEvent::InitWindow { .. } => measure_again(&window),
                _ => {}
            }
        }
    })
    .map_err(|error| PlatformError::Other(error.to_string()))?;
    let window = main_window()?;
    shown.replace(window.as_weak());
    connect(&window, services);
    window.on_left({
        let system = system.clone();
        move || system.to_background()
    });
    window.on_busy_changed({
        let (window, system) = (window.as_weak(), system.clone());
        move || {
            if let Some(window) = window.upgrade() {
                system.set_busy(window.get_busy());
            }
        }
    });
    window.on_photos_closed({
        let system = system.clone();
        move || system.free_memory()
    });
    window.global::<Camera>().on_open_settings({
        let system = system.clone();
        move || system.open_settings()
    });
    window.on_bars_changed({
        let window = window.as_weak();
        move || {
            let (window, system) = (window.clone(), system.clone());
            // Slint chooses the icons too, by the background of the pages, but
            // the title bar has another. It must be done before.
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(window) = window.upgrade() {
                    let theme = window.global::<Theme>();
                    system.set_dark_icons(is_dark(theme.get_on_bar()), !window.get_dark_below());
                }
            });
        }
    });
    window.invoke_bars_changed();
    window.set_splash(true);
    window.run()
}

/// Slint 1.19 forgets its measured texts whenever the app leaves the screen, and
/// a text that changes later keeps its old size. Only a new scale makes it
/// measure all of them.
fn measure_again(window: &AppWindow) {
    let window = window.window();
    let scale = window.scale_factor();
    for scale_factor in [scale * 1.001, scale] {
        let event = WindowEvent::ScaleFactorChanged { scale_factor };
        if let Err(error) = window.dispatch_event_with_result(event) {
            tracing::warn!(%error, "texts may have a wrong size");
        }
    }
}

fn is_dark(color: slint::Color) -> bool {
    let parts = [color.red(), color.green(), color.blue()];
    parts.into_iter().map(u32::from).sum::<u32>() < 3 * 128
}
