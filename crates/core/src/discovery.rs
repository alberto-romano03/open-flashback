//! The cameras nearby, from what they advertise.

use std::time::Duration;

use flashback_ports::camera::{DeviceId, Sighting};

use crate::protocol::advert::Advertisement;

/// A camera that was silent for this long is gone.
const GONE_AFTER: Duration = Duration::from_secs(8);
/// Cameras advertise many times a second. If only the signal changes, this is
/// often enough to show it.
const SIGNAL_EVERY: Duration = Duration::from_secs(2);

/// A camera nearby.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub device: DeviceId,
    pub state: Advertisement,
    /// In dBm.
    pub signal: i16,
}

/// Keeps the list. All times come from the same clock.
#[derive(Debug, Default)]
pub struct Discovery {
    cameras: Vec<(Camera, Duration)>,
    shown_at: Duration,
}

impl Discovery {
    /// Strongest signal first.
    pub fn cameras(&self) -> Vec<Camera> {
        let mut cameras: Vec<_> = self
            .cameras
            .iter()
            .map(|(camera, _)| camera.clone())
            .collect();
        cameras.sort_by_key(|camera| std::cmp::Reverse(camera.signal));
        cameras
    }

    /// Returns `true` if the list should be shown again.
    pub fn see(&mut self, sighting: Sighting, now: Duration) -> bool {
        let Some(state) = Advertisement::decode(&sighting.data) else {
            return false;
        };
        let new = Camera {
            device: sighting.device,
            state,
            signal: sighting.signal,
        };
        let known = self
            .cameras
            .iter_mut()
            .find(|(camera, _)| camera.device == new.device);
        let changed = match known {
            Some((camera, seen)) => {
                *seen = now;
                let changed = camera.state != new.state;
                *camera = new;
                changed
            }
            None => {
                self.cameras.push((new, now));
                true
            }
        };
        let show = changed || now.saturating_sub(self.shown_at) >= SIGNAL_EVERY;
        if show {
            self.shown_at = now;
        }
        show
    }

    /// Removes cameras that are gone. Returns `true` if there were any.
    pub fn forget_old(&mut self, now: Duration) -> bool {
        let before = self.cameras.len();
        self.cameras
            .retain(|(_, seen)| now.saturating_sub(*seen) < GONE_AFTER);
        self.cameras.len() != before
    }

    /// How long until [`Self::forget_old`] may find something.
    pub fn next_check(&self, now: Duration) -> Option<Duration> {
        let oldest = self.cameras.iter().map(|(_, seen)| *seen).min()?;
        Some((oldest + GONE_AFTER).saturating_sub(now))
    }

    /// Gives all cameras time to report again after a pause.
    pub fn resume(&mut self, now: Duration) {
        for (_, seen) in &mut self.cameras {
            *seen = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sighting(device: &str, battery: u8, signal: i16) -> Sighting {
        let mut data = vec![0; 20];
        data[14] = battery;
        Sighting {
            device: DeviceId(device.to_owned()),
            data,
            signal,
        }
    }

    fn seconds(seconds: f32) -> Duration {
        Duration::from_secs_f32(seconds)
    }

    #[test]
    fn strongest_camera_first() {
        let mut discovery = Discovery::default();
        assert!(discovery.see(sighting("far", 50, -80), seconds(1.0)));
        assert!(discovery.see(sighting("near", 50, -40), seconds(1.0)));
        let names: Vec<_> = discovery
            .cameras()
            .into_iter()
            .map(|c| c.device.0)
            .collect();
        assert_eq!(names, ["near", "far"]);
    }

    #[test]
    fn only_news_is_shown() {
        let mut discovery = Discovery::default();
        assert!(discovery.see(sighting("a", 50, -40), seconds(1.0)));
        assert!(!discovery.see(sighting("a", 50, -44), seconds(1.1)));
        assert!(discovery.see(sighting("a", 49, -44), seconds(1.2)));
        assert!(discovery.see(sighting("a", 49, -48), seconds(3.3)));
        let short = Sighting {
            data: vec![0; 19],
            ..sighting("b", 0, 0)
        };
        assert!(!discovery.see(short, seconds(9.0)), "not a camera");
    }

    #[test]
    fn silent_cameras_disappear() {
        let mut discovery = Discovery::default();
        assert_eq!(discovery.next_check(seconds(0.0)), None);
        discovery.see(sighting("a", 50, -40), seconds(1.0));
        discovery.see(sighting("b", 50, -40), seconds(5.0));
        assert_eq!(discovery.next_check(seconds(6.0)), Some(seconds(3.0)));
        assert!(!discovery.forget_old(seconds(8.9)));
        assert!(discovery.forget_old(seconds(9.0)));
        assert_eq!(discovery.cameras().len(), 1);
        discovery.resume(seconds(60.0));
        assert!(!discovery.forget_old(seconds(67.0)));
    }
}
