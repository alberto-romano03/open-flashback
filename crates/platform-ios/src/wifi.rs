//! The network of the camera.
//!
//! Without a paid account at Apple an app may not change the Wi-Fi. So the user
//! joins the camera's network in the settings, and the app waits for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use flashback_ports::camera::{JoinedWifi, WifiError, WifiJoiner};
use objc2_foundation::NSString;
use objc2_ui_kit::UIPasteboard;

use crate::main_thread::on_main;

/// Attempts are counted instead of time, because iOS may stop the app while the
/// user is in the settings. Each takes up to a few seconds.
const ATTEMPTS: u32 = 90;
const NAP: Duration = Duration::from_secs(1);

pub struct ManualWifi {
    reached: Box<dyn Fn() -> bool + Send + Sync>,
}

impl ManualWifi {
    /// `reached` tells whether the camera answers at its own address. Something
    /// else may have the same address at home, so an open door is not enough.
    pub fn new(reached: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            reached: Box::new(reached),
        }
    }
}

/// iOS returns to the other network by itself when the camera's is gone.
struct Joined;

impl JoinedWifi for Joined {}

fn copy(text: &str) {
    let text = text.to_owned();
    on_main(move |_| {
        // SAFETY: on the main thread.
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(&text))) };
    });
}

impl WifiJoiner for ManualWifi {
    fn join(
        &self,
        _name: &str,
        password: &str,
        cancel: &AtomicBool,
    ) -> Result<Box<dyn JoinedWifi>, WifiError> {
        copy(password);
        for _ in 0..ATTEMPTS {
            if cancel.load(Ordering::Relaxed) {
                return Err(WifiError::Cancelled);
            }
            if (self.reached)() {
                return Ok(Box::new(Joined));
            }
            thread::sleep(NAP);
        }
        Err(WifiError::NotFound)
    }
}
