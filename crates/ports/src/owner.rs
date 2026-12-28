//! The key with which this app owns a camera: 16 bytes that a camera remembers
//! and compares. They mean nothing to it, so random ones are as good as any.

/// Keeps the key. It is a secret: implementations encrypt it and never log it.
pub trait TokenStore: Send + Sync {
    /// `None` if there is none yet.
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError>;

    fn save(&self, token: &[u8; 16]) -> Result<(), TokenError>;

    /// Forgets the key.
    fn clear(&self) -> Result<(), TokenError>;
}

/// Makes new keys that nobody can guess.
pub trait TokenSource: Send + Sync {
    fn generate(&self) -> Result<[u8; 16], TokenError>;
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct TokenError(pub String);
