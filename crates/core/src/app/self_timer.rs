//! The part of the engine that takes photos with the self-timer.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use super::camera::CameraMessage;
use super::{Engine, Event, Message};
use crate::messages::{Notice, Problem};
use crate::self_timer::{self, Order, ShotError, Update};

pub(super) struct SelfTimerJob {
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    /// It uses the radio now.
    pub(super) firing: bool,
}

impl Engine {
    pub(super) fn start_self_timer(&mut self, order: Order) {
        if self.camera.self_timer.is_some() {
            return;
        }
        if self.has_transfer() {
            return self.emit(Event::Notice(Notice::AlreadyTransferring));
        }
        let Some(token) = self.camera.token.clone() else {
            self.emit(Event::SelfTimer(Update::Failed(Problem::NoKey)));
            return self.emit(Event::SelfTimer(Update::Ended));
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let camera = self.services.camera.clone();
            let (cancel, messages) = (cancel.clone(), self.messages.clone());
            move || {
                let mut report = |update| {
                    let _ = messages.send(Message::Camera(CameraMessage::SelfTimer(update)));
                };
                // Even after a crash the engine must learn that it is over.
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    let (bluetooth, clock) = (&*camera.bluetooth, &*camera.clock);
                    self_timer::run(bluetooth, clock, &order, &token, &cancel, &mut report)
                }));
                match result {
                    Ok(Ok(()) | Err(ShotError::Cancelled)) => {}
                    Ok(Err(error)) => {
                        tracing::error!(%error, "self-timer: no photo was taken");
                        report(Update::Failed((&error).into()));
                    }
                    Err(_) => report(Update::Failed(Problem::Stopped)),
                }
                report(Update::Ended);
            }
        });
        self.camera.self_timer = Some(SelfTimerJob {
            cancel,
            thread,
            firing: false,
        });
    }

    pub(super) fn cancel_self_timer(&self) {
        if let Some(job) = &self.camera.self_timer {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn show_self_timer(&mut self, update: Update) {
        if update == Update::Ended {
            self.camera.self_timer = None;
        } else if let Some(job) = &mut self.camera.self_timer {
            job.firing = update == Update::Firing;
        }
        self.update_scan();
        self.emit(Event::SelfTimer(update));
    }

    /// Before the app closes. The camera must not stay connected.
    pub(super) fn stop_self_timer(&mut self) {
        self.cancel_self_timer();
        if let Some(job) = self.camera.self_timer.take()
            && job.thread.join().is_err()
        {
            tracing::error!("the self-timer crashed");
        }
    }
}
