//! The key for cameras and the passwords of networks, in encrypted files that
//! only this app can read.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashback_ports::networks::{NetworkStore, NetworkStoreError, SavedNetwork};
use flashback_ports::owner::{TokenError, TokenStore};
use serde_json::{Value, json};

const DAMAGED: &str = "the file is damaged";

/// Something that only this phone can undo.
pub trait Cipher: Send + Sync {
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn decrypt(&self, secret: &[u8]) -> Result<Vec<u8>, String>;
}

struct Secret {
    file: PathBuf,
    cipher: Arc<dyn Cipher>,
}

impl Secret {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::read(&self.file) {
            Ok(secret) => self.cipher.decrypt(&secret).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn save(&self, plain: &[u8]) -> Result<(), String> {
        let secret = self.cipher.encrypt(plain)?;
        replace(&self.file, &secret).map_err(|error| error.to_string())
    }
}

/// Replaces a file in one step, so it is never half written.
fn replace(file: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("tmp");
    let mut writer = fs::File::create(&new)?;
    writer.write_all(content)?;
    writer.sync_all()?;
    drop(writer);
    fs::rename(new, file)
}

pub struct SecretToken(Secret);

impl SecretToken {
    pub fn new(file: PathBuf, cipher: Arc<dyn Cipher>) -> Self {
        Self(Secret { file, cipher })
    }
}

impl TokenStore for SecretToken {
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError> {
        let Some(plain) = self.0.load().map_err(TokenError)? else {
            return Ok(None);
        };
        let token = plain.try_into();
        token.map(Some).map_err(|_| TokenError(DAMAGED.to_owned()))
    }

    fn save(&self, token: &[u8; 16]) -> Result<(), TokenError> {
        self.0.save(token).map_err(TokenError)
    }

    fn clear(&self) -> Result<(), TokenError> {
        match fs::remove_file(&self.0.file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(TokenError(error.to_string()))
            }
            _ => Ok(()),
        }
    }
}

pub struct SecretNetworks(Secret);

impl SecretNetworks {
    pub fn new(file: PathBuf, cipher: Arc<dyn Cipher>) -> Self {
        Self(Secret { file, cipher })
    }
}

impl NetworkStore for SecretNetworks {
    fn load(&self) -> Result<Vec<SavedNetwork>, NetworkStoreError> {
        let Some(plain) = self.0.load().map_err(NetworkStoreError)? else {
            return Ok(Vec::new());
        };
        // The error of the parser could quote a password.
        let values: Vec<Value> =
            serde_json::from_slice(&plain).map_err(|_| NetworkStoreError(DAMAGED.to_owned()))?;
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
        self.0.save(plain.as_bytes()).map_err(NetworkStoreError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns the bits around. A first byte tells whether it can be undone.
    struct Turned;

    impl Cipher for Turned {
        fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            Ok(std::iter::once(7)
                .chain(plain.iter().map(|byte| !byte))
                .collect())
        }

        fn decrypt(&self, secret: &[u8]) -> Result<Vec<u8>, String> {
            match secret {
                [7, rest @ ..] => Ok(rest.iter().map(|byte| !byte).collect()),
                _ => Err("the key is gone".to_owned()),
            }
        }
    }

    #[test]
    fn keeps_the_token() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join("owner.dat");
        let store = SecretToken::new(file.clone(), Arc::new(Turned));
        assert_eq!(store.load().unwrap(), None);
        let token = *b"0123456789ABCDEF";
        store.save(&token).unwrap();
        assert_eq!(store.load().unwrap(), Some(token));
        assert_ne!(fs::read(&file).unwrap()[1..], token);
        fs::write(&file, [7, 1]).unwrap();
        assert!(store.load().is_err(), "too short");
        fs::write(&file, "x").unwrap();
        assert!(store.load().is_err(), "a lost key is not a missing token");
        store.clear().unwrap();
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
    }

    #[test]
    fn keeps_networks() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("networks.dat");
        let store = SecretNetworks::new(file.clone(), Arc::new(Turned));
        assert_eq!(store.load().unwrap(), []);
        let networks =
            [("Home \"5\"", "a \\ password"), ("Büro", "")].map(|(name, password)| SavedNetwork {
                name: name.to_owned(),
                password: password.to_owned(),
            });
        store.save(&networks).unwrap();
        assert_eq!(store.load().unwrap(), networks);
        fs::write(&file, [7]).unwrap();
        assert!(store.load().is_err());
    }
}
