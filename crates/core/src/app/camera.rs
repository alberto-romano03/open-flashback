//! The part of the engine that deals with the camera and its owner.

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flashback_ports::camera::{Bluetooth, BluetoothError, CameraWeb, Scan, ScanEvent, WifiJoiner};
use flashback_ports::clock::Clock;
use flashback_ports::library::{Roll, RollId, StoreError};
use flashback_ports::networks::{NetworkStore, SavedNetwork};
use flashback_ports::owner::{TokenError, TokenSource, TokenStore};

use super::self_timer::SelfTimerJob;
use super::{Engine, Event, Message};
use crate::discovery::{Camera, Discovery};
use crate::library::{record_download, start_waiting};
use crate::messages::{Notice, Problem, Task};
use crate::protocol::advert::COMPANY_ID;
use crate::protocol::gatt::WifiMode;
use crate::self_timer;
use crate::token::OwnerToken;
use crate::transfer::{self, Order, Record, Report, Tools, TransferError, Update};

/// What the engine needs to reach and own cameras.
#[derive(Clone)]
pub struct CameraServices {
    pub bluetooth: Arc<dyn Bluetooth>,
    pub web: Arc<dyn CameraWeb>,
    /// `None` if this device cannot join the camera's network by itself.
    pub wifi: Option<Arc<dyn WifiJoiner>>,
    pub clock: Arc<dyn Clock>,
    pub tokens: Arc<dyn TokenStore>,
    pub new_tokens: Arc<dyn TokenSource>,
    pub networks: Arc<dyn NetworkStore>,
}

/// The cameras around.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nearby {
    /// Searching; these were found so far, strongest signal first.
    Looking(Vec<Camera>),
    Unavailable(BluetoothError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferOutcome {
    Done(Report),
    Cancelled,
    Failed(Problem),
}

pub(super) enum CameraMessage {
    /// The number tells whether it belongs to the current scan.
    Scan(u32, ScanEvent),
    Transfer(Update),
    Record(Box<Record>, mpsc::Sender<Result<(), StoreError>>),
    TransferEnded(Result<Report, TransferError>),
    SelfTimer(self_timer::Update),
}

#[derive(Default)]
pub(super) struct CameraState {
    /// The frontend shows the list of cameras.
    wanted: bool,
    scan: Option<Box<dyn Scan>>,
    scan_number: u32,
    discovery: Discovery,
    pub(super) token: Option<OwnerToken>,
    transfer: Option<TransferJob>,
    pub(super) self_timer: Option<SelfTimerJob>,
    /// The one that was used last comes first.
    networks: Vec<SavedNetwork>,
}

struct TransferJob {
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    /// Known once the first photo was handled.
    roll: Option<RollId>,
    /// Saved as soon as it turns out to be right.
    network: Option<SavedNetwork>,
}

impl Engine {
    /// Reads the key with which this app owns cameras, or makes one at the
    /// first start. One that cannot be read is not replaced: the reason may
    /// pass, and a camera may still know it.
    pub(super) fn load_owner(&mut self) {
        match self.services.camera.tokens.load() {
            Ok(Some(token)) => self.camera.token = Some(OwnerToken::from_bytes(token)),
            Ok(None) => match self.make_key() {
                Ok(()) => tracing::info!("made a key for cameras"),
                Err(error) => self.report(Task::SaveKey, &error),
            },
            Err(error) => self.report(Task::ReadKey, &error),
        }
        self.show_owner();
    }

    pub(super) fn load_networks(&mut self) {
        match self.services.camera.networks.load() {
            Ok(networks) => self.camera.networks = networks,
            Err(error) => self.report(Task::ReadNetworks, &error),
        }
        self.show_networks();
    }

    fn show_networks(&self) {
        let names = self.camera.networks.iter();
        self.emit(Event::Networks(
            names.map(|network| network.name.clone()).collect(),
        ));
    }

    /// Only what was saved is kept, so that the list never promises too much.
    fn save_networks(&mut self, networks: Vec<SavedNetwork>) {
        if networks == self.camera.networks {
            return;
        }
        match self.services.camera.networks.save(&networks) {
            Ok(()) => self.camera.networks = networks,
            Err(error) => self.report(Task::SaveNetworks, &error),
        }
        self.show_networks();
    }

    fn remember_network(&mut self, network: SavedNetwork) {
        let others = self.camera.networks.iter();
        let others = others.filter(|other| other.name != network.name).cloned();
        let networks = std::iter::once(network.clone()).chain(others).collect();
        self.save_networks(networks);
    }

    pub(super) fn forget_network(&mut self, name: &str) {
        let networks = self.camera.networks.iter();
        let left = networks.filter(|network| network.name != name).cloned();
        self.save_networks(left.collect());
    }

    /// Keys are only used once they are saved. Otherwise a camera could belong
    /// to a key that is gone when the app closes.
    fn keep_key(&mut self, token: OwnerToken) -> Result<(), TokenError> {
        self.services.camera.tokens.save(token.as_bytes())?;
        self.camera.token = Some(token);
        Ok(())
    }

    fn make_key(&mut self) -> Result<(), TokenError> {
        let token = self.services.camera.new_tokens.generate()?;
        self.keep_key(OwnerToken::from_bytes(token))
    }

    fn show_owner(&self) {
        self.emit(Event::Owner(self.camera.token.clone()));
    }

    /// Replaces the key, by a new one or by one from another device.
    pub(super) fn change_key(&mut self, other: Option<OwnerToken>) {
        if self.camera.transfer.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyTransferring));
        }
        // It would give the old key to a camera without an owner.
        if self.camera.self_timer.is_some() {
            let busy = Notice::Failed(Task::SaveKey, Problem::TakingPhoto);
            return self.emit(Event::Notice(busy));
        }
        let result = match other {
            Some(token) => self.keep_key(token),
            None => self.make_key(),
        };
        match result {
            Ok(()) => {
                tracing::info!("the key for cameras was replaced");
                self.show_owner();
                self.emit(Event::Notice(Notice::KeyChanged));
            }
            Err(error) => self.report(Task::SaveKey, &error),
        }
    }

    pub(super) fn look_for_cameras(&mut self, wanted: bool) {
        self.camera.wanted = wanted;
        self.update_scan();
    }

    /// Scans only while somebody looks, and never during a transfer or a photo,
    /// which need the radio.
    pub(super) fn update_scan(&mut self) {
        let now = self.services.camera.clock.now();
        let camera = &mut self.camera;
        let firing = camera.self_timer.as_ref().is_some_and(|job| job.firing);
        if !camera.wanted || camera.transfer.is_some() || firing {
            camera.scan = None;
            return;
        }
        if camera.scan.is_some() {
            return;
        }
        camera.scan_number += 1;
        let number = camera.scan_number;
        let messages = self.messages.clone();
        let sink = Box::new(move |event| {
            let _ = messages.send(Message::Camera(CameraMessage::Scan(number, event)));
        });
        match self.services.camera.bluetooth.scan(COMPANY_ID, sink) {
            Ok(scan) => {
                camera.scan = Some(scan);
                camera.discovery.resume(now);
                self.show_cameras();
            }
            Err(error) => self.no_bluetooth(error),
        }
    }

    fn no_bluetooth(&mut self, error: BluetoothError) {
        tracing::warn!(%error, "not looking for cameras");
        self.camera.scan = None;
        self.camera.discovery = Discovery::default();
        self.emit(Event::Nearby(Nearby::Unavailable(error)));
    }

    fn show_cameras(&self) {
        self.emit(Event::Nearby(Nearby::Looking(
            self.camera.discovery.cameras(),
        )));
    }

    /// How long the engine may sleep before cameras have to be checked.
    pub(super) fn next_check(&self) -> Option<Duration> {
        self.camera.scan.as_ref()?;
        self.camera
            .discovery
            .next_check(self.services.camera.clock.now())
    }

    pub(super) fn check_cameras(&mut self) {
        let now = self.services.camera.clock.now();
        if self.camera.scan.is_some() && self.camera.discovery.forget_old(now) {
            self.show_cameras();
        }
    }

    pub(super) fn handle_camera(&mut self, message: CameraMessage) {
        match message {
            CameraMessage::Scan(number, event) => {
                // Events of a scan that ended may still arrive.
                if number != self.camera.scan_number || self.camera.scan.is_none() {
                    return;
                }
                match event {
                    ScanEvent::Seen(sighting) => {
                        let now = self.services.camera.clock.now();
                        if self.camera.discovery.see(sighting, now) {
                            self.show_cameras();
                        }
                    }
                    ScanEvent::Stopped(error) => self.no_bluetooth(error),
                }
            }
            CameraMessage::Transfer(Update::NetworkWorks) => {
                let job = self.camera.transfer.as_mut();
                if let Some(network) = job.and_then(|job| job.network.take()) {
                    self.remember_network(network);
                }
            }
            CameraMessage::Transfer(update) => self.emit(Event::Transfer(update)),
            CameraMessage::Record(record, reply) => {
                let _ = reply.send(self.record(&record));
            }
            CameraMessage::TransferEnded(result) => self.finish_transfer(result),
            CameraMessage::SelfTimer(update) => self.show_self_timer(update),
        }
    }

    pub(super) fn has_transfer(&self) -> bool {
        self.camera.transfer.is_some()
    }

    pub(super) fn is_transferring(&self, id: &RollId) -> bool {
        self.camera
            .transfer
            .as_ref()
            .is_some_and(|job| job.roll.as_ref() == Some(id))
    }

    pub(super) fn transfer_with_saved(&mut self, mut order: Order) {
        let mut networks = self.camera.networks.iter();
        let Some(network) = networks.find(|network| network.name == order.network) else {
            return self.emit(Event::TransferEnded(TransferOutcome::Failed(
                Problem::NetworkForgotten,
            )));
        };
        order.password.clone_from(&network.password);
        self.transfer(order);
    }

    pub(super) fn transfer(&mut self, order: Order) {
        if self.camera.transfer.is_some() {
            return self.emit(Event::Notice(Notice::AlreadyTransferring));
        }
        let refuse = |problem| {
            self.emit(Event::TransferEnded(TransferOutcome::Failed(problem)));
        };
        // Only for a moment: the user left the page while it was connecting.
        if self.camera.self_timer.is_some() {
            return refuse(Problem::TakingPhoto);
        }
        let Some(token) = self.camera.token.clone() else {
            return refuse(Problem::NoKey);
        };
        if let Err(mistake) = order.check() {
            return refuse(mistake);
        }
        let network = (order.mode == WifiMode::Station).then(|| SavedNetwork {
            name: order.network.clone(),
            password: order.password.clone(),
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (services, cancel) = (self.services.clone(), cancel.clone());
            let messages = self.messages.clone();
            move || {
                let send = |message| messages.send(Message::Camera(message)).is_ok();
                let tools = Tools {
                    bluetooth: &*services.camera.bluetooth,
                    web: &*services.camera.web,
                    wifi: services.camera.wifi.as_deref(),
                    store: &*services.store,
                    clock: &*services.camera.clock,
                };
                let mut record = |record| {
                    let (reply, answer) = mpsc::channel();
                    send(CameraMessage::Record(Box::new(record), reply));
                    // The engine answers until this thread has ended.
                    answer.recv().unwrap_or(Ok(()))
                };
                let mut report = |update| {
                    send(CameraMessage::Transfer(update));
                };
                // Even after a crash the engine must learn that it is over.
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    transfer::run(tools, &order, &token, &cancel, &mut record, &mut report)
                }));
                let result = result.unwrap_or(Err(TransferError::Crashed));
                send(CameraMessage::TransferEnded(result));
            }
        });
        self.camera.transfer = Some(TransferJob {
            cancel,
            thread,
            roll: None,
            network,
        });
        // The transfer waits for nothing here: connecting works while the last
        // scan ends.
        self.update_scan();
    }

    pub(super) fn cancel_transfer(&self) {
        if let Some(job) = &self.camera.transfer {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Notes one photo in `roll.json`, without losing what is there already.
    fn record(&mut self, record: &Record) -> Result<(), StoreError> {
        if let Some(job) = &mut self.camera.transfer {
            job.roll.get_or_insert_with(|| record.id.clone());
        }
        let store = &self.services.store;
        let mut roll = store
            .load(&record.id)?
            .unwrap_or_else(|| record.new_roll.clone());
        let before = roll.clone();
        record_download(&mut roll, &record.file, record.downloaded);
        // Whatever happens later in the transfer, these photos wait.
        if self.settings.film_mode && jpegs(&roll) > jpegs(&before) {
            start_waiting(&mut roll, self.services.camera.clock.unix());
        }
        if roll != before {
            store.save(&record.id, &roll)
        } else {
            Ok(())
        }
    }

    fn finish_transfer(&mut self, result: Result<Report, TransferError>) {
        let roll = self.camera.transfer.take().and_then(|job| job.roll);
        let outcome = match result {
            Ok(mut report) => {
                let roll = roll.and_then(|id| self.services.store.load(&id).ok()?);
                report.hours_left = roll.and_then(|roll| self.hours_left(&roll));
                TransferOutcome::Done(report)
            }
            Err(TransferError::Cancelled) => TransferOutcome::Cancelled,
            Err(error) => {
                tracing::error!(%error, "the transfer failed");
                TransferOutcome::Failed((&error).into())
            }
        };
        self.refresh();
        self.emit(Event::TransferEnded(outcome));
        self.update_scan();
    }

    /// Ends a transfer before the app closes. The computer must get its
    /// network back, so this waits until everything is cleaned up.
    pub(super) fn stop_camera(&mut self, inbox: &mpsc::Receiver<Message>) {
        self.camera.scan = None;
        self.cancel_transfer();
        while self.camera.transfer.is_some()
            && let Ok(message) = inbox.recv()
        {
            match message {
                Message::Camera(CameraMessage::Record(record, reply)) => {
                    let _ = reply.send(self.record(&record));
                }
                Message::Camera(CameraMessage::TransferEnded(_)) => {
                    if let Some(job) = self.camera.transfer.take()
                        && job.thread.join().is_err()
                    {
                        tracing::error!("the transfer crashed");
                    }
                }
                _ => {}
            }
        }
    }
}

fn jpegs(roll: &Roll) -> usize {
    let frames = roll.frames.iter();
    frames.filter(|frame| frame.jpg_downloaded).count()
}
