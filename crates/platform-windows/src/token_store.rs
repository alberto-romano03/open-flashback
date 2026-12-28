//! Keeps the key for cameras in a file that only this Windows user can decrypt.

use std::fs;
use std::io;
use std::path::PathBuf;

use flashback_ports::owner::{TokenError, TokenStore};
use serde_json::Value;

use crate::protected::{decrypt, encrypt, write};

/// The name under which the Flutter app keeps the token, as hex digits.
const FLUTTER_KEY: &str = "flashback_owner_token_hex";

pub struct ProtectedTokens {
    file: PathBuf,
    /// Files of the Flutter app, which are only read.
    imports: Vec<PathBuf>,
}

impl ProtectedTokens {
    /// Uses `file`. As long as it does not exist, a token is taken over from
    /// the first of `imports` that has one.
    pub fn new(file: PathBuf, imports: Vec<PathBuf>) -> Self {
        Self { file, imports }
    }

    fn import(&self) -> Option<[u8; 16]> {
        self.imports.iter().find_map(|file| {
            let encrypted = fs::read(file).ok()?;
            let token = decrypt(&encrypted)
                .ok()
                .and_then(|plain| flutter_token(&plain));
            if token.is_none() {
                tracing::info!("the key of the earlier app cannot be used");
            }
            token
        })
    }
}

fn failed(error: impl std::fmt::Display) -> TokenError {
    TokenError(error.to_string())
}

impl TokenStore for ProtectedTokens {
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError> {
        match fs::read(&self.file) {
            // Forgotten. The file stays, so that nothing is imported again.
            Ok(content) if content.is_empty() => Ok(None),
            Ok(content) => {
                let plain = decrypt(&content).map_err(failed)?;
                let token = plain.try_into();
                token.map(Some).map_err(|_| failed("the file is damaged"))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let token = self.import();
                if let Some(token) = &token {
                    self.save(token)?;
                    tracing::info!("took over the key of the earlier app");
                }
                Ok(token)
            }
            Err(error) => Err(failed(error)),
        }
    }

    fn save(&self, token: &[u8; 16]) -> Result<(), TokenError> {
        write(&self.file, &encrypt(token).map_err(failed)?).map_err(failed)
    }

    fn clear(&self) -> Result<(), TokenError> {
        write(&self.file, &[]).map_err(failed)
    }
}

/// Finds the token in the decrypted storage of the Flutter app.
fn flutter_token(json: &[u8]) -> Option<[u8; 16]> {
    let values: Value = serde_json::from_slice(json).ok()?;
    let digits = values.get(FLUTTER_KEY)?.as_str()?;
    if digits.len() != 32 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut token = [0; 16];
    for (index, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[2 * index..2 * index + 2], 16).ok()?;
    }
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: [u8; 16] = *b"0123456789ABCDEF";

    fn flutter_file(folder: &std::path::Path, name: &str, json: &str) -> PathBuf {
        let file = folder.join(name);
        fs::write(&file, encrypt(json.as_bytes()).unwrap()).unwrap();
        file
    }

    #[test]
    fn stores_the_token_encrypted() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new folder").join("owner.dat");
        let store = ProtectedTokens::new(file.clone(), Vec::new());
        assert_eq!(store.load().unwrap(), None);
        store.save(&TOKEN).unwrap();
        assert_eq!(store.load().unwrap(), Some(TOKEN));
        let content = fs::read(&file).unwrap();
        assert!(!content.windows(TOKEN.len()).any(|part| part == TOKEN));
        fs::write(&file, b"damaged").unwrap();
        assert!(store.load().is_err());
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
    }

    #[test]
    fn takes_over_the_token_of_the_flutter_app_once() {
        let folder = tempfile::tempdir().unwrap();
        let json = r#"{"flashback_owner_token_hex":"30313233343536373839414243444546"}"#;
        let imports = vec![
            folder.path().join("missing.dat"),
            flutter_file(folder.path(), "empty.dat", "{}"),
            flutter_file(
                folder.path(),
                "short.dat",
                r#"{"flashback_owner_token_hex":"30"}"#,
            ),
            flutter_file(folder.path(), "good.dat", json),
        ];
        let original = fs::read(&imports[3]).unwrap();
        let store = ProtectedTokens::new(folder.path().join("owner.dat"), imports.clone());
        assert_eq!(store.load().unwrap(), Some(TOKEN));
        assert!(folder.path().join("owner.dat").exists());
        assert_eq!(
            fs::read(&imports[3]).unwrap(),
            original,
            "the original stays"
        );
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None, "forgotten means forgotten");
    }
}
