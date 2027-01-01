//! Everything for a real camera.

use std::sync::Arc;

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::random_tokens::RandomTokens;
use flashback_core::app::CameraServices;
use flashback_core::protocol::gatt::ACCESS_POINT_ADDRESS;
use flashback_core::protocol::http::{CAMERA_PATH, CameraInfo};
use flashback_platform_ios::bluetooth::IosBluetooth;
use flashback_platform_ios::keychain::{KeychainNetworks, KeychainToken};
use flashback_platform_ios::patient_web::PatientWeb;
use flashback_platform_ios::wifi::ManualWifi;
use flashback_ports::camera::CameraWeb as _;
use flashback_ports::clock::Clock;

pub fn camera_services(clock: Arc<dyn Clock>) -> CameraServices {
    CameraServices {
        bluetooth: Arc::new(IosBluetooth::default()),
        web: Arc::new(PatientWeb::new(HttpCamera::new())),
        wifi: Some(Arc::new(ManualWifi::new(camera_answers))),
        clock,
        tokens: Arc::new(KeychainToken),
        new_tokens: Arc::new(RandomTokens),
        networks: Arc::new(KeychainNetworks),
    }
}

/// Whether the iPhone is in the network that the camera opens.
fn camera_answers() -> bool {
    let answer = HttpCamera::new().get(ACCESS_POINT_ADDRESS, CAMERA_PATH);
    answer.is_ok_and(|body| CameraInfo::parse(&body).is_ok())
}
