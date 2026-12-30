//! Reaching the camera: Bluetooth for control, its web server for photos.

use std::net::Ipv4Addr;
use std::ops::ControlFlow;
use std::sync::atomic::AtomicBool;

/// How the system addresses a Bluetooth device. Only the adapter that made it
/// understands it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceId(pub String);

/// One received advertisement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    pub device: DeviceId,
    /// Manufacturer data without the two bytes of the company id.
    pub data: Vec<u8>,
    /// Signal strength in dBm.
    pub signal: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEvent {
    Seen(Sighting),
    /// The system ended the scan.
    Stopped(BluetoothError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BluetoothError {
    #[error("Bluetooth is off")]
    Off,
    #[error("this device has no Bluetooth")]
    Missing,
    /// The user has to allow it, or did not.
    #[error("the app may not use Bluetooth")]
    NotAllowed,
    #[error("Bluetooth failed: {0}")]
    Other(String),
}

/// A running scan. Dropping it ends the scan.
pub trait Scan: Send {}

pub type ScanSink = Box<dyn Fn(ScanEvent) + Send + Sync>;

pub trait Bluetooth: Send + Sync {
    /// Reports every device that advertises data of this company. `sink` is
    /// called on other threads.
    fn scan(&self, company: u16, sink: ScanSink) -> Result<Box<dyn Scan>, BluetoothError>;

    /// Connects without pairing.
    fn connect(&self, device: &DeviceId, service: u128) -> Result<Box<dyn CameraLink>, LinkError>;
}

/// An open connection. Dropping it disconnects.
pub trait CameraLink: Send {
    /// Writes and waits until the camera confirms.
    fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError>;

    /// Reads from the camera itself, never from a cache.
    fn read(&self, characteristic: u128) -> Result<Vec<u8>, LinkError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("the camera cannot be reached over Bluetooth")]
    Unreachable,
    /// The camera answered with an error code of the Bluetooth protocol.
    #[error("the camera refused (Bluetooth code {0:#04x})")]
    Refused(u8),
    #[error("Bluetooth failed: {0}")]
    Other(String),
}

/// The web server inside the camera. Paths start with `/`.
pub trait CameraWeb: Send + Sync {
    fn get(&self, camera: Ipv4Addr, path: &str) -> Result<Vec<u8>, WebError>;

    /// Passes a file on piece by piece, until `receive` wants to stop.
    fn download(
        &self,
        camera: Ipv4Addr,
        path: &str,
        receive: &mut dyn FnMut(&[u8]) -> ControlFlow<()>,
    ) -> Result<(), WebError>;

    fn delete(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError>;

    /// Sends a request without contents. Gives up after a short time.
    fn post(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WebError {
    #[error("the camera answered with error {0}")]
    Status(u16),
    #[error("the camera does not answer: {0}")]
    Unreachable(String),
    /// `receive` asked for it.
    #[error("stopped")]
    Stopped,
}

/// Uses the Wi-Fi network that the camera opens.
pub trait WifiJoiner: Send + Sync {
    /// Joins the network and waits until the connection is there. If it fails,
    /// the previous network is restored.
    fn join(
        &self,
        name: &str,
        password: &str,
        cancel: &AtomicBool,
    ) -> Result<Box<dyn JoinedWifi>, WifiError>;
}

/// The camera's network is in use. Dropping it returns to the previous network
/// and forgets the camera's.
pub trait JoinedWifi: Send {}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WifiError {
    #[error("this computer has no Wi-Fi, or it is turned off")]
    NoAdapter,
    #[error("the camera's network was not found")]
    NotFound,
    #[error("the camera's network did not accept the connection: {0}")]
    Rejected(String),
    #[error("cancelled")]
    Cancelled,
    #[error("Wi-Fi failed: {0}")]
    Other(String),
}
