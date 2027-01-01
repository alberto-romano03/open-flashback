//! Time from iOS.

use std::mem::MaybeUninit;
use std::thread;
use std::time::{Duration, SystemTime};

use flashback_ports::clock::Clock;
use flashback_ports::datetime::LocalDateTime;

pub struct SystemClock {
    fallback: LocalDateTime,
}

impl SystemClock {
    /// `None` if the phone has no sensible date.
    pub fn new() -> Option<Self> {
        let fallback = local_time()?;
        Some(Self { fallback })
    }
}

/// In the zone where the phone is now.
fn local_time() -> Option<LocalDateTime> {
    let now = SystemTime::UNIX_EPOCH.elapsed().ok()?;
    let seconds = libc::time_t::try_from(now.as_secs()).ok()?;
    let mut parts = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid during the call, and the result is read
    // only if the function reports success.
    let parts = unsafe {
        if libc::localtime_r(&raw const seconds, parts.as_mut_ptr()).is_null() {
            return None;
        }
        parts.assume_init()
    };
    let small = |value: libc::c_int| u8::try_from(value).ok();
    let year = u16::try_from(parts.tm_year + 1900).ok()?;
    let day = (year, small(parts.tm_mon + 1)?, small(parts.tm_mday)?);
    // 60 is a leap second.
    let second = small(parts.tm_sec)?.min(59);
    let time = (small(parts.tm_hour)?, small(parts.tm_min)?, second);
    LocalDateTime::new(day, time, now.subsec_micros()).ok()
}

impl Clock for SystemClock {
    /// Goes on while the phone sleeps, unlike `Instant`.
    fn now(&self) -> Duration {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the pointer is valid during the call. On Apple's systems this
        // clock counts the sleep too.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) };
        Duration::new(
            u64::try_from(time.tv_sec).unwrap_or_default(),
            u32::try_from(time.tv_nsec).unwrap_or_default(),
        )
    }

    fn local(&self) -> LocalDateTime {
        local_time().unwrap_or_else(|| self.fallback.clone())
    }

    fn unix(&self) -> u64 {
        let time = SystemTime::UNIX_EPOCH.elapsed();
        time.map_or(0, |time| time.as_secs())
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }
}
