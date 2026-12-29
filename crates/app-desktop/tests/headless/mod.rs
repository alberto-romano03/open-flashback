//! The complete app in a window that is never shown.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of a test may panic"
)]
#![allow(dead_code, reason = "not every user needs every helper")]

use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use flashback_core::app::Services;
use flashback_ui::{AppWindow, connect, main_window};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{
    ComponentHandle, LogicalPosition, PhysicalSize, PlatformError, Rgba8Pixel, SharedPixelBuffer,
    SharedString,
};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

pub struct Screen(pub AppWindow);

impl Screen {
    /// Width and height without scaling.
    pub fn open(services: &Services, width: u32, height: u32, scale: f32) -> Self {
        let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(adapter))).unwrap();
        let screen = Self(main_window().unwrap());
        // The language of this computer must not matter. Fails without translations.
        let _ = slint::select_bundled_translation("");
        screen.0.show().unwrap();
        screen.send(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        screen.resize(width, height);
        screen.send(WindowEvent::WindowActiveChanged(true));
        connect(&screen.0, services);
        screen
    }

    pub fn resize(&self, width: u32, height: u32) {
        let scale = self.0.window().scale_factor();
        let pixels = |length: u32| (length as f32 * scale).round() as u32;
        self.0
            .window()
            .set_size(PhysicalSize::new(pixels(width), pixels(height)));
    }

    fn send(&self, event: WindowEvent) {
        self.0.window().dispatch_event(event);
    }

    /// Does what the event loop of a real window does.
    pub fn draw(&self) -> SharedPixelBuffer<Rgba8Pixel> {
        self.0.invoke_events_ready();
        slint::platform::update_timers_and_animations();
        self.0.window().take_snapshot().unwrap()
    }

    /// Draws until `done`, or fails after a while.
    pub fn until(&self, what: &str, mut done: impl FnMut(&AppWindow) -> bool) {
        let start = Instant::now();
        loop {
            self.draw();
            if done(&self.0) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "still waiting for: {what}. The app says: {:?}",
                self.0.global::<flashback_ui::Shell>().get_message()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Draws for a while, so that pictures and animations are done.
    pub fn settle(&self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(600) {
            self.draw();
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn press(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.send(WindowEvent::KeyReleased { text });
        self.draw();
    }

    pub fn write(&self, text: &str) {
        for letter in text.chars() {
            self.press(letter);
        }
    }

    pub fn control(&self, text: &str) {
        self.send(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        self.press(text);
        self.send(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    }

    pub fn click(&self, x: f32, y: f32) {
        self.drag((x, y), (x, y));
    }

    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        let button = PointerEventButton::Left;
        let position = LogicalPosition::new(from.0, from.1);
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        for step in 1_u8..=4 {
            let part = f32::from(step) / 4.0;
            let between = |a: f32, b: f32| a + (b - a) * part;
            let position = LogicalPosition::new(between(from.0, to.0), between(from.1, to.1));
            self.send(WindowEvent::PointerMoved { position });
            self.draw();
        }
        let position = LogicalPosition::new(to.0, to.1);
        self.send(WindowEvent::PointerReleased { position, button });
        self.draw();
    }

    pub fn scroll(&self, x: f32, y: f32, delta_y: f32) {
        let position = LogicalPosition::new(x, y);
        self.send(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        self.draw();
    }
}
