//! Windows and most of an app belong to the main thread of iOS.

use std::sync::mpsc;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::NSError;
use objc2_ui_kit::{UIApplication, UIViewController, UIWindowScene};

/// Runs `work` there and waits for its answer. `None` if it crashed.
pub(crate) fn on_main<T: Send + 'static>(
    work: impl FnOnce(MainThreadMarker) -> T + Send + 'static,
) -> Option<T> {
    if let Some(main) = MainThreadMarker::new() {
        return Some(work(main));
    }
    let (sender, answer) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        if let Some(main) = MainThreadMarker::new() {
            let _ = sender.send(work(main));
        }
    });
    answer.recv().ok()
}

/// The window that is in front of all others.
pub(crate) fn front(main: MainThreadMarker) -> Option<Retained<UIViewController>> {
    let scenes = UIApplication::sharedApplication(main).connectedScenes();
    let window = scenes.iter().find_map(|scene| {
        let scene = scene.downcast::<UIWindowScene>().ok()?;
        scene.keyWindow().or_else(|| scene.windows().firstObject())
    })?;
    let mut front = window.rootViewController()?;
    while let Some(next) = front.presentedViewController() {
        front = next;
    }
    Some(front)
}

/// What an error of iOS says. `None` if there was none.
pub(crate) fn reason(error: *mut NSError) -> Option<String> {
    // SAFETY: iOS passes either null or an error that stays valid during the
    // call in which this runs.
    let error = unsafe { error.as_ref() }?;
    Some(error.localizedDescription().to_string())
}
