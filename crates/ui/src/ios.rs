//! The window on an iPhone, which the system never closes.

use std::rc::Rc;

use flashback_core::app::Services;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::ios::{StatusBarStyle, WindowExtIOS as _};
use slint::winit_030::{EventResult, WinitWindowAccessor as _};
use slint::{ComponentHandle as _, PlatformError};

use crate::{AppWindow, Camera, Theme, connect, main_window};

/// What Slint does not do itself.
pub trait System {
    /// Whether the app has work that must go on in the background.
    fn set_busy(&self, busy: bool);
    /// Shows what the user allowed this app to do.
    fn open_settings(&self);
}

/// Shows the app. iOS ends the process without returning from here.
pub fn run(services: &Services, system: Rc<dyn System>) -> Result<(), PlatformError> {
    let window = main_window()?;
    connect(&window, services);
    window.on_busy_changed({
        let (window, system) = (window.as_weak(), system.clone());
        move || {
            if let Some(window) = window.upgrade() {
                system.set_busy(window.get_busy());
            }
        }
    });
    window
        .global::<Camera>()
        .on_open_settings(move || system.open_settings());
    window.on_bars_changed({
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                match_status_bar(&window);
            }
        }
    });
    window.window().on_winit_window_event({
        let window = window.as_weak();
        move |_, event| {
            // Nobody can see the app any more, or again.
            if let (WindowEvent::Occluded(away), Some(window)) = (event, window.upgrade()) {
                window.set_away(*away);
            }
            EventResult::Propagate
        }
    });
    match_status_bar(&window);
    window.set_splash(true);
    window.run()
}

/// The clock and the battery stand on the title bar, which has its own colour.
fn match_status_bar(window: &AppWindow) {
    let window = window.as_weak();
    // iOS creates the window only after the app has started.
    let done = slint::spawn_local(async move {
        let Some(shown) = window.upgrade() else {
            return;
        };
        let style = if is_dark(shown.global::<Theme>().get_on_bar()) {
            StatusBarStyle::DarkContent
        } else {
            StatusBarStyle::LightContent
        };
        match shown.window().winit_window().await {
            Ok(window) => window.set_preferred_status_bar_style(style),
            Err(error) => tracing::warn!(%error, "the status bar keeps its colour"),
        }
    });
    if let Err(error) = done {
        tracing::warn!(%error, "the status bar keeps its colour");
    }
}

fn is_dark(color: slint::Color) -> bool {
    let parts = [color.red(), color.green(), color.blue()];
    parts.into_iter().map(u32::from).sum::<u32>() < 3 * 128
}
