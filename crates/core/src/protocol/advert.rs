//! What a camera broadcasts over Bluetooth, before any connection.

use std::fmt;

/// Company id of the manufacturer data.
pub const COMPANY_ID: u16 = 0x0C16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    One35,
    One35V2,
    Other(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Firmware {
    pub major: u16,
    pub minor: u8,
    pub patch: u8,
}

impl fmt::Display for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The live state of a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advertisement {
    pub model: Model,
    pub serial: u32,
    /// Body colour.
    pub variant: u16,
    pub film_type_id: u32,
    pub shots_remaining: u16,
    /// 0 to 100.
    pub battery_percent: u8,
    pub charging: bool,
    /// The shutter is wound and ready to fire.
    pub wound: bool,
    pub firmware: Firmware,
}

impl Advertisement {
    /// Reads the manufacturer data without the two company-id bytes. `None`
    /// if it is too short; extra bytes at the end are ignored.
    pub fn decode(payload: &[u8]) -> Option<Self> {
        let p = payload.first_chunk::<20>()?;
        let u16_at = |at: usize| u16::from_le_bytes([p[at], p[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
        Some(Self {
            model: match u16_at(0) {
                309 => Model::One35,
                310 => Model::One35V2,
                other => Model::Other(other),
            },
            serial: u32_at(2),
            variant: u16_at(6),
            film_type_id: u32_at(8),
            shots_remaining: u16_at(12),
            battery_percent: (p[14] & 0x7F).min(100),
            charging: p[14] & 0x80 != 0,
            wound: p[15] & 0x08 != 0,
            firmware: Firmware {
                major: u16_at(16),
                minor: p[18],
                patch: p[19],
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// The synthetic vector from `docs/PROTOCOL.md`.
    const SAMPLE: [u8; 20] = [
        0x36, 0x01, 0x15, 0xCD, 0x5B, 0x07, 0x05, 0x00, 0x07, 0x00, 0x00, 0x00, 0x0C, 0x00, 0xD7,
        0x08, 0x00, 0x00, 0x09, 0x06,
    ];

    #[test]
    fn decodes_every_field() {
        let advert = Advertisement::decode(&SAMPLE).unwrap();
        assert_eq!(
            advert,
            Advertisement {
                model: Model::One35V2,
                serial: 123_456_789,
                variant: 5,
                film_type_id: 7,
                shots_remaining: 12,
                battery_percent: 87,
                charging: true,
                wound: true,
                firmware: Firmware {
                    major: 0,
                    minor: 9,
                    patch: 6
                },
            }
        );
        assert_eq!(advert.firmware.to_string(), "0.9.6");
    }

    #[test]
    fn needs_twenty_bytes_and_ignores_more() {
        assert_eq!(Advertisement::decode(&SAMPLE[..19]), None);
        let mut longer = SAMPLE.to_vec();
        longer.push(0xFF);
        assert_eq!(
            Advertisement::decode(&longer),
            Advertisement::decode(&SAMPLE)
        );
    }

    #[test]
    fn separates_battery_and_charger_and_ignores_other_flags() {
        let mut data = SAMPLE;
        data[14] = 0x7F;
        data[15] = 0xF7;
        let advert = Advertisement::decode(&data).unwrap();
        assert_eq!(
            (advert.battery_percent, advert.charging, advert.wound),
            (100, false, false)
        );
    }

    #[test]
    fn names_the_known_models() {
        let model = |id: u16| {
            let mut data = SAMPLE;
            data[..2].copy_from_slice(&id.to_le_bytes());
            Advertisement::decode(&data).unwrap().model
        };
        assert_eq!(model(309), Model::One35);
        assert_eq!(model(311), Model::Other(311));
    }

    proptest! {
        #[test]
        fn any_bytes_are_safe(data in prop::collection::vec(any::<u8>(), 0..40)) {
            let advert = Advertisement::decode(&data);
            prop_assert_eq!(advert.is_some(), data.len() >= 20);
            prop_assert!(advert.is_none_or(|a| a.battery_percent <= 100));
        }
    }
}
