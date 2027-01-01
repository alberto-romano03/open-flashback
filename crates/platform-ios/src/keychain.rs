//! The key for cameras and the passwords of networks, in the Keychain. Only
//! this app can read them, and they stay there when the app is installed again.

use flashback_ports::networks::{NetworkStore, NetworkStoreError, SavedNetwork};
use flashback_ports::owner::{TokenError, TokenStore};
use security_framework::base::Error;
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

use crate::rules::{read_networks, write_networks};

const SERVICE: &str = "app.openflashback";
const DAMAGED: &str = "the entry in the Keychain is damaged";
/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

fn failed(error: Error) -> String {
    format!("the Keychain refused: {error} ({})", error.code())
}

fn load(entry: &str) -> Result<Option<Vec<u8>>, String> {
    match get_generic_password(SERVICE, entry) {
        Ok(secret) => Ok(Some(secret)),
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(error) => Err(failed(error)),
    }
}

fn save(entry: &str, secret: &[u8]) -> Result<(), String> {
    set_generic_password(SERVICE, entry, secret).map_err(failed)
}

pub struct KeychainToken;

const OWNER: &str = "owner";

impl TokenStore for KeychainToken {
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError> {
        let Some(secret) = load(OWNER).map_err(TokenError)? else {
            return Ok(None);
        };
        let token = secret.try_into();
        token.map(Some).map_err(|_| TokenError(DAMAGED.to_owned()))
    }

    fn save(&self, token: &[u8; 16]) -> Result<(), TokenError> {
        save(OWNER, token).map_err(TokenError)
    }

    fn clear(&self) -> Result<(), TokenError> {
        match delete_generic_password(SERVICE, OWNER) {
            Err(error) if error.code() != NOT_FOUND => Err(TokenError(failed(error))),
            _ => Ok(()),
        }
    }
}

pub struct KeychainNetworks;

const NETWORKS: &str = "networks";

impl NetworkStore for KeychainNetworks {
    fn load(&self) -> Result<Vec<SavedNetwork>, NetworkStoreError> {
        let Some(secret) = load(NETWORKS).map_err(NetworkStoreError)? else {
            return Ok(Vec::new());
        };
        read_networks(&secret).ok_or_else(|| NetworkStoreError(DAMAGED.to_owned()))
    }

    fn save(&self, networks: &[SavedNetwork]) -> Result<(), NetworkStoreError> {
        save(NETWORKS, &write_networks(networks)).map_err(NetworkStoreError)
    }
}
