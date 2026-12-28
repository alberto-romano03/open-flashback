//! Joins the camera's own network through the Windows WLAN service.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use flashback_ports::camera::{JoinedWifi, WifiError, WifiJoiner};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, WIN32_ERROR};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::core::{GUID, HSTRING};

/// Our profile has its own name, so a network that the user saved under the
/// camera's name is never touched.
const PROFILE: &str = "OpenFlashback camera";
const TIMEOUT: Duration = Duration::from_secs(25);
/// The camera needs a moment to open its network, so joining is repeated.
const RETRY_AFTER: Duration = Duration::from_secs(2);
const NAP: Duration = Duration::from_millis(100);

pub struct WindowsWifi;

impl WifiJoiner for WindowsWifi {
    fn join(
        &self,
        name: &str,
        password: &str,
        cancel: &AtomicBool,
    ) -> Result<Box<dyn JoinedWifi>, WifiError> {
        let wlan = Wlan::open()?;
        let (adapter, connected) = wlan.adapter()?;
        // The profile, not the network name: they can differ.
        let previous = if connected {
            wlan.current_profile(&adapter)
        } else {
            None
        };
        let (sender, results) = mpsc::channel();
        // Dropped on every way out, which restores the network. Fields are
        // dropped in order: the listener needs the service.
        let joined = Joined {
            adapter,
            previous,
            wlan,
        };
        joined
            .wlan
            .set_profile(&adapter, &profile(name, password))?;
        let listener = Listener::start(&joined.wlan, sender)?;

        let end = Instant::now() + TIMEOUT;
        let mut reason = WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE;
        while Instant::now() < end {
            // Windows may report the end of one attempt twice. A leftover must
            // not count as the result of the next attempt.
            while results.try_recv().is_ok() {}
            joined.wlan.connect(&adapter, PROFILE)?;
            match wait(&results, end, cancel)? {
                Some(WLAN_REASON_CODE_SUCCESS) => {
                    drop(listener);
                    return Ok(Box::new(joined));
                }
                Some(code) => reason = code,
                None => break,
            }
            pause(RETRY_AFTER, cancel)?;
        }
        if reason == WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE {
            Err(WifiError::NotFound)
        } else {
            Err(WifiError::Rejected(explain(reason)))
        }
    }
}

/// Waits for the result of one attempt; `None` when time is up.
fn wait(
    results: &mpsc::Receiver<u32>,
    end: Instant,
    cancel: &AtomicBool,
) -> Result<Option<u32>, WifiError> {
    while Instant::now() < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(WifiError::Cancelled);
        }
        match results.recv_timeout(NAP) {
            Ok(code) => return Ok(Some(code)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(None)
}

fn pause(duration: Duration, cancel: &AtomicBool) -> Result<(), WifiError> {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(WifiError::Cancelled);
        }
        std::thread::sleep(NAP);
    }
    Ok(())
}

struct Joined {
    adapter: GUID,
    previous: Option<String>,
    wlan: Wlan,
}

impl JoinedWifi for Joined {}

impl Drop for Joined {
    fn drop(&mut self) {
        // Deleting the profile in use also disconnects. If the previous
        // network is unknown, Windows then picks a known one by itself.
        if let Some(previous) = &self.previous
            && let Err(error) = self.wlan.connect(&self.adapter, previous)
        {
            tracing::warn!(%error, "the previous Wi-Fi network could not be restored");
        }
        self.wlan.delete_profile(&self.adapter, PROFILE);
    }
}

/// A WPA2 network that Windows never joins by itself. The name is given as hex
/// digits, so any name works.
fn profile(name: &str, password: &str) -> String {
    let hex: String = name.bytes().map(|byte| format!("{byte:02X}")).collect();
    let password = escape(password);
    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
  <name>{PROFILE}</name>
  <SSIDConfig><SSID><hex>{hex}</hex></SSID></SSIDConfig>
  <connectionType>ESS</connectionType>
  <connectionMode>manual</connectionMode>
  <MSM><security>
    <authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>
    <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{password}</keyMaterial></sharedKey>
  </security></MSM>
</WLANProfile>"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn check(code: u32) -> Result<(), WifiError> {
    if code == ERROR_SUCCESS.0 {
        return Ok(());
    }
    let error = windows::core::Error::from_hresult(WIN32_ERROR(code).to_hresult());
    Err(WifiError::Other(error.message().clone()))
}

/// Names under which Windows knows the network of this adapter.
fn current_names(adapter: &GUID) -> windows::core::Result<Vec<String>> {
    for network in NetworkInformation::GetConnectionProfiles()? {
        if network.IsWlanConnectionProfile()?
            && network.GetNetworkConnectivityLevel()? != NetworkConnectivityLevel::None
            && network.NetworkAdapter()?.NetworkAdapterId()? == *adapter
        {
            let ssid = network.WlanConnectionProfileDetails()?.GetConnectedSsid();
            let names = [ssid, network.ProfileName()];
            return Ok(names
                .into_iter()
                .flatten()
                .map(|name| name.to_string_lossy())
                .collect());
        }
    }
    Ok(Vec::new())
}

/// A connection to the WLAN service.
struct Wlan(HANDLE);

// SAFETY: the handle is only a number for the service, which any thread may use.
#[allow(unsafe_code)]
unsafe impl Send for Wlan {}

impl Drop for Wlan {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle is open and not used afterwards.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

/// Text in a fixed-size field, up to the first zero.
fn text(field: &[u16]) -> String {
    let end = field
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(field.len());
    String::from_utf16_lossy(&field[..end])
}

#[allow(unsafe_code)]
impl Wlan {
    fn open() -> Result<Self, WifiError> {
        let mut version = 0;
        let mut handle = HANDLE::default();
        // SAFETY: both results are written to local variables.
        let code = unsafe { WlanOpenHandle(WLAN_API_VERSION, None, &mut version, &mut handle) };
        // The service does not run on computers without Wi-Fi.
        check(code).map_err(|_| WifiError::NoAdapter)?;
        Ok(Self(handle))
    }

    /// The adapter to use, and whether it is connected.
    fn adapter(&self) -> Result<(GUID, bool), WifiError> {
        let mut list = ptr::null_mut();
        // SAFETY: on success Windows returns a list with the number of items
        // it says. It is copied before it is released, once.
        let adapters: Vec<_> = unsafe {
            check(WlanEnumInterfaces(self.0, None, &mut list))?;
            let count = (*list).dwNumberOfItems as usize;
            let first = (&raw const (*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
            let adapters = (0..count).map(|index| {
                let adapter = first.add(index).read_unaligned();
                (
                    adapter.InterfaceGuid,
                    adapter.isState == wlan_interface_state_connected,
                )
            });
            let adapters = adapters.collect();
            WlanFreeMemory(list.cast());
            adapters
        };
        let connected = adapters.iter().find(|(_, connected)| *connected);
        connected
            .or(adapters.first())
            .copied()
            .ok_or(WifiError::NoAdapter)
    }

    /// The saved profile of the network in use.
    ///
    /// The WLAN service could tell directly, but Windows then asks the user
    /// for permission to use the location. So this asks for the name of the
    /// network and looks for a profile with that name.
    fn current_profile(&self, adapter: &GUID) -> Option<String> {
        let names = current_names(adapter).unwrap_or_default();
        let saved = self.profiles(adapter);
        let profile = names.into_iter().find(|name| saved.contains(name));
        if profile.is_none() {
            tracing::info!("the current Wi-Fi network has no known profile");
        }
        profile
    }

    /// The names of all saved profiles.
    fn profiles(&self, adapter: &GUID) -> Vec<String> {
        let mut list = ptr::null_mut();
        // SAFETY: on success Windows returns a list with the number of items
        // it says. It is copied before it is released, once.
        unsafe {
            if check(WlanGetProfileList(self.0, adapter, None, &mut list)).is_err() {
                return Vec::new();
            }
            let count = (*list).dwNumberOfItems as usize;
            let first = (&raw const (*list).ProfileInfo).cast::<WLAN_PROFILE_INFO>();
            let names = (0..count)
                .map(|index| text(&first.add(index).read_unaligned().strProfileName))
                .collect();
            WlanFreeMemory(list.cast());
            names
        }
    }

    fn set_profile(&self, adapter: &GUID, xml: &str) -> Result<(), WifiError> {
        let mut reason = 0;
        // SAFETY: the text outlives the call.
        let code = unsafe {
            WlanSetProfile(
                self.0,
                adapter,
                WLAN_PROFILE_USER,
                &HSTRING::from(xml),
                None,
                true,
                None,
                &mut reason,
            )
        };
        check(code).map_err(|error| match reason {
            0 => error,
            reason => WifiError::Rejected(explain(reason)),
        })
    }

    fn connect(&self, adapter: &GUID, profile: &str) -> Result<(), WifiError> {
        let profile = HSTRING::from(profile);
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: windows::core::PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // SAFETY: the parameters and the name outlive the call.
        check(unsafe { WlanConnect(self.0, adapter, &parameters, None) })
    }

    fn delete_profile(&self, adapter: &GUID, profile: &str) {
        // SAFETY: the text outlives the call.
        let code = unsafe { WlanDeleteProfile(self.0, adapter, &HSTRING::from(profile), None) };
        if let Err(error) = check(code) {
            tracing::warn!(%error, "the camera's Wi-Fi profile could not be deleted");
        }
    }
}

#[allow(unsafe_code)]
fn explain(reason: u32) -> String {
    // Declared here because the `windows` crate wrongly says that the buffer is
    // only read.
    windows::core::link!("wlanapi.dll" "system" fn WlanReasonCodeToString(reason: u32, size: u32, buffer: *mut u16, reserved: *const c_void) -> u32);
    let mut buffer = [0_u16; 256];
    // SAFETY: Windows writes at most `size` characters into the buffer.
    let code = unsafe {
        WlanReasonCodeToString(
            reason,
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            ptr::null(),
        )
    };
    let message = text(&buffer);
    if code == ERROR_SUCCESS.0 && !message.is_empty() {
        message
    } else {
        format!("code {reason}")
    }
}

/// Reports the result of every attempt to use our profile.
struct Listener<'a> {
    wlan: &'a Wlan,
    results: *mut mpsc::Sender<u32>,
}

#[allow(unsafe_code)]
impl<'a> Listener<'a> {
    fn start(wlan: &'a Wlan, results: mpsc::Sender<u32>) -> Result<Self, WifiError> {
        let listener = Self {
            wlan,
            results: Box::into_raw(Box::new(results)),
        };
        check(listener.register(WLAN_NOTIFICATION_SOURCE_ACM))?;
        Ok(listener)
    }

    fn register(&self, source: WLAN_NOTIFICATION_SOURCES) -> u32 {
        // SAFETY: the context stays valid until `drop` has ended the
        // notifications.
        unsafe {
            WlanRegisterNotification(
                self.wlan.0,
                source,
                false,
                Some(notified),
                Some(self.results.cast_const().cast()),
                None,
                None,
            )
        }
    }
}

impl Drop for Listener<'_> {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // This also waits for a call that is still running.
        self.register(WLAN_NOTIFICATION_SOURCE_NONE);
        // SAFETY: made by `Box::into_raw`, and nobody else uses it any more.
        drop(unsafe { Box::from_raw(self.results) });
    }
}

#[allow(unsafe_code)]
unsafe extern "system" fn notified(event: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: Windows passes a valid event, and the context from `register`.
    unsafe {
        let event = event.read_unaligned();
        let code = WLAN_NOTIFICATION_ACM(event.NotificationCode as i32);
        let ended = code == wlan_notification_acm_connection_complete
            || code == wlan_notification_acm_connection_attempt_fail;
        if event.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM
            || !ended
            || event.pData.is_null()
            || (event.dwDataSize as usize) < size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>()
        {
            return;
        }
        let data = event
            .pData
            .cast::<WLAN_CONNECTION_NOTIFICATION_DATA>()
            .read_unaligned();
        if text(&data.strProfileName) == PROFILE {
            let results = &*context.cast_const().cast::<mpsc::Sender<u32>>();
            let _ = results.send(data.wlanReasonCode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_is_safe_for_any_text() {
        let xml = profile("a<&é", r#"p&"<x>'"#);
        assert!(xml.contains("<hex>613C26C3A9</hex>"));
        assert!(xml.contains("<keyMaterial>p&amp;&quot;&lt;x&gt;&apos;</keyMaterial>"));
        assert!(xml.contains("<connectionMode>manual</connectionMode>"));
    }

    /// Only looks; it never changes the connection.
    #[test]
    #[ignore = "needs a Wi-Fi adapter"]
    fn finds_the_adapter() {
        let wlan = Wlan::open().unwrap();
        let (adapter, connected) = wlan.adapter().unwrap();
        let profile = wlan.current_profile(&adapter);
        println!(
            "connected: {connected}, profile known: {}",
            profile.is_some()
        );
    }

    #[test]
    fn reasons_have_a_text() {
        assert!(!explain(WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE).starts_with("code"));
    }
}
