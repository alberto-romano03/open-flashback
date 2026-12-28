//! Bluetooth Low Energy through the Windows Runtime.

use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use flashback_ports::camera::{
    Bluetooth, BluetoothError, CameraLink, DeviceId, LinkError, Scan, ScanEvent, ScanSink, Sighting,
};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
    BluetoothLEAdvertisementWatcherStoppedEventArgs, BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattCommunicationStatus, GattDeviceService, GattSession, GattWriteOption,
};
use windows::Devices::Bluetooth::{
    BluetoothAdapter, BluetoothAddressType, BluetoothCacheMode, BluetoothError as WindowsError,
    BluetoothLEDevice,
};
use windows::Devices::Radios::RadioState;
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::core::{GUID, RuntimeType};
use windows_future::{AsyncOperationCompletedHandler, IAsyncOperation};

/// Connecting can take long when the signal is weak.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const TIMEOUT: Duration = Duration::from_secs(15);

pub struct WindowsBluetooth;

/// Waits for Windows, but not forever.
fn wait<T: RuntimeType + 'static>(
    operation: &IAsyncOperation<T>,
    timeout: Duration,
) -> Result<T, LinkError> {
    let (done, finished) = mpsc::channel();
    operation
        .SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
            let _ = done.send(());
            Ok(())
        }))
        .map_err(link_error)?;
    if finished.recv_timeout(timeout).is_err() {
        // Its result is not needed any more.
        let _ = operation.Cancel();
        return Err(LinkError::Unreachable);
    }
    operation.GetResults().map_err(link_error)
}

fn link_error(error: windows::core::Error) -> LinkError {
    LinkError::Other(format!("{} ({:#010x})", error.message(), error.code().0))
}

/// Names the step that Windows refused, so that the log is of use.
fn step(name: &str, error: windows::core::Error) -> LinkError {
    at(name, link_error(error))
}

fn at(name: &str, error: LinkError) -> LinkError {
    match error {
        LinkError::Other(reason) => LinkError::Other(format!("{name}: {reason}")),
        known => known,
    }
}

fn other(error: windows::core::Error) -> BluetoothError {
    BluetoothError::Other(error.message().clone())
}

fn bytes(buffer: &IBuffer) -> windows::core::Result<Vec<u8>> {
    let reader = DataReader::FromBuffer(buffer)?;
    let mut data = vec![0; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut data)?;
    Ok(data)
}

fn buffer(data: &[u8]) -> windows::core::Result<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(data)?;
    writer.DetachBuffer()
}

/// Checks that there is a radio and that it is on.
fn check_radio() -> Result<(), BluetoothError> {
    let query = BluetoothAdapter::GetDefaultAsync().map_err(other)?;
    // Windows answers with nothing if there is no adapter.
    let adapter = wait(&query, TIMEOUT).map_err(|_| BluetoothError::Missing)?;
    if !adapter.IsLowEnergySupported().map_err(other)? {
        return Err(BluetoothError::Missing);
    }
    let query = adapter.GetRadioAsync().map_err(other)?;
    let radio = wait(&query, TIMEOUT).map_err(|_| BluetoothError::Off)?;
    if radio.State().map_err(other)? == RadioState::On {
        Ok(())
    } else {
        Err(BluetoothError::Off)
    }
}

struct Watcher {
    watcher: BluetoothLEAdvertisementWatcher,
    received: i64,
    stopped: i64,
}

impl Scan for Watcher {}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Each fails only if Windows has stopped the scan already.
        let _ = self.watcher.RemoveReceived(self.received);
        let _ = self.watcher.RemoveStopped(self.stopped);
        let _ = self.watcher.Stop();
    }
}

fn start_scan(company: u16, sink: ScanSink) -> windows::core::Result<Watcher> {
    let sink = std::sync::Arc::new(sink);
    let watcher = BluetoothLEAdvertisementWatcher::new()?;
    // Asks for scan responses as well; see docs/PROTOCOL.md section 1.
    watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
    let received = watcher.Received(&TypedEventHandler::new({
        let sink = sink.clone();
        move |_, event: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
            if let Some(event) = event.as_ref()
                && let Some(sighting) = sighting(event, company)?
            {
                sink(ScanEvent::Seen(sighting));
            }
            Ok(())
        }
    }))?;
    let stopped = watcher.Stopped(&TypedEventHandler::new(
        move |_, event: windows::core::Ref<BluetoothLEAdvertisementWatcherStoppedEventArgs>| {
            let error = match event.as_ref().map(|event| event.Error()) {
                Some(Ok(WindowsError::NotSupported)) => BluetoothError::Missing,
                Some(Ok(
                    WindowsError::RadioNotAvailable
                    | WindowsError::DisabledByUser
                    | WindowsError::DisabledByPolicy,
                )) => BluetoothError::Off,
                _ => BluetoothError::Other("Windows stopped the search".to_owned()),
            };
            sink(ScanEvent::Stopped(error));
            Ok(())
        },
    ))?;
    let scan = Watcher {
        watcher,
        received,
        stopped,
    };
    scan.watcher.Start()?;
    Ok(scan)
}

/// `None` if the advertisement is from something else.
fn sighting(
    event: &BluetoothLEAdvertisementReceivedEventArgs,
    company: u16,
) -> windows::core::Result<Option<Sighting>> {
    let sections = event
        .Advertisement()?
        .GetManufacturerDataByCompanyId(company)?;
    if sections.Size()? == 0 {
        return Ok(None);
    }
    Ok(Some(Sighting {
        device: device_id(event.BluetoothAddress()?, event.BluetoothAddressType()?),
        data: bytes(&sections.GetAt(0)?.Data()?)?,
        signal: event.RawSignalStrengthInDBm()?,
    }))
}

/// Address and kind of address, for example `a1b2c3d4e5f6/1`.
fn device_id(address: u64, kind: BluetoothAddressType) -> DeviceId {
    DeviceId(format!("{address:012x}/{}", kind.0))
}

fn address(device: &DeviceId) -> Option<(u64, BluetoothAddressType)> {
    let (address, kind) = device.0.split_once('/')?;
    Some((
        u64::from_str_radix(address, 16).ok()?,
        BluetoothAddressType(kind.parse().ok()?),
    ))
}

impl Bluetooth for WindowsBluetooth {
    fn scan(&self, company: u16, sink: ScanSink) -> Result<Box<dyn Scan>, BluetoothError> {
        check_radio()?;
        let scan = start_scan(company, sink).map_err(other)?;
        Ok(Box::new(scan))
    }

    fn connect(&self, device: &DeviceId, service: u128) -> Result<Box<dyn CameraLink>, LinkError> {
        let (address, kind) =
            address(device).ok_or_else(|| LinkError::Other("unknown device".to_owned()))?;
        let query =
            BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(address, kind)
                .map_err(link_error)?;
        // Windows answers with nothing if it does not know the device.
        let device = wait(&query, CONNECT_TIMEOUT).map_err(|_| LinkError::Unreachable)?;
        let device = Device(device);

        // From here on Windows keeps the connection until the session closes.
        let id = device.0.BluetoothDeviceId().map_err(link_error)?;
        let query = GattSession::FromDeviceIdAsync(&id).map_err(link_error)?;
        let session = wait(&query, CONNECT_TIMEOUT)
            .map(Session)
            .map_err(|error| at("opening a session", error))?;
        session
            .0
            .SetMaintainConnection(true)
            .map_err(|error| step("keeping the connection", error))?;
        tracing::info!("Bluetooth: session opened");

        // Asking for one service only is refused by Windows with "The device
        // does not recognize the command", so this asks for all of them.
        let query = device
            .0
            .GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .map_err(|error| step("listing the services", error))?;
        let found =
            wait(&query, CONNECT_TIMEOUT).map_err(|error| at("listing the services", error))?;
        check(found.Status(), found.ProtocolError())?;
        let mut wanted = None;
        let services = found.Services().map_err(link_error)?;
        tracing::info!(
            count = services.Size().unwrap_or_default(),
            "Bluetooth: services listed"
        );
        for found in services {
            // Closes the ones that are not needed.
            let found = Service(found);
            if found.0.Uuid().map_err(link_error)? == GUID::from_u128(service) {
                wanted = Some(found);
            }
        }
        let service = wanted
            .ok_or_else(|| LinkError::Other("this device is not a Flashback camera".to_owned()))?;
        Ok(Box::new(Link {
            characteristics: OnceLock::new(),
            service,
            _session: session,
            _device: device,
        }))
    }
}

/// Turns an answer from the camera into a result.
fn check(
    status: windows::core::Result<GattCommunicationStatus>,
    code: windows::core::Result<IReference<u8>>,
) -> Result<(), LinkError> {
    match status.map_err(link_error)? {
        GattCommunicationStatus::Success => Ok(()),
        GattCommunicationStatus::Unreachable => Err(LinkError::Unreachable),
        GattCommunicationStatus::ProtocolError => match code.and_then(|code| code.Value()) {
            Ok(code) => Err(LinkError::Refused(code)),
            Err(_) => Err(LinkError::Other("the camera refused".to_owned())),
        },
        _ => Err(LinkError::Other(
            "Windows denied access to the camera".to_owned(),
        )),
    }
}

struct Device(BluetoothLEDevice);

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

struct Session(GattSession);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.SetMaintainConnection(false);
        let _ = self.0.Close();
    }
}

struct Service(GattDeviceService);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

/// Windows disconnects once all three are closed; they close in this order.
struct Link {
    /// All that the service has, listed when the first one is needed.
    characteristics: OnceLock<Vec<(GUID, GattCharacteristic)>>,
    service: Service,
    _session: Session,
    _device: Device,
}

impl Link {
    fn characteristic(&self, id: u128) -> Result<&GattCharacteristic, LinkError> {
        let all = match self.characteristics.get() {
            Some(all) => all,
            None => {
                let all = self
                    .list()
                    .map_err(|error| at("listing the characteristics", error))?;
                self.characteristics.get_or_init(|| all)
            }
        };
        let wanted = GUID::from_u128(id);
        let found = all.iter().find(|(id, _)| *id == wanted);
        found
            .map(|(_, found)| found)
            .ok_or_else(|| LinkError::Other(format!("the camera has no {:04x}", (id >> 96) as u16)))
    }

    /// Asks for all at once, for the same reason as with the services.
    fn list(&self) -> Result<Vec<(GUID, GattCharacteristic)>, LinkError> {
        let query = self
            .service
            .0
            .GetCharacteristicsWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .map_err(link_error)?;
        let found = wait(&query, TIMEOUT)?;
        check(found.Status(), found.ProtocolError())?;
        let found = found.Characteristics().map_err(link_error)?;
        let all = found
            .into_iter()
            .map(|found| Ok((found.Uuid()?, found)))
            .collect::<windows::core::Result<Vec<_>>>()
            .map_err(link_error)?;
        tracing::info!(count = all.len(), "Bluetooth: characteristics listed");
        Ok(all)
    }
}

impl CameraLink for Link {
    fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
        let characteristic = self.characteristic(characteristic)?;
        let query = characteristic
            .WriteValueWithResultAndOptionAsync(
                &buffer(value).map_err(link_error)?,
                GattWriteOption::WriteWithResponse,
            )
            .map_err(link_error)?;
        let answer = wait(&query, TIMEOUT)?;
        check(answer.Status(), answer.ProtocolError())
    }

    fn read(&self, characteristic: u128) -> Result<Vec<u8>, LinkError> {
        let characteristic = self.characteristic(characteristic)?;
        let query = characteristic
            .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .map_err(link_error)?;
        let answer = wait(&query, TIMEOUT)?;
        check(answer.Status(), answer.ProtocolError())?;
        bytes(&answer.Value().map_err(link_error)?).map_err(link_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Connects and lists the services. Reads and writes nothing.
    #[test]
    #[ignore = "needs a camera nearby"]
    fn connects_to_a_camera() {
        const SERVICE: u128 = 0x46246f52_c9f2_49a6_821b_d68f02298c97;
        let (sender, events) = mpsc::channel();
        let sink = Box::new(move |event| drop(sender.send(event)));
        let scan = WindowsBluetooth.scan(0x0C16, sink).unwrap();
        let event = events.recv_timeout(Duration::from_secs(15)).unwrap();
        drop(scan);
        let ScanEvent::Seen(seen) = event else {
            unreachable!("the scan stopped")
        };
        for attempt in 1..=3 {
            let start = std::time::Instant::now();
            let link = WindowsBluetooth.connect(&seen.device, SERVICE);
            println!(
                "attempt {attempt}: {:?} after {:?}",
                link.as_ref().err(),
                start.elapsed()
            );
            assert!(link.is_ok());
        }
    }

    #[test]
    fn device_ids_can_be_read_back() {
        let id = device_id(0x00b2_c3d4_e5f6, BluetoothAddressType::Random);
        assert_eq!(id.0, "00b2c3d4e5f6/1");
        assert_eq!(
            address(&id),
            Some((0x00b2_c3d4_e5f6, BluetoothAddressType::Random))
        );
        assert_eq!(address(&DeviceId("fake-camera".to_owned())), None);
    }

    #[test]
    fn buffers_keep_their_bytes() {
        for data in [&[][..], &[1], &[0, 255, 7]] {
            assert_eq!(bytes(&buffer(data).unwrap()).unwrap(), data);
        }
    }

    /// Needs a computer with Bluetooth turned on.
    #[test]
    #[ignore = "uses the radio"]
    fn searches_and_stops() {
        // 0x004C is Apple, whose devices are almost everywhere.
        for company in [0x0C16, 0x004C] {
            let (sender, events) = mpsc::channel();
            let sink = Box::new(move |event| drop(sender.send(event)));
            let scan = WindowsBluetooth.scan(company, sink).unwrap();
            std::thread::sleep(Duration::from_secs(5));
            drop(scan);
            let events: Vec<_> = events.iter().collect();
            println!("company {company:#06x}: {} advertisements", events.len());
            assert!(
                events
                    .iter()
                    .all(|event| matches!(event, ScanEvent::Seen(_)))
            );
        }
    }
}
