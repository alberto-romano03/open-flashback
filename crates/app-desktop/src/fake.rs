//! Lets people try the app without a camera: `--fake-camera`, or
//! `--fake-camera=one75` for the ONE75. `--fake-camera=one75-black` is the
//! other colour. A phone takes no arguments, so there the name can be given
//! while building, as `OPENFLASHBACK_FAKE_CAMERA`.
//!
//! The camera belongs to the first key it sees. After a new key was made on
//! the Settings page it refuses, like a real one, until the app starts again.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::fake::{
    Behaviour, FakeCamera, FakeFile, FakeTokens, MemoryNetworks, MemoryTokens,
};
use flashback_adapters::jpeg::JpegCodec;
use flashback_core::app::CameraServices;
use flashback_ports::clock::Clock;
use flashback_ports::image::{ImageCodec as _, Picture};

const PHOTOS: u8 = 6;
const RAW_SIZE: usize = 4 * 1024 * 1024;

pub fn wanted() -> bool {
    std::env::args().any(|argument| argument.starts_with("--fake-camera"))
}

/// The name of another model than the ONE35 V2.
fn model() -> Option<String> {
    std::env::args()
        .find_map(|argument| argument.strip_prefix("--fake-camera=").map(str::to_owned))
        .or_else(|| option_env!("OPENFLASHBACK_FAKE_CAMERA").map(str::to_owned))
}

pub fn camera_services(clock: Arc<dyn Clock>) -> io::Result<CameraServices> {
    let mut behaviour = Behaviour {
        slowness: Duration::from_millis(8),
        rewound_after: Some(Duration::from_secs(5)),
        ..Behaviour::default()
    };
    if let Some(name) = model().filter(|name| name.starts_with("one75")) {
        behaviour.model = 373;
        behaviour.variant = u16::from(name.ends_with("black"));
        behaviour.firmware = (9, 9);
    }
    for number in 1..=PHOTOS {
        let mut raw = vec![number; RAW_SIZE];
        raw[..4].copy_from_slice(b"II*\0");
        let jpg = JpegCodec
            .encode(&picture(number))
            .map_err(io::Error::other)?;
        behaviour.raw.push(file(number, "dng", raw));
        behaviour.jpg.push(file(number, "jpg", jpg));
    }
    let camera = FakeCamera::start(behaviour)?;
    Ok(CameraServices {
        web: Arc::new(HttpCamera::at(camera.address())),
        wifi: Some(Arc::new(camera.clone())),
        bluetooth: Arc::new(camera),
        clock,
        tokens: Arc::new(MemoryTokens::default()),
        new_tokens: Arc::new(FakeTokens::default()),
        networks: Arc::new(MemoryNetworks::default()),
    })
}

fn file(number: u8, kind: &str, bytes: Vec<u8>) -> FakeFile {
    FakeFile {
        name: format!("SN123456789_{number:05}.{kind}"),
        bytes: bytes.into(),
    }
}

/// Coloured gradients, different for every photo.
fn picture(number: u8) -> Picture {
    let (width, height) = (1600, 1200);
    let mut rgb = Vec::with_capacity(3 * width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let (across, down) = ((x * 255 / width) as u8, (y * 255 / height) as u8);
            rgb.extend([across, down, number * 40]);
        }
    }
    Picture { width, height, rgb }
}
