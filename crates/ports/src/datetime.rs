//! Local date and time as stored in `roll.json`.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// A local wall-clock time without a zone.
///
/// The Flutter app writes `2026-08-12T12:15:27.427952`. The original text is
/// kept, so a loaded value is always saved back unchanged.
#[derive(Debug, Clone)]
pub struct LocalDateTime {
    text: String,
    parts: Parts,
}

/// From March of the year 0 to January 1970.
const DAYS_BEFORE_1970: i64 = 719_468;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Parts {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    micros: u32,
}

/// The text or the numbers are not a valid date and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a valid date and time")]
pub struct InvalidDateTime;

impl LocalDateTime {
    /// Builds a value from its parts, in the format the Flutter app writes.
    pub fn new(
        (year, month, day): (u16, u8, u8),
        (hour, minute, second): (u8, u8, u8),
        micros: u32,
    ) -> Result<Self, InvalidDateTime> {
        let parts = Parts {
            year,
            month,
            day,
            hour,
            minute,
            second,
            micros,
        }
        .checked()?;
        // Dart leaves out the microseconds when they are zero.
        let fraction = if micros.is_multiple_of(1000) {
            format!("{:03}", micros / 1000)
        } else {
            format!("{micros:06}")
        };
        let text =
            format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction}");
        Ok(Self { text, parts })
    }

    /// Reads `yyyy-mm-dd`, `T` or a space, `hh:mm:ss` and an optional
    /// fraction. A zone at the end is kept in the text but otherwise ignored:
    /// the Flutter app never writes one.
    pub fn parse(text: &str) -> Result<Self, InvalidDateTime> {
        let (date, time) = text.split_once(['T', ' ']).ok_or(InvalidDateTime)?;
        let clock = time.split(['Z', '+', '-']).next().unwrap_or_default();
        let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));

        let [year, month, day] = numbers(date, '-', [4, 2, 2])?;
        let [hour, minute, second] = numbers(clock, ':', [2, 2, 2])?;
        if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InvalidDateTime);
        }
        // Six digits exactly: pad on the right, or drop what is finer.
        let micros = fraction
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(6)
            .fold(0, |total, digit| total * 10 + u32::from(digit - b'0'));

        let small = |value: u16| u8::try_from(value).map_err(|_| InvalidDateTime);
        let parts = Parts {
            year,
            month: small(month)?,
            day: small(day)?,
            hour: small(hour)?,
            minute: small(minute)?,
            second: small(second)?,
            micros,
        };
        Ok(Self {
            text: text.to_owned(),
            parts: parts.checked()?,
        })
    }

    /// Year, month (from 1) and day (from 1).
    pub fn date(&self) -> (u16, u8, u8) {
        (self.parts.year, self.parts.month, self.parts.day)
    }

    /// Seconds from the start of 1970 to this moment on the same wall clock.
    /// Earlier moments count as the start.
    pub fn seconds_since_1970(&self) -> u64 {
        let Parts {
            year,
            month,
            day,
            hour,
            minute,
            second,
            ..
        } = self.parts;
        // Years that begin in March have their leap day at the end.
        let (year, month) = match (i64::from(year), i64::from(month)) {
            (year, month @ ..=2) => (year - 1, month + 9),
            (year, month) => (year, month - 3),
        };
        let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        let days = year * 365 + leap_days + (153 * month + 2) / 5 + i64::from(day) - 1;
        let minutes = (days - DAYS_BEFORE_1970) * 1440 + i64::from(hour) * 60 + i64::from(minute);
        u64::try_from(minutes * 60 + i64::from(second)).unwrap_or_default()
    }

    /// Exactly what is stored in the file.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Hash for LocalDateTime {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts.hash(state);
    }
}

impl Parts {
    fn checked(self) -> Result<Self, InvalidDateTime> {
        let leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(InvalidDateTime),
        };
        let valid = (1..=days).contains(&self.day)
            && self.year <= 9999
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
            && self.micros < 1_000_000;
        if valid {
            Ok(self)
        } else {
            Err(InvalidDateTime)
        }
    }
}

fn numbers(text: &str, separator: char, widths: [usize; 3]) -> Result<[u16; 3], InvalidDateTime> {
    let mut fields = text.split(separator);
    let mut result = [0; 3];
    for (value, width) in result.iter_mut().zip(widths) {
        let field = fields.next().ok_or(InvalidDateTime)?;
        if field.len() != width || !field.bytes().all(|b| b.is_ascii_digit()) {
            return Err(InvalidDateTime);
        }
        *value = field.parse().map_err(|_| InvalidDateTime)?;
    }
    if fields.next().is_some() {
        Err(InvalidDateTime)
    } else {
        Ok(result)
    }
}

/// Two values are equal when they name the same moment, however it is written.
impl PartialEq for LocalDateTime {
    fn eq(&self, other: &Self) -> bool {
        self.parts == other.parts
    }
}

impl Eq for LocalDateTime {}

impl Ord for LocalDateTime {
    fn cmp(&self, other: &Self) -> Ordering {
        self.parts.cmp(&other.parts)
    }
}

impl PartialOrd for LocalDateTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for LocalDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Serialize for LocalDateTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for LocalDateTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_same_text_as_dart() {
        let text = |micros| {
            LocalDateTime::new((2026, 8, 2), (9, 5, 7), micros)
                .unwrap()
                .as_str()
                .to_owned()
        };
        assert_eq!(text(427_952), "2026-08-02T09:05:07.427952");
        assert_eq!(text(427_000), "2026-08-02T09:05:07.427");
        assert_eq!(text(0), "2026-08-02T09:05:07.000");
    }

    #[test]
    fn keeps_the_original_text() {
        for text in [
            "2026-08-12T12:15:27.427952",
            "2026-08-12T12:15:27",
            "2026-08-12 12:15:27.5",
            "2026-08-12T12:15:27.123456789",
            "2026-08-12T12:15:27.000Z",
            "2026-08-12T12:15:27+02:00",
        ] {
            assert_eq!(LocalDateTime::parse(text).unwrap().as_str(), text);
        }
    }

    #[test]
    fn sorts_by_moment_not_by_text() {
        let at = |text| LocalDateTime::parse(text).unwrap();
        assert!(at("2026-08-12T12:15:27.5") > at("2026-08-12T12:15:27.427952"));
        assert!(at("2025-12-31T23:59:59") < at("2026-01-01T00:00:00"));
        assert_eq!(at("2026-08-12T12:15:27"), at("2026-08-12 12:15:27.000"));
    }

    #[test]
    fn counts_the_seconds_since_1970() {
        for (text, seconds) in [
            ("1970-01-01T00:00:00", 0),
            ("2026-08-15T12:00:00.9", 1_786_795_200),
            ("2026-12-30T19:30:05", 1_798_659_005),
            ("2028-02-29T23:59:59", 1_835_481_599),
            ("2100-03-01T00:00:00", 4_107_542_400),
            ("1969-12-31T23:59:59", 0),
            ("0000-01-01T00:00:00", 0),
        ] {
            let moment = LocalDateTime::parse(text).unwrap();
            assert_eq!(moment.seconds_since_1970(), seconds, "{text}");
        }
    }

    #[test]
    fn rejects_what_is_not_a_date() {
        for text in [
            "",
            "yesterday",
            "2026-08-12",
            "2026-13-01T00:00:00",
            "2026-02-29T00:00:00",
            "2026-08-00T00:00:00",
            "2026-08-12T24:00:00",
            "2026-08-12T12:15",
            "2026-08-12T12:15:27.",
            "2026-08-12T12:15:27.x",
            "+026-08-12T12:15:27",
        ] {
            assert_eq!(
                LocalDateTime::parse(text).unwrap_err(),
                InvalidDateTime,
                "{text}"
            );
        }
        assert!(LocalDateTime::parse("2028-02-29T00:00:00").is_ok());
    }
}
