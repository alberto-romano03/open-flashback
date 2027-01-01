//! Rules of the roll library.

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::Edits;
use flashback_ports::library::{Frame, Roll, RollId};
use indexmap::IndexMap;
use serde_json::Map;

use crate::protocol::http::{CameraInfo, RollParams};
use crate::protocol::media::{MediaKind, RemoteFile, frame_key, local_name};

/// How long a roll of the film mode waits, in seconds. Like in the official app.
pub const DEVELOPING_TIME: u64 = 24 * HOUR;
const HOUR: u64 = 60 * 60;

/// The folder for photos downloaded from this camera on this day.
pub fn roll_id(serial: &str, created_at: &LocalDateTime) -> Option<RollId> {
    let (year, month, day) = created_at.date();
    let serial = local_name(serial)?;
    RollId::new(&format!("roll-{year:04}-{month:02}-{day:02}-{serial}"))
}

/// The same as the Flutter app and version 1.0.0 named it.
pub fn older_roll_id(serial: &str, created_at: &LocalDateTime) -> Option<RollId> {
    let (year, month, day) = created_at.date();
    RollId::new(&format!("{}_{year}{month:02}{day:02}", local_name(serial)?))
}

/// An empty roll for a new transfer.
pub fn new_roll(info: &CameraInfo, params: &RollParams, created_at: LocalDateTime) -> Roll {
    Roll {
        serial: info.serial_number.clone(),
        created_at,
        name: None,
        film_type_id: params.film_type_id,
        film_type_name: params.film_type_name.clone(),
        length: params.length,
        captured_media: params.captured_media,
        developed: false,
        developed_film: None,
        developed_film_label: None,
        developed_date_stamp: None,
        ready_at: None,
        frames: Vec::new(),
        extra: Map::new(),
    }
}

/// Notes the result of one download in the roll.
///
/// A second transfer on the same day continues the same roll. Nothing already
/// recorded is lost: earlier photos, developed versions and the roll's name
/// stay, and a failed download never hides a copy that is already here.
pub fn record_download(roll: &mut Roll, file: &RemoteFile, downloaded: bool) {
    let key = frame_key(&file.name);
    let same_photo = |frame: &Frame| {
        [&frame.dng_name, &frame.jpg_name]
            .iter()
            .any(|name| !name.is_empty() && frame_key(name) == key)
    };
    let position = roll.frames.iter().position(same_photo).unwrap_or_else(|| {
        let index = roll
            .frames
            .iter()
            .map(|frame| frame.index)
            .max()
            .map_or(0, |last| last + 1);
        roll.frames.push(empty_frame(index));
        roll.frames.len() - 1
    });
    let frame = &mut roll.frames[position];

    match file.kind {
        MediaKind::Raw => {
            if downloaded || !frame.dng_downloaded {
                frame.dng_name = file.name.clone();
                frame.dng_size = file.size.and_then(|size| i64::try_from(size).ok());
            }
            frame.dng_downloaded |= downloaded;
        }
        MediaKind::Jpg => {
            if downloaded || !frame.jpg_downloaded {
                frame.jpg_name = file.name.clone();
            }
            frame.jpg_downloaded |= downloaded;
        }
    }

    // New photos send a developed roll back to the Lab.
    if frame.jpg_downloaded && frame.developed.is_empty() {
        roll.developed = false;
    }
}

/// Lets a roll wait that just got photos in the film mode.
pub fn start_waiting(roll: &mut Roll, now: u64) {
    roll.ready_at = Some(now + DEVELOPING_TIME);
}

fn seconds_left(roll: &Roll, now: u64) -> Option<u64> {
    if roll.developed {
        return None;
    }
    let left = roll.ready_at?.checked_sub(now)?;
    // A longer time means that the clock was wrong. Nobody should wait for it.
    (1..=DEVELOPING_TIME).contains(&left).then_some(left)
}

/// Whole hours until the roll can be developed, rounded up. `None` if it does
/// not have to wait.
pub fn hours_left(roll: &Roll, now: u64) -> Option<u8> {
    u8::try_from(seconds_left(roll, now)?.div_ceil(HOUR)).ok()
}

/// When [`hours_left`] will be another number.
pub fn next_change(roll: &Roll, now: u64) -> Option<u64> {
    let left = seconds_left(roll, now)?;
    Some(now + left - (left - 1) / HOUR * HOUR)
}

fn empty_frame(index: i64) -> Frame {
    Frame {
        index,
        dng_name: String::new(),
        dng_size: None,
        dng_downloaded: false,
        jpg_name: String::new(),
        jpg_downloaded: false,
        developed: IndexMap::new(),
        edits: Edits::default(),
        extra: Map::new(),
    }
}

/// The name of a roll that the user has not named.
pub fn default_title(roll: &Roll) -> String {
    format!("#roll-{}", roll.serial)
}

/// The name to show: the user's, or else one with the serial number.
pub fn title(roll: &Roll) -> String {
    let name = roll.name.as_deref().unwrap_or_default().trim();
    if name.is_empty() {
        default_title(roll)
    } else {
        name.to_owned()
    }
}

/// The folder name for an export: letters, digits, `_` and `-` only, so it
/// works everywhere.
pub fn export_name(roll: &Roll) -> String {
    let safe = |text: &str| -> String {
        let kept = |c: &char| c.is_ascii_alphanumeric() || " _-".contains(*c);
        text.trim()
            .chars()
            .filter(kept)
            .collect::<String>()
            .trim()
            .replace(' ', "_")
    };
    let name = safe(roll.name.as_deref().unwrap_or_default());
    // Nothing is left of a name like "夏" or "!!!".
    if name.is_empty() {
        format!("SN{}", safe(&roll.serial))
    } else {
        name
    }
}

/// Changes the shown name. An empty one brings back the serial number. The
/// folder keeps its name.
pub fn rename(roll: &mut Roll, name: &str) {
    let name = name.trim();
    roll.name = (!name.is_empty()).then(|| name.to_owned());
}

/// Newest first.
pub fn sort_newest_first(rolls: &mut [(RollId, Roll)]) {
    rolls.sort_by(|(_, a), (_, b)| b.created_at.cmp(&a.created_at));
}

/// A date to show. The frontend knows the names of days and months.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    /// 0 is Sunday.
    pub weekday: u8,
    pub day: u8,
    /// 1 is January.
    pub month: u8,
    pub year: u16,
}

impl Day {
    pub fn of(date: &LocalDateTime) -> Self {
        // Sakamoto's method; January and February count as part of the year before.
        const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];

        let (year, month, day) = date.date();
        // 400 years are a whole number of weeks, and adding them avoids year -1.
        let y = u32::from(year) + 400 - u32::from(month < 3);
        let shift = SHIFT[usize::from(month) - 1];
        Self {
            weekday: ((y + y / 4 - y / 100 + y / 400 + shift + u32::from(day)) % 7) as u8,
            day,
            month,
            year,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> LocalDateTime {
        LocalDateTime::parse(text).unwrap()
    }

    fn roll() -> Roll {
        let info = CameraInfo::parse(br#"{"serialNumber":"123456789"}"#).unwrap();
        let params = RollParams {
            film_type_id: Some(5),
            ..RollParams::default()
        };
        new_roll(&info, &params, at("2026-08-12T12:15:27.427952"))
    }

    fn raw(name: &str) -> RemoteFile {
        RemoteFile {
            kind: MediaKind::Raw,
            name: name.to_owned(),
            size: Some(100),
        }
    }

    fn jpg(name: &str) -> RemoteFile {
        RemoteFile {
            kind: MediaKind::Jpg,
            name: name.to_owned(),
            size: None,
        }
    }

    #[test]
    fn folder_names_have_the_date_and_the_camera() {
        let id = |serial| roll_id(serial, &at("2026-08-02T00:00:00"));
        let name = |serial| id(serial).unwrap().to_string();
        assert_eq!(name("123456789"), "roll-2026-08-02-123456789");
        assert_eq!(name("../evil"), "roll-2026-08-02-.._evil");
        assert_eq!(id(""), None);
        let older = older_roll_id("123456789", &at("2026-08-02T00:00:00"));
        assert_eq!(older.unwrap().as_str(), "123456789_20260802");
    }

    #[test]
    fn raw_and_jpg_become_one_frame() {
        let mut roll = roll();
        record_download(&mut roll, &raw("SN_1.dng"), true);
        record_download(&mut roll, &raw("SN_2.dng"), false);
        record_download(&mut roll, &jpg("SN_1.JPG"), true);
        record_download(&mut roll, &jpg("SN_3.JPG"), true);

        let summary: Vec<_> = roll
            .frames
            .iter()
            .map(|f| {
                (
                    f.index,
                    &f.dng_name[..],
                    f.dng_downloaded,
                    &f.jpg_name[..],
                    f.jpg_downloaded,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (0, "SN_1.dng", true, "SN_1.JPG", true),
                (1, "SN_2.dng", false, "", false),
                (2, "", false, "SN_3.JPG", true),
            ]
        );
        assert_eq!(roll.frames[0].dng_size, Some(100));
    }

    #[test]
    fn names_for_exports() {
        let name = |name: Option<&str>| {
            let mut roll = roll();
            roll.name = name.map(str::to_owned);
            export_name(&roll)
        };
        let serial = format!("SN{}", roll().serial);
        assert_eq!(name(Some(" My trip: day 2 ")), "My_trip_day_2");
        assert_eq!(name(None), serial);
        // The Flutter app had a bug here: this was an empty name.
        assert_eq!(name(Some("夏休み")), serial);
        assert_eq!(name(Some("../..")), serial);
    }

    /// The Flutter app had a bug here: it used to forget everything from before.
    #[test]
    fn a_second_transfer_adds_to_the_roll() {
        let mut roll = roll();
        record_download(&mut roll, &jpg("SN_1.JPG"), true);
        roll.frames[0]
            .developed
            .insert("flashbackgold".to_owned(), "dev/SN_1.jpg".to_owned());
        roll.developed = true;
        rename(&mut roll, "Summer");

        record_download(&mut roll, &jpg("SN_2.JPG"), true);

        assert_eq!(roll.frames.len(), 2);
        assert_eq!(roll.frames[1].index, 1);
        assert_eq!(roll.frames[0].developed["flashbackgold"], "dev/SN_1.jpg");
        assert_eq!(title(&roll), "Summer");
        assert!(!roll.developed, "the new photo still has to be developed");
    }

    #[test]
    fn downloading_the_same_photo_again_changes_nothing() {
        let mut roll = roll();
        record_download(&mut roll, &raw("SN_1.dng"), true);
        record_download(&mut roll, &jpg("SN_1.JPG"), true);
        roll.frames[0]
            .developed
            .insert("flashbackgold".to_owned(), "dev/SN_1.jpg".to_owned());
        roll.developed = true;
        let before = roll.clone();

        for downloaded in [true, false] {
            record_download(&mut roll, &raw("SN_1.dng"), downloaded);
            record_download(&mut roll, &jpg("SN_1.JPG"), downloaded);
            assert_eq!(roll, before);
        }
    }

    #[test]
    fn a_failed_photo_succeeds_on_the_next_try() {
        let mut roll = roll();
        record_download(&mut roll, &jpg("SN_1.JPG"), false);
        assert!(!roll.frames[0].jpg_downloaded);
        record_download(&mut roll, &jpg("SN_1.JPG"), true);
        assert!(roll.frames[0].jpg_downloaded);
        assert_eq!(roll.frames.len(), 1);
    }

    #[test]
    fn names() {
        let mut roll = roll();
        assert_eq!(title(&roll), "#roll-123456789");
        rename(&mut roll, "  Estate  ");
        assert_eq!(
            (&*title(&roll), roll.name.as_deref()),
            ("Estate", Some("Estate"))
        );
        rename(&mut roll, "   ");
        assert_eq!(
            (&*title(&roll), roll.name.as_deref()),
            ("#roll-123456789", None)
        );
    }

    #[test]
    fn newest_roll_comes_first() {
        let mut rolls: Vec<_> = [
            "2026-08-12T10:00:00",
            "2026-08-12T10:00:00.5",
            "2025-01-01T00:00:00",
        ]
        .iter()
        .enumerate()
        .map(|(i, date)| {
            (
                RollId::new(&i.to_string()).unwrap(),
                Roll {
                    created_at: at(date),
                    ..roll()
                },
            )
        })
        .collect();
        sort_newest_first(&mut rolls);
        let order: Vec<_> = rolls.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(order, ["1", "0", "2"]);
    }

    #[test]
    fn a_roll_of_the_film_mode_waits_a_day() {
        let mut roll = roll();
        assert_eq!((hours_left(&roll, 0), next_change(&roll, 0)), (None, None));
        start_waiting(&mut roll, 1000);
        let left = |now| (hours_left(&roll, now), next_change(&roll, now));
        assert_eq!(left(1000), (Some(24), Some(1000 + HOUR)));
        assert_eq!(left(1000 + HOUR - 1), (Some(24), Some(1000 + HOUR)));
        assert_eq!(left(1000 + HOUR), (Some(23), Some(1000 + 2 * HOUR)));
        let end = 1000 + DEVELOPING_TIME;
        assert_eq!(left(end - 1), (Some(1), Some(end)));
        assert_eq!(left(end), (None, None));
        assert_eq!(left(end + 1), (None, None));
        assert_eq!(left(999), (None, None), "the clock was set back");
        roll.developed = true;
        assert_eq!(hours_left(&roll, 1000), None);
    }

    #[test]
    fn dates() {
        let day = |date| {
            let day = Day::of(&at(date));
            (day.weekday, day.day, day.month, day.year)
        };
        assert_eq!(day("2026-08-12T12:00:00"), (3, 12, 8, 2026));
        assert_eq!(day("2024-02-29T00:00:00"), (4, 29, 2, 2024));
        assert_eq!(day("2000-01-01T00:00:00"), (6, 1, 1, 2000));
        assert_eq!(day("2026-12-27T00:00:00"), (0, 27, 12, 2026));
        // Year 0 follows the same 400-year cycle as 2000.
        assert_eq!(day("0000-01-01T00:00:00"), (6, 1, 1, 0));
    }
}
