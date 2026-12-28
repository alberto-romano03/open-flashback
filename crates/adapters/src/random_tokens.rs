//! Keys from the random number generator of the operating system.

use flashback_ports::owner::{TokenError, TokenSource};

pub struct RandomTokens;

impl TokenSource for RandomTokens {
    fn generate(&self) -> Result<[u8; 16], TokenError> {
        let mut token = [0; 16];
        getrandom::fill(&mut token).map_err(|error| TokenError(error.to_string()))?;
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_different() {
        let first = RandomTokens.generate().unwrap();
        assert_ne!(first, [0; 16]);
        assert_ne!(first, RandomTokens.generate().unwrap());
    }
}
