//! Showing the camera its key and handing it Wi-Fi credentials over Bluetooth.

use std::fmt;
use std::net::Ipv4Addr;

use flashback_ports::datetime::LocalDateTime;

use crate::token::OwnerToken;

/// The camera's Bluetooth service.
pub const SERVICE: u128 = 0x46246f52_c9f2_49a6_821b_d68f02298c97;

/// Bluetooth error the camera answers with when the token is not its owner's.
/// Pairing does not help and must never be attempted.
pub const ERROR_NOT_OWNER: u8 = 0x08;

/// What the camera answers to [`Characteristic::Shutter`] if it is not wound.
pub const ERROR_NOT_WOUND: u8 = 0x82;

/// Address of the camera on its own network.
pub const ACCESS_POINT_ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);

/// The characteristics this app uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Characteristic {
    Token = 0xfb00,
    WifiMode = 0xfb01,
    WifiStatus = 0xfb02,
    Connect = 0xfb04,
    Ssid = 0xfb05,
    Password = 0xfb06,
    /// `01` takes a photo at once.
    Shutter = 0xfb11,
    Clock = 0xfb23,
}

impl Characteristic {
    /// `0000XXXX-0000-1000-8000-00805f9b34fb`
    pub fn uuid(self) -> u128 {
        0x00000000_0000_1000_8000_00805f9b34fb | ((self as u128) << 96)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiMode {
    /// The camera joins an existing network.
    Station = 1,
    /// The camera opens its own network.
    AccessPoint = 2,
}

/// One write, always with response. The value may be secret, so it is left out
/// of debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct Write {
    pub characteristic: Characteristic,
    pub value: Vec<u8>,
}

impl fmt::Debug for Write {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Write({:?}, {} bytes)",
            self.characteristic,
            self.value.len()
        )
    }
}

/// The writes that bring the camera onto Wi-Fi, in the order it requires. The
/// token must come first.
pub fn wifi_setup(token: &OwnerToken, mode: WifiMode, ssid: &str, password: &str) -> [Write; 5] {
    [
        (Characteristic::Token, token.as_bytes().to_vec()),
        (Characteristic::WifiMode, vec![mode as u8]),
        (Characteristic::Ssid, ssid.as_bytes().to_vec()),
        (Characteristic::Password, password.as_bytes().to_vec()),
        (Characteristic::Connect, vec![1]),
    ]
    .map(|(characteristic, value)| Write {
        characteristic,
        value,
    })
}

/// Sets the clock of the camera. It knows no time zones and gets the time on
/// the wall, in seconds since 1970. The token must come first.
pub fn set_clock(now: &LocalDateTime) -> Write {
    Write {
        characteristic: Characteristic::Clock,
        value: now.seconds_since_1970().to_le_bytes().to_vec(),
    }
}

/// What [`Characteristic::WifiStatus`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiStatus {
    Connected(Ipv4Addr),
    /// Nothing final yet: ask again.
    Waiting,
    Failed(WifiFailure),
}

impl WifiStatus {
    /// `01 a b c d` is connected, `00 rr` is not, for reason `rr`. Anything
    /// unclear means waiting, as in the Flutter app.
    pub fn decode(data: &[u8]) -> Self {
        match *data {
            [1, a, b, c, d, ..] if [a, b, c, d] != [0; 4] => {
                Self::Connected(Ipv4Addr::new(a, b, c, d))
            }
            [0, reason, ..] if reason != 0 => Self::Failed(WifiFailure(reason)),
            _ => Self::Waiting,
        }
    }
}

/// Why the camera could not join a network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.description())]
pub struct WifiFailure(pub u8);

impl WifiFailure {
    fn description(self) -> String {
        let text = match self.0 {
            15 | 204 => "the network did not finish the handshake in time",
            200 => "the camera lost the network's signal",
            201 => "the camera cannot find this network",
            202 => "the Wi-Fi password is wrong",
            203 => "the network refused the camera",
            205 => "the camera could not connect to the network",
            code => return format!("the camera could not connect (code {code})"),
        };
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn characteristics_expand_to_full_uuids() {
        assert_eq!(
            Characteristic::Token.uuid(),
            0x0000fb00_0000_1000_8000_00805f9b34fb
        );
        assert_eq!(
            Characteristic::Password.uuid(),
            0x0000fb06_0000_1000_8000_00805f9b34fb
        );
    }

    #[test]
    fn setup_writes_the_documented_bytes_in_order() {
        let token = OwnerToken::from_bytes(*b"abc\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let writes = wifi_setup(&token, WifiMode::Station, "Casa è", "pass word");
        let sent: Vec<(u128, &[u8])> = writes
            .iter()
            .map(|w| (w.characteristic.uuid() >> 96, &w.value[..]))
            .collect();
        assert_eq!(
            sent,
            [
                (0xfb00, &b"abc\0\0\0\0\0\0\0\0\0\0\0\0\0"[..]),
                (0xfb01, &[1]),
                (0xfb05, "Casa è".as_bytes()),
                (0xfb06, b"pass word"),
                (0xfb04, &[1]),
            ]
        );
        assert_eq!(
            wifi_setup(&token, WifiMode::AccessPoint, "", "")[1].value,
            [2]
        );
    }

    #[test]
    fn the_clock_gets_the_time_on_the_wall() {
        let now = LocalDateTime::new((2026, 12, 30), (19, 30, 5), 0).unwrap();
        let write = set_clock(&now);
        assert_eq!(write.characteristic.uuid() >> 96, 0xfb23);
        // 1798659005
        assert_eq!(write.value, [0xBD, 0x5B, 0x35, 0x6B, 0, 0, 0, 0]);
    }

    #[test]
    fn debug_output_hides_what_is_written() {
        let token = OwnerToken::from_bytes(*b"abc\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let text = format!(
            "{:?}",
            wifi_setup(&token, WifiMode::Station, "home", "hunter2")
        );
        assert!(text.contains("Write(Password, 7 bytes)"));
        assert!(
            !text.contains("104, 117"),
            "raw bytes of the password: {text}"
        );
    }

    #[test]
    fn status_connected() {
        let status = WifiStatus::decode(&[0x01, 0xC0, 0xA8, 0x01, 0x2A]);
        assert_eq!(
            status,
            WifiStatus::Connected(Ipv4Addr::new(192, 168, 1, 42))
        );
    }

    #[test]
    fn status_failed_with_a_reason() {
        assert_eq!(
            WifiStatus::decode(&[0x00, 0xCA]),
            WifiStatus::Failed(WifiFailure(202))
        );
        assert_eq!(WifiFailure(202).to_string(), "the Wi-Fi password is wrong");
        assert_eq!(
            WifiFailure(99).to_string(),
            "the camera could not connect (code 99)"
        );
    }

    #[test]
    fn unclear_status_means_waiting() {
        let unclear: [&[u8]; 6] = [
            &[],
            &[0],
            &[0, 0],
            &[1, 192, 168, 1],
            &[1, 0, 0, 0, 0],
            &[2, 1, 2, 3, 4],
        ];
        for data in unclear {
            assert_eq!(WifiStatus::decode(data), WifiStatus::Waiting, "{data:?}");
        }
    }

    proptest! {
        #[test]
        fn any_status_is_safe(data in prop::collection::vec(any::<u8>(), 0..10)) {
            WifiStatus::decode(&data);
        }
    }
}
