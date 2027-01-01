//! The few parts of EXIF metadata that change when a photo is developed.

use flashback_ports::datetime::LocalDateTime;

const ORIENTATION: u16 = 0x0112;
/// Position of a second directory with details about the photo.
const DETAILS: u16 = 0x8769;
/// `yyyy:mm:dd hh:mm:ss`, in the second directory.
const TAKEN: u16 = 0x9003;
/// The same format, in the main directory.
const CHANGED: u16 = 0x0132;
/// Width and height, in the second directory.
const SIDES: [u16; 2] = [0xa002, 0xa003];
/// The type of a number with 32 bits.
const LONG: u16 = 4;

/// A block of metadata, without the leading `Exif\0\0`.
pub struct Exif {
    data: Vec<u8>,
    big_endian: bool,
    /// Position of the first entry of the main directory.
    entries: usize,
    count: usize,
}

impl Exif {
    /// `None` if the block has no readable main directory.
    pub fn parse(data: Vec<u8>) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            b"MM\0*" => true,
            b"II*\0" => false,
            _ => return None,
        };
        let mut exif = Self {
            data,
            big_endian,
            entries: 0,
            count: 0,
        };
        let directory = usize::try_from(exif.u32_at(4)?).ok()?;
        exif.count = usize::from(exif.u16_at(directory)?);
        exif.entries = directory + 2;
        // The link to the next directory follows the 12-byte entries.
        exif.u32_at(exif.entries + exif.count * 12)?;
        Some(exif)
    }

    /// 1 for upright, up to 8. Anything else counts as upright.
    pub fn orientation(&self) -> u16 {
        self.orientation_entry()
            .and_then(|entry| self.u16_at(entry + 8))
            .filter(|value| (1..=8).contains(value))
            .unwrap_or(1)
    }

    /// Marks the photo as upright, notes its new size and removes the link to
    /// the small preview, which would still show the undeveloped colours.
    pub fn describe_new_photo(&mut self, size: (u32, u32)) {
        if let Some(entry) = self.orientation_entry() {
            self.write_u16(entry + 8, 1);
        }
        if let Some((directory, count)) = self.details() {
            for (tag, side) in SIDES.into_iter().zip([size.0, size.1]) {
                let Some(entry) = self.entry(directory, count, tag) else {
                    continue;
                };
                if self.u16_at(entry + 2) == Some(LONG) {
                    self.write_u32(entry + 8, side);
                } else if let Ok(side) = u16::try_from(side) {
                    self.write_u16(entry + 8, side);
                }
            }
        }
        let link = self.entries + self.count * 12;
        self.data[link..link + 4].fill(0);
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// When the photo was taken, or else when the file was written.
    pub fn taken(&self) -> Option<LocalDateTime> {
        let details = || {
            let (directory, count) = self.details()?;
            self.date(self.entry(directory, count, TAKEN)?)
        };
        details().or_else(|| self.date(self.entry(self.entries, self.count, CHANGED)?))
    }

    /// The first entry of the second directory, and how many it has.
    fn details(&self) -> Option<(usize, usize)> {
        let link = self.entry(self.entries, self.count, DETAILS)?;
        let directory = usize::try_from(self.u32_at(link + 8)?).ok()?;
        Some((directory + 2, usize::from(self.u16_at(directory)?)))
    }

    fn date(&self, entry: usize) -> Option<LocalDateTime> {
        let start = usize::try_from(self.u32_at(entry + 8)?).ok()?;
        let text = std::str::from_utf8(self.data.get(start..)?.get(..19)?).ok()?;
        let (date, time) = text.split_once(' ')?;
        let date = LocalDateTime::parse(&format!("{}T{time}.000", date.replace(':', "-"))).ok()?;
        // Cameras without a clock write zeros.
        (date.date().0 > 0).then_some(date)
    }

    fn orientation_entry(&self) -> Option<usize> {
        self.entry(self.entries, self.count, ORIENTATION)
    }

    /// Finds a value in a directory.
    fn entry(&self, first: usize, count: usize, tag: u16) -> Option<usize> {
        (0..count)
            .map(|index| first + index * 12)
            .find(|entry| self.u16_at(*entry) == Some(tag))
    }

    fn write_u16(&mut self, at: usize, value: u16) {
        let bytes = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        if let Some(place) = self.data.get_mut(at..at + 2) {
            place.copy_from_slice(&bytes);
        }
    }

    fn write_u32(&mut self, at: usize, value: u32) {
        let bytes = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        if let Some(place) = self.data.get_mut(at..at + 4) {
            place.copy_from_slice(&bytes);
        }
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One entry, the orientation, and a link to a second directory.
    fn sample(big_endian: bool, orientation: u16) -> Vec<u8> {
        let short = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let long = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let mut data = if big_endian {
            b"MM\0*".to_vec()
        } else {
            b"II*\0".to_vec()
        };
        data.extend(long(8));
        data.extend(short(1));
        data.extend([short(ORIENTATION), short(3)].concat());
        data.extend(long(1));
        data.extend([short(orientation), short(0)].concat());
        data.extend(long(26));
        data
    }

    #[test]
    fn reads_and_resets_the_orientation() {
        for big_endian in [false, true] {
            let mut exif = Exif::parse(sample(big_endian, 6)).unwrap();
            assert_eq!(exif.orientation(), 6);
            exif.describe_new_photo((3, 2));
            assert_eq!(exif.orientation(), 1);
            assert!(
                exif.as_bytes().ends_with(&[0; 4]),
                "the preview is still linked"
            );
        }
    }

    /// A main directory with the time of the file and a link to the details.
    fn dated(taken: &[u8; 20], changed: &[u8; 20]) -> Exif {
        let entry = |tag: u16, kind: u16, count: u32, value: u32| {
            let numbers = [count.to_be_bytes(), value.to_be_bytes()].concat();
            [[tag.to_be_bytes(), kind.to_be_bytes()].concat(), numbers].concat()
        };
        let data = [
            b"MM\0*\0\0\0\x08\0\x02".to_vec(),
            entry(CHANGED, 2, 20, 56),
            entry(DETAILS, 4, 1, 38),
            vec![0; 4],
            vec![0, 1],
            entry(TAKEN, 2, 20, 76),
            vec![0; 4],
            changed.to_vec(),
            taken.to_vec(),
        ];
        Exif::parse(data.concat()).unwrap()
    }

    #[test]
    fn finds_the_date() {
        let (good, later) = (b"2026:08:11 21:13:41\0", b"2027:01:02 03:04:05\0");
        let taken = |exif: Exif| exif.taken().map(|date| date.as_str().to_owned());
        let expected = |text: &str| Some(text.to_owned());
        assert_eq!(
            taken(dated(good, later)),
            expected("2026-08-11T21:13:41.000")
        );
        for bad in [
            b"0000:00:00 00:00:00\0",
            b"                   \0",
            &[0xFF; 20],
        ] {
            assert_eq!(
                taken(dated(bad, later)),
                expected("2027-01-02T03:04:05.000")
            );
            assert_eq!(taken(dated(bad, bad)), None);
        }
        assert_eq!(taken(Exif::parse(sample(true, 1)).unwrap()), None);
    }

    #[test]
    fn notes_the_new_size() {
        let entry = |tag: u16, kind: u16, value: [u8; 4]| {
            let head = [tag.to_be_bytes(), kind.to_be_bytes()].concat();
            [head, 1u32.to_be_bytes().to_vec(), value.to_vec()].concat()
        };
        let data = [
            b"MM\0*\0\0\0\x08\0\x01".to_vec(),
            entry(DETAILS, LONG, 26u32.to_be_bytes()),
            vec![0; 4],
            vec![0, 2],
            entry(SIDES[0], LONG, 4144u32.to_be_bytes()),
            entry(SIDES[1], 3, [0x0c, 0x10, 0, 0]),
            vec![0; 4],
        ];
        let mut exif = Exif::parse(data.concat()).unwrap();
        exif.describe_new_photo((70_000, 1000));
        assert_eq!(exif.u32_at(28 + 8), Some(70_000));
        assert_eq!(exif.u16_at(28 + 12 + 8), Some(1000));
    }

    #[test]
    fn odd_data_is_harmless() {
        assert_eq!(Exif::parse(sample(false, 9)).unwrap().orientation(), 1);
        let good = sample(false, 6);
        for length in 0..good.len() {
            assert!(Exif::parse(good[..length].to_vec()).is_none(), "{length}");
        }
        assert!(Exif::parse(b"II*\0\xFF\xFF\xFF\xFF".to_vec()).is_none());
    }
}
