//! Time from Android.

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
        Some(Self {
            fallback: local_time()?,
        })
    }
}

/// In the zone where the phone is now, which may change while the app runs.
#[allow(unsafe_code)]
fn local_time() -> Option<LocalDateTime> {
    let now = SystemTime::UNIX_EPOCH.elapsed().ok()?;
    let seconds = libc::time_t::try_from(now.as_secs()).ok()?;
    let mut parts = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid during the call. The result is read only
    // if the function reports success, and then it has filled in everything.
    let parts = unsafe {
        if libc::localtime_r(&raw const seconds, parts.as_mut_ptr()).is_null() {
            return None;
        }
        parts.assume_init()
    };
    let small = |value: libc::c_int| u8::try_from(value).ok();
    LocalDateTime::new(
        (
            u16::try_from(parts.tm_year + 1900).ok()?,
            small(parts.tm_mon + 1)?,
            small(parts.tm_mday)?,
        ),
        (
            small(parts.tm_hour)?,
            small(parts.tm_min)?,
            // 60 is a leap second.
            small(parts.tm_sec)?.min(59),
        ),
        now.subsec_micros(),
    )
    .ok()
}

impl Clock for SystemClock {
    /// Goes on while the phone sleeps, unlike `Instant`.
    #[allow(unsafe_code)]
    fn now(&self) -> Duration {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the pointer is valid during the call. If it failed, which
        // this clock never does, the time would stay 0.
        unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut time) };
        Duration::new(
            u64::try_from(time.tv_sec).unwrap_or_default(),
            u32::try_from(time.tv_nsec).unwrap_or_default(),
        )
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
