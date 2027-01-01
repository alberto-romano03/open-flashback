//! Decisions that need no iPhone.

use std::path::{Path, PathBuf};

use flashback_ports::camera::LinkError;
use flashback_ports::networks::SavedNetwork;
use serde_json::{Value, json};

/// What stands behind the short numbers of Bluetooth.
const BASE: u128 = 0x0000_0000_0000_1000_8000_0080_5f9b_34fb;

/// The number of a service as iOS writes it: short if it can be, like `FB00`.
pub(crate) fn parse_uuid(text: &str) -> Option<u128> {
    let digits: String = text.chars().filter(|c| *c != '-').collect();
    let number = u128::from_str_radix(&digits, 16).ok()?;
    match digits.len() {
        4 | 8 => Some((number << 96) | BASE),
        32 => Some(number),
        _ => None,
    }
}

/// An error that iOS reports for a request to the camera.
pub(crate) fn link_error(domain: &str, code: isize, text: &str) -> LinkError {
    /// The connection timed out, the camera ended it, or it could not be made.
    const GONE: [isize; 4] = [3, 6, 7, 10];
    match (domain, u8::try_from(code)) {
        ("CBATTErrorDomain", Ok(code)) => LinkError::Refused(code),
        ("CBErrorDomain", _) if GONE.contains(&code) => LinkError::Unreachable,
        _ => LinkError::Other(format!("{text} ({domain} {code})")),
    }
}

/// iOS starts to encrypt the connection by itself after such a refusal, and
/// the next attempt may work.
pub(crate) fn wants_encryption(error: &LinkError) -> bool {
    const NOT_AUTHENTICATED: u8 = 0x05;
    const NOT_ENCRYPTED: u8 = 0x0F;
    matches!(error, LinkError::Refused(NOT_AUTHENTICATED | NOT_ENCRYPTED))
}

/// Splits what a device advertises into company and contents.
pub(crate) fn manufacturer(data: &[u8]) -> Option<(u16, &[u8])> {
    let (company, contents) = data.split_first_chunk()?;
    Some((u16::from_le_bytes(*company), contents))
}

/// The address with which the app Files shows a folder.
pub(crate) fn files_address(folder: &str) -> String {
    let mut address = "shareddocuments://".to_owned();
    for byte in folder.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// A name that is free in `folder`: `a.png`, then `a (2).png`.
pub(crate) fn free_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut file = folder.join(name);
    let mut number = 2;
    while file.exists() {
        file = folder.join(format!("{stem} ({number}).{ending}"));
        number += 1;
    }
    file
}

pub(crate) fn write_networks(networks: &[SavedNetwork]) -> Vec<u8> {
    let value =
        |network: &SavedNetwork| json!({ "name": network.name, "password": network.password });
    let values: Vec<Value> = networks.iter().map(value).collect();
    Value::from(values).to_string().into_bytes()
}

/// `None` if it is damaged. The error of the parser could quote a password.
pub(crate) fn read_networks(text: &[u8]) -> Option<Vec<SavedNetwork>> {
    let values: Vec<Value> = serde_json::from_slice(text).ok()?;
    let network = |value: &Value| {
        Some(SavedNetwork {
            name: value["name"].as_str()?.to_owned(),
            password: value["password"].as_str()?.to_owned(),
        })
    };
    Some(values.iter().filter_map(network).collect())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn short_and_long_numbers_are_the_same() {
        let long = Some(0x0000_fb00_0000_1000_8000_0080_5f9b_34fb);
        assert_eq!(parse_uuid("FB00"), long);
        assert_eq!(parse_uuid("0000FB00"), long);
        assert_eq!(parse_uuid("0000fb00-0000-1000-8000-00805f9b34fb"), long);
        let camera = Some(0x4624_6f52_c9f2_49a6_821b_d68f_0229_8c97);
        assert_eq!(parse_uuid("46246F52-C9F2-49A6-821B-D68F02298C97"), camera);
        assert_eq!(parse_uuid("FB"), None);
        assert_eq!(parse_uuid("Battery"), None);
    }

    #[test]
    fn codes_of_the_camera_arrive_unchanged() {
        let camera = |code| link_error("CBATTErrorDomain", code, "");
        assert_eq!(camera(8), LinkError::Refused(8));
        assert_eq!(camera(0x82), LinkError::Refused(0x82));
        assert_eq!(link_error("CBErrorDomain", 7, ""), LinkError::Unreachable);
        let other = LinkError::Other("Odd (Else 1)".to_owned());
        assert_eq!(link_error("Else", 1, "Odd"), other);
    }

    #[test]
    fn only_missing_encryption_is_tried_again() {
        assert!(wants_encryption(&LinkError::Refused(0x0F)));
        assert!(
            !wants_encryption(&LinkError::Refused(0x08)),
            "another owner"
        );
        assert!(!wants_encryption(&LinkError::Unreachable));
    }

    #[test]
    fn the_company_comes_first() {
        let data = [0x16, 0x0C, 1, 2];
        assert_eq!(manufacturer(&data), Some((0x0C16, &data[2..])));
        assert_eq!(manufacturer(&[1]), None);
    }

    #[test]
    fn folders_have_an_address() {
        assert_eq!(
            files_address("/var/Città 1"),
            "shareddocuments:///var/Citt%C3%A0%201"
        );
    }

    #[test]
    fn an_earlier_file_is_never_replaced() {
        let folder = tempfile::tempdir().unwrap();
        for expected in ["Warm.png", "Warm (2).png", "Warm (3).png"] {
            let file = free_name(folder.path(), "Warm.png");
            assert_eq!(file, folder.path().join(expected));
            fs::write(file, "").unwrap();
        }
    }

    #[test]
    fn networks_come_back_in_the_same_order() {
        let network = |name: &str| SavedNetwork {
            name: name.to_owned(),
            password: "\"ä, secret\"".to_owned(),
        };
        let networks = [network("Casa"), network("Büro")];
        let text = write_networks(&networks);
        assert_eq!(read_networks(&text).as_deref(), Some(&networks[..]));
        assert_eq!(read_networks(b"[{"), None);
    }
}
