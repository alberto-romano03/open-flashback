//! Time from Windows.

use std::thread;
use std::time::{Duration, Instant, SystemTime};

use flashback_ports::clock::Clock;
use flashback_ports::datetime::LocalDateTime;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub struct SystemClock {
    start: Instant,
    fallback: LocalDateTime,
}

impl SystemClock {
    /// `None` if Windows has no sensible date.
    pub fn new() -> Option<Self> {
        Some(Self {
            start: Instant::now(),
            fallback: local_time()?,
        })
    }
}

#[allow(unsafe_code)]
fn local_time() -> Option<LocalDateTime> {
    // SAFETY: the function takes nothing and returns a plain structure.
    let now = unsafe { GetLocalTime() };
    let small = |value: u16| u8::try_from(value).ok();
    LocalDateTime::new(
        (now.wYear, small(now.wMonth)?, small(now.wDay)?),
        (small(now.wHour)?, small(now.wMinute)?, small(now.wSecond)?),
        u32::from(now.wMilliseconds) * 1000,
    )
    .ok()
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn local(&self) -> LocalDateTime {
        local_time().unwrap_or_else(|| self.fallback.clone())
    }

    fn unix(&self) -> u64 {
        SystemTime::UNIX_EPOCH
            .elapsed()
            .map_or(0, |time| time.as_secs())
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_date() {
        let clock = SystemClock::new().unwrap();
        assert!(clock.local().date().0 >= 2026);
        assert!(clock.unix() > 1_780_000_000);
        let before = clock.now();
        clock.sleep(Duration::from_millis(5));
        assert!(clock.now() - before >= Duration::from_millis(5));
    }
}
