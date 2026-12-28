//! Chooses how the window is created and drawn.

use slint::{BackendSelector, PlatformError};

/// Must run before the first window is created.
pub(crate) fn select() -> Result<(), PlatformError> {
    let selector = BackendSelector::new();

    // Without its native title bar a window also loses its shadow and rounded
    // corners; these two settings bring them back.
    #[cfg(windows)]
    let selector = selector.with_winit_window_attributes_hook(|attributes| {
        use slint::winit_030::winit::platform::windows::{
            CornerPreference, WindowAttributesExtWindows,
        };
        attributes
            .with_undecorated_shadow(true)
            .with_corner_preference(CornerPreference::Round)
    });

    selector.select()
}
