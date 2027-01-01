//! Work in the background, and pages of other apps.

use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use flashback_ports::sharing::ShareError;
use objc2::MainThreadMarker;
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_ui_kit::{
    UIApplication, UIApplicationOpenSettingsURLString, UIBackgroundTaskIdentifier,
    UIBackgroundTaskInvalid,
};

use crate::main_thread::on_main;

type Task = Mutex<Option<UIBackgroundTaskIdentifier>>;

/// Lets work go on for a while when the user looks at something else. iOS
/// gives about half a minute, and the work goes on once the app is back.
#[derive(Default)]
pub struct Background {
    task: Arc<Task>,
}

/// Tells iOS, at most once, that it may stop the app.
fn end(main: MainThreadMarker, task: &Task) {
    let task = task.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(task) = task {
        UIApplication::sharedApplication(main).endBackgroundTask(task);
    }
}

impl Background {
    /// Must run on the main thread, like everything about windows.
    pub fn set_busy(&self, busy: bool) {
        let task = self.task.clone();
        on_main(move |main| {
            let app = UIApplication::sharedApplication(main);
            // A dark iPhone would soon stop the app.
            app.setIdleTimerDisabled(busy);
            end(main, &task);
            if !busy {
                return;
            }
            let expired = RcBlock::new({
                let task = task.clone();
                move || {
                    tracing::info!("the time in the background is over");
                    // iOS calls this on the main thread. It would end the app
                    // if it heard nothing now.
                    if let Some(main) = MainThreadMarker::new() {
                        end(main, &task);
                    }
                }
            });
            let name = NSString::from_str("photos");
            let id = app.beginBackgroundTaskWithName_expirationHandler(Some(&name), Some(&expired));
            // SAFETY: a constant of iOS.
            if id != unsafe { UIBackgroundTaskInvalid } {
                *task.lock().unwrap_or_else(PoisonError::into_inner) = Some(id);
            }
        });
    }
}

/// Opens an address in the app that it belongs to.
pub(crate) fn open(address: String) -> Result<(), ShareError> {
    let failed = |reason: &str| ShareError::Failed(reason.to_owned());
    let opened = on_main(move |main| {
        let Some(address) = NSURL::URLWithString(&NSString::from_str(&address)) else {
            return false;
        };
        // SAFETY: no options, so none has a wrong type.
        unsafe {
            UIApplication::sharedApplication(main).openURL_options_completionHandler(
                &address,
                &NSDictionary::new(),
                None,
            );
        }
        true
    });
    if opened == Some(true) {
        Ok(())
    } else {
        Err(failed("iOS did not open it"))
    }
}

/// Shows what the user allowed this app to do.
pub fn open_settings() -> Result<(), ShareError> {
    // SAFETY: a constant of iOS.
    open(unsafe { UIApplicationOpenSettingsURLString }.to_string())
}
