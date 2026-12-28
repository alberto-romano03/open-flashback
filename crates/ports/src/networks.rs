//! Wi-Fi networks at home that the camera may join.

use std::fmt;

/// A network and its password. The camera needs the password itself, so it
/// cannot be kept as a hash.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedNetwork {
    pub name: String,
    pub password: String,
}

impl fmt::Debug for SavedNetwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SavedNetwork(hidden)")
    }
}

/// Keeps networks. Names and passwords are secrets: implementations encrypt
/// them and never log them.
pub trait NetworkStore: Send + Sync {
    /// The one that was used last comes first.
    fn load(&self) -> Result<Vec<SavedNetwork>, NetworkStoreError>;

    /// Replaces the whole list.
    fn save(&self, networks: &[SavedNetwork]) -> Result<(), NetworkStoreError>;
}

#[derive(Debug, thiserror::Error)]
#[error("the Wi-Fi networks cannot be stored: {0}")]
pub struct NetworkStoreError(pub String);
