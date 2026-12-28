//! Reminding the user, even after the app was closed.

/// A message for later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// When to show it, as [`crate::clock::Clock::unix`].
    pub at: u64,
    pub title: String,
    pub text: String,
}

/// Shows reminders at their time. The system does it, so the app does not
/// have to run.
pub trait Notifier: Send + Sync {
    /// Replaces everything that was planned before. Reminders whose time is
    /// over are left out.
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError>;

    /// Forgets everything that was planned, and that the app ever wanted to
    /// remind of something.
    fn clear(&self) -> Result<(), NotifyError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// The user does not want any, or not from this app. What was planned
    /// stays planned, but is not shown.
    #[error("notifications are turned off in the system settings")]
    TurnedOff,
    #[error("the system refused: {0}")]
    Failed(String),
}
