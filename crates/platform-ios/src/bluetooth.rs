//! CoreBluetooth. The app never asks for pairing; if the camera wants an
//! encrypted connection, iOS does that by itself.
//!
//! Everything of CoreBluetooth is touched only on one queue. The rest of the
//! app talks to it with messages.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use flashback_ports::camera::{
    Bluetooth, BluetoothError, CameraLink, DeviceId, LinkError, Scan, ScanEvent, ScanSink, Sighting,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, Message as _, define_class, msg_send};
use objc2_core_bluetooth::{
    CBAdvertisementDataManufacturerDataKey, CBCentralManager, CBCentralManagerDelegate,
    CBCentralManagerScanOptionAllowDuplicatesKey, CBCharacteristic, CBCharacteristicWriteType,
    CBManager, CBManagerAuthorization, CBManagerState, CBPeripheral, CBPeripheralDelegate,
    CBService,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString, NSUUID,
};

use crate::rules::{link_error, manufacturer, parse_uuid, wants_encryption};

/// The user may take a while to answer the question for the permission.
const PERMISSION_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const TIMEOUT: Duration = Duration::from_secs(15);
const SHORT: Duration = Duration::from_secs(3);

/// Something of CoreBluetooth on its way to or from the queue.
struct OnQueue<T>(T);

// SAFETY: the contents are used only on the queue of `Hub`. Elsewhere they are
// just passed on or dropped, and counting references works on every thread.
unsafe impl<T> Send for OnQueue<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for OnQueue<T> {}

impl<T> OnQueue<T> {
    /// A closure that calls this takes the whole value with it, not only the
    /// inner part, which could not change threads.
    fn get(&self) -> &T {
        &self.0
    }
}

enum Event {
    Connected,
    /// There is no connection, or not any more.
    Lost(Option<LinkError>),
    Services(Result<(), LinkError>),
    Characteristics(Result<(), LinkError>),
    Written(Result<(), LinkError>),
    Read(Result<Vec<u8>, LinkError>),
}

struct Job {
    number: u64,
    company: u16,
    sink: Arc<ScanSink>,
}

struct State {
    radio: CBManagerState,
    scan: Option<Job>,
    /// iOS forgets a device that nobody holds on to.
    found: HashMap<String, OnQueue<Retained<CBPeripheral>>>,
    /// The one connection, and who waits for its news.
    link: Option<(String, Sender<Event>)>,
}

struct Hub {
    state: Mutex<State>,
    radio_changed: Condvar,
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, peripheral: &CBPeripheral, event: Event) {
        if let Some((device, sender)) = &self.lock().link
            && *device == id(peripheral)
        {
            let _ = sender.send(event);
        }
    }
}

/// A random number that iOS makes up for each device. Another iPhone has
/// another one.
fn id(peripheral: &CBPeripheral) -> String {
    // SAFETY: only reads.
    unsafe { peripheral.identifier() }.UUIDString().to_string()
}

fn error(error: &NSError) -> LinkError {
    let (domain, code) = (error.domain().to_string(), error.code());
    let text = error.localizedDescription().to_string();
    tracing::warn!(domain, code, text, "Bluetooth reports an error");
    link_error(&domain, code, &text)
}

fn result(problem: Option<&NSError>) -> Result<(), LinkError> {
    problem.map_or(Ok(()), |problem| Err(error(problem)))
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "OpenFlashbackBluetooth"]
    #[ivars = Arc<Hub>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl CBCentralManagerDelegate for Delegate {
        #[unsafe(method(centralManagerDidUpdateState:))]
        fn state_changed(&self, central: &CBCentralManager) {
            let hub = self.ivars();
            // SAFETY: only reads.
            let radio = unsafe { central.state() };
            tracing::info!(state = radio.0, "Bluetooth");
            let mut state = hub.lock();
            state.radio = radio;
            let problem = radio_problem(radio);
            let job = if problem.is_some() { state.scan.take() } else { None };
            if problem.is_some() && let Some((_, sender)) = &state.link {
                let _ = sender.send(Event::Lost(None));
            }
            drop(state);
            hub.radio_changed.notify_all();
            if let (Some(job), Some(problem)) = (job, problem) {
                (job.sink)(ScanEvent::Stopped(problem));
            }
        }

        #[unsafe(method(centralManager:didDiscoverPeripheral:advertisementData:RSSI:))]
        fn found(
            &self,
            _central: &CBCentralManager,
            peripheral: &CBPeripheral,
            advertised: &NSDictionary<NSString, AnyObject>,
            signal: &NSNumber,
        ) {
            // SAFETY: a constant of iOS.
            let key = unsafe { CBAdvertisementDataManufacturerDataKey };
            let Some(data) = advertised.objectForKey(key) else { return };
            let Ok(data) = data.downcast::<NSData>() else { return };
            let data = data.to_vec();
            let Some((company, contents)) = manufacturer(&data) else { return };
            let device = id(peripheral);
            let mut state = self.ivars().lock();
            let Some(job) = state.scan.as_ref().filter(|job| job.company == company) else {
                return;
            };
            let sink = job.sink.clone();
            state
                .found
                .entry(device.clone())
                .or_insert_with(|| OnQueue(peripheral.retain()));
            // The sink may take its time or ask for something else.
            drop(state);
            sink(ScanEvent::Seen(Sighting {
                device: DeviceId(device),
                data: contents.to_vec(),
                signal: signal.shortValue(),
            }));
        }

        #[unsafe(method(centralManager:didConnectPeripheral:))]
        fn connected(&self, _central: &CBCentralManager, peripheral: &CBPeripheral) {
            self.ivars().tell(peripheral, Event::Connected);
        }

        #[unsafe(method(centralManager:didFailToConnectPeripheral:error:))]
        fn not_connected(
            &self,
            _central: &CBCentralManager,
            peripheral: &CBPeripheral,
            problem: Option<&NSError>,
        ) {
            self.ivars().tell(peripheral, Event::Lost(problem.map(error)));
        }

        #[unsafe(method(centralManager:didDisconnectPeripheral:error:))]
        fn disconnected(
            &self,
            _central: &CBCentralManager,
            peripheral: &CBPeripheral,
            problem: Option<&NSError>,
        ) {
            tracing::info!("the camera is disconnected");
            self.ivars().tell(peripheral, Event::Lost(problem.map(error)));
        }
    }

    unsafe impl CBPeripheralDelegate for Delegate {
        #[unsafe(method(peripheral:didDiscoverServices:))]
        fn services(&self, peripheral: &CBPeripheral, problem: Option<&NSError>) {
            self.ivars().tell(peripheral, Event::Services(result(problem)));
        }

        #[unsafe(method(peripheral:didDiscoverCharacteristicsForService:error:))]
        fn characteristics(
            &self,
            peripheral: &CBPeripheral,
            _service: &CBService,
            problem: Option<&NSError>,
        ) {
            self.ivars().tell(peripheral, Event::Characteristics(result(problem)));
        }

        #[unsafe(method(peripheral:didWriteValueForCharacteristic:error:))]
        fn written(
            &self,
            peripheral: &CBPeripheral,
            _characteristic: &CBCharacteristic,
            problem: Option<&NSError>,
        ) {
            self.ivars().tell(peripheral, Event::Written(result(problem)));
        }

        #[unsafe(method(peripheral:didUpdateValueForCharacteristic:error:))]
        fn read(
            &self,
            peripheral: &CBPeripheral,
            characteristic: &CBCharacteristic,
            problem: Option<&NSError>,
        ) {
            let value = result(problem).map(|()| {
                // SAFETY: only reads.
                let value = unsafe { characteristic.value() };
                value.map(|value| value.to_vec()).unwrap_or_default()
            });
            self.ivars().tell(peripheral, Event::Read(value));
        }
    }
);

impl Delegate {
    fn new(hub: Arc<Hub>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(hub);
        // SAFETY: the usual way to start an NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// `None` if all is well, and while iOS does not know it yet or still asks the
/// user.
fn radio_problem(radio: CBManagerState) -> Option<BluetoothError> {
    match radio {
        CBManagerState::PoweredOff => Some(BluetoothError::Off),
        // SAFETY: only reads.
        CBManagerState::Unauthorized
            if unsafe { CBManager::authorization_class() }
                != CBManagerAuthorization::NotDetermined =>
        {
            Some(BluetoothError::NotAllowed)
        }
        CBManagerState::Unsupported => Some(BluetoothError::Missing),
        _ => None,
    }
}

/// iOS does not hold on to the delegate, so it is kept here.
type Parts = (Retained<CBCentralManager>, Retained<Delegate>);

struct Radio {
    hub: Arc<Hub>,
    queue: DispatchRetained<DispatchQueue>,
    parts: OnceLock<Arc<OnQueue<Parts>>>,
    scans: AtomicU64,
}

impl Radio {
    /// The first call makes iOS ask for the permission.
    fn parts(&self) -> &Arc<OnQueue<Parts>> {
        self.parts.get_or_init(|| {
            let delegate = Delegate::new(self.hub.clone());
            let protocol = ProtocolObject::from_ref(&*delegate);
            // SAFETY: the delegate lives as long as the manager, see `Parts`.
            let central = unsafe {
                CBCentralManager::initWithDelegate_queue(
                    CBCentralManager::alloc(),
                    Some(protocol),
                    Some(&self.queue),
                )
            };
            Arc::new(OnQueue((central, delegate)))
        })
    }

    fn run(&self, work: impl FnOnce(&CBCentralManager, &Delegate) + Send + 'static) {
        let parts = self.parts().clone();
        self.queue.exec_async(move || {
            let (central, delegate) = parts.get();
            work(central, delegate);
        });
    }

    /// Waits until Bluetooth is on. `false` if `stop` came first.
    fn ready(&self, stop: &AtomicBool) -> Result<bool, BluetoothError> {
        self.parts();
        let end = Instant::now() + PERMISSION_TIMEOUT;
        let mut state = self.hub.lock();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(false);
            }
            if state.radio == CBManagerState::PoweredOn {
                return Ok(true);
            }
            if let Some(problem) = radio_problem(state.radio) {
                return Err(problem);
            }
            if Instant::now() >= end {
                let reason = "iOS does not say whether Bluetooth is on";
                return Err(BluetoothError::Other(reason.to_owned()));
            }
            let nap = Duration::from_millis(200);
            let waited = self.hub.radio_changed.wait_timeout(state, nap);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

pub struct IosBluetooth(Arc<Radio>);

impl Default for IosBluetooth {
    fn default() -> Self {
        let state = State {
            radio: CBManagerState::Unknown,
            scan: None,
            found: HashMap::new(),
            link: None,
        };
        Self(Arc::new(Radio {
            hub: Arc::new(Hub {
                state: Mutex::new(state),
                radio_changed: Condvar::new(),
            }),
            queue: DispatchQueue::new("app.openflashback.bluetooth", DispatchQueueAttr::SERIAL),
            parts: OnceLock::new(),
            scans: AtomicU64::new(0),
        }))
    }
}

struct RunningScan {
    radio: Arc<Radio>,
    number: u64,
    stop: Arc<AtomicBool>,
}

impl Scan for RunningScan {}

impl Drop for RunningScan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut state = self.radio.hub.lock();
        if state
            .scan
            .as_ref()
            .is_some_and(|job| job.number == self.number)
        {
            state.scan = None;
            drop(state);
            // SAFETY: on the queue.
            self.radio.run(|central, _| unsafe { central.stopScan() });
        }
    }
}

impl Bluetooth for IosBluetooth {
    fn scan(&self, company: u16, sink: ScanSink) -> Result<Box<dyn Scan>, BluetoothError> {
        let radio = self.0.clone();
        let number = radio.scans.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let running = RunningScan {
            radio: radio.clone(),
            number,
            stop: stop.clone(),
        };
        // The question for the permission waits for the user, and the caller
        // must not.
        thread::spawn(move || {
            match radio.ready(&stop) {
                Ok(true) => {}
                Ok(false) => return,
                Err(problem) => return sink(ScanEvent::Stopped(problem)),
            }
            let mut state = radio.hub.lock();
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let sink = Arc::new(sink);
            state.scan = Some(Job {
                number,
                company,
                sink,
            });
            drop(state);
            let hub = radio.hub.clone();
            radio.run(move |central, _| {
                let current = hub.lock().scan.as_ref().map(|job| job.number);
                if current != Some(number) {
                    return;
                }
                let yes = NSNumber::new_bool(true);
                // SAFETY: a constant of iOS.
                let key = unsafe { CBCentralManagerScanOptionAllowDuplicatesKey };
                let options = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*yes]);
                // SAFETY: on the queue, and the option has the type that iOS
                // expects.
                unsafe { central.scanForPeripheralsWithServices_options(None, Some(&options)) };
            });
        });
        Ok(Box::new(running))
    }

    fn connect(&self, device: &DeviceId, service: u128) -> Result<Box<dyn CameraLink>, LinkError> {
        let ready = self.0.ready(&AtomicBool::new(false));
        ready.map_err(|problem| LinkError::Other(problem.to_string()))?;
        let link = Link::open(self.0.clone(), device, service)?;
        Ok(Box::new(link))
    }
}

struct Link {
    radio: Arc<Radio>,
    device: String,
    service: u128,
    events: Receiver<Event>,
}

/// The camera among the devices that iOS knows.
fn peripheral(
    hub: &Hub,
    central: &CBCentralManager,
    device: &str,
) -> Option<Retained<CBPeripheral>> {
    if let Some(known) = hub.lock().found.get(device) {
        return Some(known.get().clone());
    }
    let number = NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(device))?;
    let numbers = NSArray::from_retained_slice(&[number]);
    // SAFETY: on the queue.
    let known = unsafe { central.retrievePeripheralsWithIdentifiers(&numbers) }.firstObject()?;
    let kept = OnQueue(known.clone());
    hub.lock().found.insert(device.to_owned(), kept);
    Some(known)
}

/// Must run on the queue.
fn characteristic(
    camera: &CBPeripheral,
    service: u128,
    wanted: u128,
) -> Option<Retained<CBCharacteristic>> {
    let found = find_service(camera, service)?;
    // SAFETY: only reads, on the queue.
    let all = unsafe { found.characteristics() }?;
    all.iter().find(|one| {
        // SAFETY: as above.
        let number = unsafe { one.UUID().UUIDString() };
        parse_uuid(&number.to_string()) == Some(wanted)
    })
}

/// Must run on the queue.
fn find_service(camera: &CBPeripheral, service: u128) -> Option<Retained<CBService>> {
    // SAFETY: only reads, on the queue.
    let all = unsafe { camera.services() }?;
    all.iter().find(|one| {
        // SAFETY: as above.
        let number = unsafe { one.UUID().UUIDString() };
        parse_uuid(&number.to_string()) == Some(service)
    })
}

impl Link {
    fn open(radio: Arc<Radio>, device: &DeviceId, service: u128) -> Result<Self, LinkError> {
        let (sender, events) = mpsc::channel();
        let mut state = radio.hub.lock();
        if state.link.is_some() {
            let reason = "another connection is still open";
            return Err(LinkError::Other(reason.to_owned()));
        }
        state.link = Some((device.0.clone(), sender.clone()));
        drop(state);
        // Disconnects on every way out but the good one.
        let link = Self {
            radio,
            device: device.0.clone(),
            service,
            events,
        };
        let (hub, device) = (link.radio.hub.clone(), link.device.clone());
        link.radio.run(move |central, delegate| {
            let Some(camera) = peripheral(&hub, central, &device) else {
                let _ = sender.send(Event::Lost(None));
                return;
            };
            // SAFETY: on the queue, and the delegate is never dropped before
            // the manager.
            unsafe {
                camera.setDelegate(Some(ProtocolObject::from_ref(delegate)));
                central.connectPeripheral_options(&camera, None);
            }
        });
        link.wait(CONNECT_TIMEOUT, |event| match event {
            Event::Connected => Some(Ok(())),
            _ => None,
        })?;
        tracing::info!("connected to the camera");
        // All services, because asking for one alone failed on Windows.
        // SAFETY: on the queue.
        link.with_camera(|camera| unsafe { camera.discoverServices(None) });
        link.wait(TIMEOUT, |event| match event {
            Event::Services(result) => Some(result),
            _ => None,
        })?;
        let (answer, found) = mpsc::channel();
        link.with_camera(move |camera| {
            let service = find_service(camera, service);
            let _ = answer.send(service.is_some());
            if let Some(service) = service {
                // SAFETY: on the queue, with a service of this camera.
                unsafe { camera.discoverCharacteristics_forService(None, &service) };
            }
        });
        if found.recv_timeout(SHORT) != Ok(true) {
            let reason = "this device is not a Flashback camera";
            return Err(LinkError::Other(reason.to_owned()));
        }
        link.wait(TIMEOUT, |event| match event {
            Event::Characteristics(result) => Some(result),
            _ => None,
        })?;
        Ok(link)
    }

    /// Does nothing if iOS does not know the camera any more.
    fn with_camera(&self, work: impl FnOnce(&CBPeripheral) + Send + 'static) {
        let (hub, device) = (self.radio.hub.clone(), self.device.clone());
        self.radio.run(move |central, _| {
            if let Some(camera) = peripheral(&hub, central, &device) {
                work(&camera);
            }
        });
    }

    /// Waits for one kind of event. Without a connection none will come.
    fn wait<T>(
        &self,
        time: Duration,
        wanted: impl Fn(Event) -> Option<Result<T, LinkError>>,
    ) -> Result<T, LinkError> {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Lost(problem)) => return Err(problem.unwrap_or(LinkError::Unreachable)),
                Ok(event) => {
                    if let Some(result) = wanted(event) {
                        return result;
                    }
                }
                Err(_) => return Err(LinkError::Unreachable),
            }
        }
    }

    /// Throws away answers that came too late. Fails without a connection.
    fn check(&self) -> Result<(), LinkError> {
        while let Ok(event) = self.events.try_recv() {
            if let Event::Lost(problem) = event {
                return Err(problem.unwrap_or(LinkError::Unreachable));
            }
        }
        Ok(())
    }

    /// Runs `work` with a characteristic, and finds out whether it exists.
    fn order(
        &self,
        wanted: u128,
        work: impl FnOnce(&CBPeripheral, &CBCharacteristic) + Send + 'static,
    ) -> Result<(), LinkError> {
        self.check()?;
        let (answer, found) = mpsc::channel();
        let service = self.service;
        self.with_camera(move |camera| {
            let characteristic = characteristic(camera, service, wanted);
            let _ = answer.send(characteristic.is_some());
            if let Some(characteristic) = characteristic {
                work(camera, &characteristic);
            }
        });
        match found.recv_timeout(SHORT) {
            Ok(true) => Ok(()),
            Ok(false) => {
                let short = (wanted >> 96) as u16;
                Err(LinkError::Other(format!("the camera has no {short:04x}")))
            }
            Err(_) => Err(LinkError::Unreachable),
        }
    }

    fn write_once(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
        let value = value.to_vec();
        self.order(characteristic, move |camera, characteristic| {
            let value = NSData::with_bytes(&value);
            let kind = CBCharacteristicWriteType::WithResponse;
            // SAFETY: on the queue, with a characteristic of this camera.
            unsafe { camera.writeValue_forCharacteristic_type(&value, characteristic, kind) };
        })?;
        self.wait(TIMEOUT, |event| match event {
            Event::Written(result) => Some(result),
            _ => None,
        })
    }
}

impl CameraLink for Link {
    fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
        let short = (characteristic >> 96) as u16;
        let mut result = self.write_once(characteristic, value);
        if let Err(error) = &result
            && wants_encryption(error)
        {
            tracing::info!("the camera wants encryption, trying again");
            thread::sleep(Duration::from_secs(2));
            result = self.write_once(characteristic, value);
        }
        if let Err(error) = &result {
            // Never the value: it may be the key or a password.
            tracing::warn!(characteristic = format!("{short:04x}"), %error, "not written");
        }
        result
    }

    /// iOS asks the camera every time.
    fn read(&self, characteristic: u128) -> Result<Vec<u8>, LinkError> {
        self.order(characteristic, |camera, characteristic| {
            // SAFETY: on the queue, with a characteristic of this camera.
            unsafe { camera.readValueForCharacteristic(characteristic) };
        })?;
        self.wait(TIMEOUT, |event| match event {
            Event::Read(result) => Some(result),
            _ => None,
        })
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if self.check().is_ok() {
            let (hub, device) = (self.radio.hub.clone(), self.device.clone());
            self.radio.run(move |central, _| {
                if let Some(camera) = peripheral(&hub, central, &device) {
                    // SAFETY: on the queue.
                    unsafe { central.cancelPeripheralConnection(&camera) };
                }
            });
            // The camera should be free before anybody connects again.
            let _ = self.wait(SHORT, |_| None::<Result<(), LinkError>>);
        }
        self.radio.hub.lock().link = None;
    }
}
