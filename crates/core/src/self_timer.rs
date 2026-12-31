//! Taking a photo from a distance.
//!
//! The camera knows no delay: it fires as soon as it is told to. So the
//! countdown runs here, without a connection, and the camera keeps on
//! advertising whether it is wound.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use flashback_ports::camera::{Bluetooth, DeviceId, LinkError};
use flashback_ports::clock::Clock;

use crate::messages::Problem;
use crate::protocol::advert::{Advertisement, Firmware, Model};
use crate::protocol::gatt::{Characteristic, ERROR_NOT_OWNER, ERROR_NOT_WOUND, SERVICE};
use crate::token::OwnerToken;

/// The choices, in seconds.
pub const DELAYS: [u8; 3] = [3, 5, 10];
pub const USUAL_DELAY: u8 = 5;

/// Connecting takes a moment, so it begins this long before the end.
const HEAD_START: Duration = Duration::from_millis(700);
/// What the camera advertised before the photo may still arrive for a while,
/// and would say that it is wound.
const SETTLE: Duration = Duration::from_secs(2);
/// How soon a cancelled countdown ends.
const NAP: Duration = Duration::from_millis(50);
/// The first ONE35 can do it from this version on.
const FIRST_ONE35: Firmware = Firmware {
    major: 0,
    minor: 2,
    patch: 13,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub device: DeviceId,
    /// Seconds until the photo.
    pub delay: u8,
}

/// What happens now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// This many seconds are left.
    Counting(u8),
    /// The camera is told to take the photo.
    Firing,
    Taken,
    Failed(Problem),
    /// Nothing runs any more. Always the last one, also when it was cancelled.
    Ended,
}

/// Whether a camera could take a photo now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    NotWound,
    NoShots,
}

impl Readiness {
    pub fn of(camera: &Advertisement) -> Self {
        if camera.shots_remaining == 0 {
            Self::NoShots
        } else if camera.wound {
            Self::Ready
        } else {
            Self::NotWound
        }
    }
}

/// Whether this camera can be told to take a photo.
pub fn supported(camera: &Advertisement) -> bool {
    match camera.model {
        Model::One35V2 | Model::One75 => true,
        Model::One35 => camera.firmware >= FIRST_ONE35,
        Model::Other(_) => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShotError {
    #[error("cancelled")]
    Cancelled,
    #[error("the camera belongs to another owner")]
    NotOwner,
    #[error("the shutter is not wound")]
    NotWound,
    #[error(transparent)]
    Link(#[from] LinkError),
}

/// Counts down and takes one photo. It cannot be cancelled any more once the
/// camera was told to fire.
pub fn run(
    bluetooth: &dyn Bluetooth,
    clock: &dyn Clock,
    order: &Order,
    token: &OwnerToken,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(Update),
) -> Result<(), ShotError> {
    let start = clock.now();
    let delay = Duration::from_secs(order.delay.into());
    let fire = start + delay.saturating_sub(HEAD_START);
    for left in (1..=order.delay).rev() {
        report(Update::Counting(left));
        let next = start + delay - Duration::from_secs(u64::from(left) - 1);
        wait_until(clock, next.min(fire), cancel)?;
    }
    report(Update::Firing);
    let begin = clock.now();
    shoot(bluetooth, &order.device, token, cancel)?;
    let took = clock.now().saturating_sub(begin).as_millis();
    tracing::info!(took, "self-timer: photo taken, time in ms");
    report(Update::Taken);
    // The photo is taken, so ending this early is no failure.
    let _ = wait_until(clock, clock.now() + SETTLE, cancel);
    Ok(())
}

fn wait_until(clock: &dyn Clock, end: Duration, cancel: &AtomicBool) -> Result<(), ShotError> {
    loop {
        check(cancel)?;
        let left = end.saturating_sub(clock.now());
        if left.is_zero() {
            return Ok(());
        }
        clock.sleep(left.min(NAP));
    }
}

fn check(cancel: &AtomicBool) -> Result<(), ShotError> {
    if cancel.load(Ordering::Relaxed) {
        Err(ShotError::Cancelled)
    } else {
        Ok(())
    }
}

/// Connects, fires and disconnects, whatever happens.
fn shoot(
    bluetooth: &dyn Bluetooth,
    device: &DeviceId,
    token: &OwnerToken,
    cancel: &AtomicBool,
) -> Result<(), ShotError> {
    let camera = bluetooth.connect(device, SERVICE)?;
    check(cancel)?;
    camera
        .write(Characteristic::Token.uuid(), token.as_bytes())
        .map_err(|error| match error {
            LinkError::Refused(ERROR_NOT_OWNER) => ShotError::NotOwner,
            other => other.into(),
        })?;
    check(cancel)?;
    camera
        .write(Characteristic::Shutter.uuid(), &[1])
        .map_err(|error| match error {
            LinkError::Refused(ERROR_NOT_WOUND) => ShotError::NotWound,
            other => other.into(),
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use flashback_ports::camera::{BluetoothError, CameraLink, Scan, ScanSink};
    use flashback_ports::datetime::LocalDateTime;

    use super::*;

    /// Time that only passes while somebody waits.
    #[derive(Default)]
    struct TestClock(Mutex<Duration>);

    impl Clock for TestClock {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }

        fn local(&self) -> LocalDateTime {
            unimplemented!()
        }

        fn unix(&self) -> u64 {
            unimplemented!()
        }

        fn sleep(&self, duration: Duration) {
            *self.0.lock().unwrap() += duration;
        }
    }

    type Writes = std::sync::Arc<Mutex<Vec<(u16, Vec<u8>)>>>;

    /// Refuses one characteristic with an error.
    #[derive(Default)]
    struct TestCamera {
        writes: Writes,
        refuses: Option<(u16, LinkError)>,
    }

    impl Bluetooth for TestCamera {
        fn scan(&self, _: u16, _: ScanSink) -> Result<Box<dyn Scan>, BluetoothError> {
            unimplemented!()
        }

        fn connect(&self, _: &DeviceId, _: u128) -> Result<Box<dyn CameraLink>, LinkError> {
            Ok(Box::new(TestLink(
                self.writes.clone(),
                self.refuses.clone(),
            )))
        }
    }

    struct TestLink(Writes, Option<(u16, LinkError)>);

    impl CameraLink for TestLink {
        fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
            let id = (characteristic >> 96) as u16;
            self.0.lock().unwrap().push((id, value.to_vec()));
            match &self.1 {
                Some((refused, error)) if *refused == id => Err(error.clone()),
                _ => Ok(()),
            }
        }

        fn read(&self, _: u128) -> Result<Vec<u8>, LinkError> {
            unimplemented!()
        }
    }

    const KEY: [u8; 16] = *b"key-of-this-test";

    /// The result, and every update with its time in milliseconds.
    fn count_down(
        camera: &TestCamera,
        delay: u8,
        cancel_at: Option<Update>,
    ) -> (Result<(), ShotError>, Vec<(Update, u128)>) {
        let clock = TestClock::default();
        let cancel = AtomicBool::new(false);
        let order = Order {
            device: DeviceId("camera".to_owned()),
            delay,
        };
        let mut updates = Vec::new();
        let result = run(
            camera,
            &clock,
            &order,
            &OwnerToken::from_bytes(KEY),
            &cancel,
            &mut |update| {
                if cancel_at.as_ref() == Some(&update) {
                    cancel.store(true, Ordering::Relaxed);
                }
                updates.push((update, clock.now().as_millis()));
            },
        );
        (result, updates)
    }

    #[test]
    fn counts_down_and_fires_a_moment_early() {
        let camera = TestCamera::default();
        let (result, updates) = count_down(&camera, 3, None);
        assert_eq!(result, Ok(()));
        assert_eq!(
            updates,
            [
                (Update::Counting(3), 0),
                (Update::Counting(2), 1000),
                (Update::Counting(1), 2000),
                (Update::Firing, 2300),
                (Update::Taken, 2300),
            ]
        );
        let writes = camera.writes.lock().unwrap().clone();
        assert_eq!(writes, [(0xfb00, KEY.to_vec()), (0xfb11, vec![1])]);
        for delay in DELAYS {
            let (_, updates) = count_down(&camera, delay, None);
            let fired = updates.iter().find(|(update, _)| *update == Update::Firing);
            assert_eq!(fired.unwrap().1, u128::from(delay) * 1000 - 700);
        }
        assert!(DELAYS.contains(&USUAL_DELAY));
    }

    #[test]
    fn a_cancelled_countdown_leaves_the_camera_alone() {
        for moment in [Update::Counting(5), Update::Counting(1), Update::Firing] {
            let camera = TestCamera::default();
            let (result, updates) = count_down(&camera, 5, Some(moment.clone()));
            assert_eq!(result, Err(ShotError::Cancelled));
            assert_eq!(updates.last().unwrap().0, moment);
            assert!(camera.writes.lock().unwrap().is_empty());
        }
        // Too late: the photo exists.
        let (result, _) = count_down(&TestCamera::default(), 5, Some(Update::Taken));
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn refusals_have_their_own_errors() {
        let refused = LinkError::Refused;
        for (id, answer, expected) in [
            (0xfb00, refused(0x08), ShotError::NotOwner),
            (0xfb11, refused(0x82), ShotError::NotWound),
            (0xfb11, refused(0x03), ShotError::Link(refused(0x03))),
            // The same number means something else here.
            (0xfb00, refused(0x82), ShotError::Link(refused(0x82))),
        ] {
            let camera = TestCamera {
                refuses: Some((id, answer)),
                ..TestCamera::default()
            };
            assert_eq!(count_down(&camera, 3, None).0, Err(expected));
            // Nothing is sent after a refusal.
            assert_eq!(camera.writes.lock().unwrap().last().unwrap().0, id);
        }
    }

    #[test]
    fn which_cameras_can_do_it() {
        let camera = |model, (major, minor, patch)| Advertisement {
            model,
            serial: 1,
            variant: 0,
            film_type_id: 7,
            shots_remaining: 3,
            roll_length: None,
            battery_percent: 50,
            charging: false,
            wound: true,
            firmware: Firmware {
                major,
                minor,
                patch,
            },
        };
        assert!(supported(&camera(Model::One35V2, (0, 0, 1))));
        assert!(supported(&camera(Model::One75, (0, 0, 1))));
        assert!(supported(&camera(Model::One35, (0, 2, 13))));
        assert!(supported(&camera(Model::One35, (1, 0, 0))));
        assert!(!supported(&camera(Model::One35, (0, 2, 12))));
        assert!(!supported(&camera(Model::Other(311), (9, 0, 0))));

        let mut ready = camera(Model::One35V2, (0, 9, 6));
        assert_eq!(Readiness::of(&ready), Readiness::Ready);
        ready.wound = false;
        assert_eq!(Readiness::of(&ready), Readiness::NotWound);
        ready.shots_remaining = 0;
        assert_eq!(Readiness::of(&ready), Readiness::NoShots);
    }
}
