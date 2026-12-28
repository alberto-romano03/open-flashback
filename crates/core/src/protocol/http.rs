//! Replies of the camera's web server.

use serde_json::{Map, Value};

/// Camera details; also used to check that the camera is reachable.
pub const CAMERA_PATH: &str = "/camera";
/// Roll details. Failure is tolerated.
pub const PARAMS_PATH: &str = "/params";
/// Tells the camera that the session is over. The official app sends it before
/// it disconnects, whether photos were deleted or not.
pub const TERMINATE_PATH: &str = "/terminate";

/// The camera sent something that is not the expected JSON.
#[derive(Debug, thiserror::Error)]
pub enum ReplyError {
    #[error("the camera sent an unreadable reply: {0}")]
    NotJson(#[from] serde_json::Error),
    #[error("the camera sent an unexpected reply")]
    NotAnObject,
}

/// Reply to [`CAMERA_PATH`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraInfo {
    pub model_id: Option<i64>,
    pub variant_id: Option<i64>,
    pub serial_number: String,
    pub hardware_revision: Option<String>,
    pub firmware_version: String,
}

impl CameraInfo {
    pub fn parse(body: &[u8]) -> Result<Self, ReplyError> {
        let reply = object(body)?;
        Ok(Self {
            model_id: integer(&reply, "modelId"),
            variant_id: integer(&reply, "variantId"),
            serial_number: text(&reply, "serialNumber").unwrap_or_else(|| "unknown".to_owned()),
            hardware_revision: text(&reply, "hardwareRevision"),
            firmware_version: text(&reply, "firmwareVersion").unwrap_or_else(|| "?".to_owned()),
        })
    }
}

/// Reply to [`PARAMS_PATH`]: the film in the camera.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollParams {
    pub film_type_id: Option<i64>,
    pub film_type_name: Option<String>,
    pub length: Option<i64>,
    pub captured_media: Option<i64>,
}

impl RollParams {
    pub fn parse(body: &[u8]) -> Result<Self, ReplyError> {
        let reply = object(body)?;
        Ok(Self {
            film_type_id: integer(&reply, "film_type_id"),
            film_type_name: text(&reply, "film_type_name"),
            length: integer(&reply, "length"),
            captured_media: integer(&reply, "captured_media"),
        })
    }
}

/// One line of a folder listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_folder: bool,
    /// In bytes, if the camera says so.
    pub size: Option<u64>,
}

/// Reads `{"c": {"<name>": {"t": "f" or "d", "s": <bytes>}}}`, keeping the
/// camera's order. A reply without contents is an empty folder.
pub fn parse_listing(body: &[u8]) -> Result<Vec<Entry>, ReplyError> {
    let mut reply = object(body)?;
    let Some(Value::Object(contents)) = reply.remove("c") else {
        return Ok(Vec::new());
    };
    Ok(contents
        .into_iter()
        .map(|(name, details)| Entry {
            name,
            is_folder: details["t"] == "d",
            size: details["s"].as_u64(),
        })
        .collect())
}

fn object(body: &[u8]) -> Result<Map<String, Value>, ReplyError> {
    match serde_json::from_slice(body)? {
        Value::Object(map) => Ok(map),
        _ => Err(ReplyError::NotAnObject),
    }
}

/// Numbers may arrive as text.
fn integer(reply: &Map<String, Value>, key: &str) -> Option<i64> {
    match reply.get(key)? {
        Value::String(text) => text.trim().parse().ok(),
        value => value.as_i64(),
    }
}

/// Text may arrive as a number.
fn text(reply: &Map<String, Value>, key: &str) -> Option<String> {
    match reply.get(key)? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        value => Some(value.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn camera_info_accepts_numbers_and_text() {
        let info = CameraInfo::parse(
            br#"{"modelId":"310","variantId":5,"serialNumber":123456789,"firmwareVersion":"0.9.6"}"#,
        )
        .unwrap();
        assert_eq!((info.model_id, info.variant_id), (Some(310), Some(5)));
        assert_eq!(info.serial_number, "123456789");
        assert_eq!(info.hardware_revision, None);
        assert_eq!(info.firmware_version, "0.9.6");
    }

    #[test]
    fn camera_info_has_the_flutter_defaults() {
        let info = CameraInfo::parse(b"{}").unwrap();
        assert_eq!(
            (&info.serial_number[..], &info.firmware_version[..]),
            ("unknown", "?")
        );
    }

    #[test]
    fn roll_params() {
        let params = RollParams::parse(
            br##"{"film_type_id":5,"film_type_name":"#flashbackgold","length":"27","captured_media":null,"frame_odometer":661}"##,
        )
        .unwrap();
        assert_eq!(params.film_type_id, Some(5));
        assert_eq!(params.film_type_name.as_deref(), Some("#flashbackgold"));
        assert_eq!((params.length, params.captured_media), (Some(27), None));
    }

    #[test]
    fn listing_keeps_the_order_of_the_camera() {
        let entries = parse_listing(
            br#"{"c":{"b.dng":{"t":"f","s":15997888},"UNPROCESSED_JPG":{"t":"d"},"a.dng":{"t":"f"}}}"#,
        )
        .unwrap();
        let entry = |name: &str, is_folder, size| Entry {
            name: name.to_owned(),
            is_folder,
            size,
        };
        assert_eq!(
            entries,
            [
                entry("b.dng", false, Some(15_997_888)),
                entry("UNPROCESSED_JPG", true, None),
                entry("a.dng", false, None),
            ]
        );
    }

    #[test]
    fn odd_listings() {
        assert_eq!(parse_listing(b"{}").unwrap(), []);
        assert_eq!(parse_listing(br#"{"c":"nope"}"#).unwrap(), []);
        let odd = parse_listing(br#"{"c":{"x":5,"y":{"t":"f","s":-1}}}"#).unwrap();
        assert!(odd.iter().all(|e| !e.is_folder && e.size.is_none()));
        assert!(matches!(parse_listing(b"[]"), Err(ReplyError::NotAnObject)));
        assert!(matches!(
            parse_listing(b"<html>"),
            Err(ReplyError::NotJson(_))
        ));
    }

    proptest! {
        #[test]
        fn any_reply_is_safe(body in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = CameraInfo::parse(&body);
            let _ = RollParams::parse(&body);
            let _ = parse_listing(&body);
        }
    }
}
