//! Time, so that tests do not have to wait.

use std::time::Duration;

use crate::datetime::LocalDateTime;

pub trait Clock: Send + Sync {
    /// Time since some fixed moment. Never goes back.
    fn now(&self) -> Duration;

    /// Date and time where the user is.
    fn local(&self) -> LocalDateTime;

    /// Seconds since 1970, for times that must outlast the app.
    fn unix(&self) -> u64;

    fn sleep(&self, duration: Duration);
}
