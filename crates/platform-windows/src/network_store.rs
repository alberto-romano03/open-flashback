//! Keeps Wi-Fi networks in a file that only this Windows user can decrypt.

use std::fs;
use std::io;
use std::path::PathBuf;

use flashback_ports::networks::{NetworkStore, NetworkStoreError, SavedNetwork};
use serde_json::{Value, json};

use crate::protected::{decrypt, encrypt, write};

pub struct ProtectedNetworks {
    file: PathBuf,
}

impl ProtectedNetworks {
    pub fn new(file: PathBuf) -> Self {
        Self { file }
    }
}

fn failed(error: impl std::fmt::Display) -> NetworkStoreError {
    NetworkStoreError(error.to_string())
}

impl NetworkStore for ProtectedNetworks {
    fn load(&self) -> Result<Vec<SavedNetwork>, NetworkStoreError> {
        let content = match fs::read(&self.file) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failed(error)),
        };
        let plain = decrypt(&content).map_err(failed)?;
        // The error of the parser could quote a password.
        let values: Vec<Value> =
            serde_json::from_slice(&plain).map_err(|_| failed("the file is damaged"))?;
        let network = |value: &Value| {
            Some(SavedNetwork {
                name: value["name"].as_str()?.to_owned(),
                password: value["password"].as_str()?.to_owned(),
            })
        };
        Ok(values.iter().filter_map(network).collect())
    }

    fn save(&self, networks: &[SavedNetwork]) -> Result<(), NetworkStoreError> {
        let values: Vec<_> = networks
            .iter()
            .map(|network| json!({ "name": network.name, "password": network.password }))
            .collect();
        let plain = Value::from(values).to_string();
        let encrypted = encrypt(plain.as_bytes()).map_err(failed)?;
        write(&self.file, &encrypted).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_networks_encrypted() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("networks.dat");
        let store = ProtectedNetworks::new(file.clone());
        assert_eq!(store.load().unwrap(), []);
        let networks =
            [("Home \"5\"", "secret password"), ("Büro", "pässword")].map(|(name, password)| {
                SavedNetwork {
                    name: name.to_owned(),
                    password: password.to_owned(),
                }
            });
        store.save(&networks).unwrap();
        assert_eq!(store.load().unwrap(), networks);
        let content = fs::read(&file).unwrap();
        for secret in ["Home", "secret", "password", "name"] {
            let found = content
                .windows(secret.len())
                .any(|part| part == secret.as_bytes());
            assert!(!found, "{secret} is readable");
        }
        assert!(!format!("{networks:?}").contains("Home"));
        fs::write(&file, b"damaged").unwrap();
        assert!(store.load().is_err());
    }
}
