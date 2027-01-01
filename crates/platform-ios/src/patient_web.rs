//! Waits while iOS asks whether the app may use the local network.
//!
//! Until the user has answered, every connection fails at once. iOS offers no
//! way to find out whether it is asking, so a failure is only believed after a
//! while, as long as nothing has ever worked.

use std::net::Ipv4Addr;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use flashback_ports::camera::{CameraWeb, WebError};

const PATIENCE: Duration = Duration::from_secs(20);
const NAP: Duration = Duration::from_secs(1);

pub struct PatientWeb<W> {
    web: W,
    worked: AtomicBool,
    patience: Duration,
    nap: Duration,
}

impl<W: CameraWeb> PatientWeb<W> {
    pub fn new(web: W) -> Self {
        Self {
            web,
            worked: AtomicBool::new(false),
            patience: PATIENCE,
            nap: NAP,
        }
    }

    fn note<T>(&self, result: Result<T, WebError>) -> Result<T, WebError> {
        if !matches!(result, Err(WebError::Unreachable(_))) {
            self.worked.store(true, Ordering::Relaxed);
        }
        result
    }
}

impl<W: CameraWeb> CameraWeb for PatientWeb<W> {
    fn get(&self, camera: Ipv4Addr, path: &str) -> Result<Vec<u8>, WebError> {
        let start = Instant::now();
        loop {
            let result = self.note(self.web.get(camera, path));
            if self.worked.load(Ordering::Relaxed) || start.elapsed() >= self.patience {
                return result;
            }
            thread::sleep(self.nap);
        }
    }

    fn download(
        &self,
        camera: Ipv4Addr,
        path: &str,
        receive: &mut dyn FnMut(&[u8]) -> ControlFlow<()>,
    ) -> Result<(), WebError> {
        self.note(self.web.download(camera, path, receive))
    }

    fn delete(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError> {
        self.note(self.web.delete(camera, path))
    }

    fn post(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError> {
        self.note(self.web.post(camera, path))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// Cannot be reached a few times, or always.
    struct Web {
        failures: usize,
        asked: AtomicUsize,
    }

    impl CameraWeb for Web {
        fn get(&self, _camera: Ipv4Addr, _path: &str) -> Result<Vec<u8>, WebError> {
            if self.asked.fetch_add(1, Ordering::Relaxed) < self.failures {
                return Err(WebError::Unreachable("No route to host".to_owned()));
            }
            Ok(vec![1])
        }

        fn download(
            &self,
            _camera: Ipv4Addr,
            _path: &str,
            _receive: &mut dyn FnMut(&[u8]) -> ControlFlow<()>,
        ) -> Result<(), WebError> {
            Ok(())
        }

        fn delete(&self, _camera: Ipv4Addr, _path: &str) -> Result<(), WebError> {
            Ok(())
        }

        fn post(&self, _camera: Ipv4Addr, _path: &str) -> Result<(), WebError> {
            Ok(())
        }
    }

    fn web(failures: usize, patience: Duration) -> PatientWeb<Web> {
        PatientWeb {
            web: Web {
                failures,
                asked: AtomicUsize::new(0),
            },
            worked: AtomicBool::new(false),
            patience,
            nap: Duration::from_millis(1),
        }
    }

    const CAMERA: Ipv4Addr = Ipv4Addr::LOCALHOST;

    #[test]
    fn waits_for_the_answer_of_the_user() {
        let web = web(3, Duration::from_secs(60));
        assert_eq!(web.get(CAMERA, "/camera"), Ok(vec![1]));
        assert_eq!(web.web.asked.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn gives_up_after_a_while() {
        let web = web(usize::MAX, Duration::from_millis(20));
        assert!(web.get(CAMERA, "/camera").is_err());
    }

    #[test]
    fn later_failures_are_believed_at_once() {
        let web = web(usize::MAX, Duration::from_secs(60));
        assert_eq!(web.post(CAMERA, "/terminate"), Ok(()));
        assert!(web.get(CAMERA, "/camera").is_err());
        assert_eq!(web.web.asked.load(Ordering::Relaxed), 1);
    }
}
