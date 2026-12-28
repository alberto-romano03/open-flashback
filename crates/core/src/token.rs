//! The key that unlocks a camera.

use std::fmt;

/// Proves to the camera that this app is its owner. It is a credential: it
/// never appears in logs or debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct OwnerToken([u8; OwnerToken::LENGTH]);

impl OwnerToken {
    pub const LENGTH: usize = 16;

    pub fn from_bytes(bytes: [u8; Self::LENGTH]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; Self::LENGTH] {
        &self.0
    }

    /// For taking the key to another device, in groups that people can read.
    pub fn to_text(&self) -> String {
        let groups = self.0.chunks(2);
        let groups = groups.map(|pair| pair.iter().map(|byte| format!("{byte:02x}")).collect());
        groups.collect::<Vec<String>>().join(" ")
    }

    /// Reads what [`Self::to_text`] wrote; spaces and capitals do not matter.
    /// `None` if it is something else.
    pub fn from_text(text: &str) -> Option<Self> {
        let digits = text.chars().filter(|c| !c.is_whitespace());
        let digits: Vec<u32> = digits.map(|c| c.to_digit(16)).collect::<Option<_>>()?;
        if digits.len() != 2 * Self::LENGTH {
            return None;
        }
        let mut token = [0; Self::LENGTH];
        for (byte, pair) in token.iter_mut().zip(digits.chunks(2)) {
            *byte = u8::try_from(pair[0] * 16 + pair[1]).ok()?;
        }
        // Nobody's key: it looks like an empty memory.
        (token != [0; Self::LENGTH]).then_some(Self(token))
    }
}

impl fmt::Debug for OwnerToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OwnerToken(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: [u8; 16] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xab, 0xcd, 0xef, 0x10, 0x20, 0xff,
    ];
    const TEXT: &str = "0001 0203 0405 0607 0809 abcd ef10 20ff";

    #[test]
    fn can_be_written_down_and_read_again() {
        let token = OwnerToken::from_bytes(TOKEN);
        assert_eq!(token.to_text(), TEXT);
        for text in [
            TEXT,
            &TEXT.replace(' ', ""),
            &format!("  {}\r\n", TEXT.to_uppercase()),
        ] {
            assert_eq!(OwnerToken::from_text(text), Some(token.clone()), "{text:?}");
        }
    }

    #[test]
    fn other_texts_are_no_keys() {
        let short = &TEXT[..TEXT.len() - 1];
        let long = format!("{TEXT}0");
        let zeros = "0".repeat(32);
        let wrong = TEXT.replace('a', "g");
        let wide = "é".repeat(16);
        for text in ["", short, &long, &zeros, &wrong, &wide] {
            assert_eq!(OwnerToken::from_text(text), None, "{text:?}");
        }
    }

    #[test]
    fn is_hidden_in_debug_output() {
        let token = OwnerToken::from_bytes(*b"secret-key-01234");
        assert_eq!(format!("{token:?}"), "OwnerToken(hidden)");
    }
}
