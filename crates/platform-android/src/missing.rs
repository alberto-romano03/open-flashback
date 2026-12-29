//! What this app cannot do on Android yet. Every one of them says so.

use std::path::{Path, PathBuf};

use flashback_ports::notifier::{Notifier, NotifyError, Reminder};
use flashback_ports::sharing::{FolderPicker, ShareError, ShareSheet};

const REASON: &str = "this does not work on Android yet";

pub struct Missing;

fn not_yet<T>() -> Result<T, ShareError> {
    Err(ShareError::Failed(REASON.to_owned()))
}

impl FolderPicker for Missing {
    fn pick(&self, _: &str) -> Result<Option<PathBuf>, ShareError> {
        not_yet()
    }

    fn pick_filter(&self, _: &str) -> Result<Option<PathBuf>, ShareError> {
        not_yet()
    }

    fn save_filter(&self, _: &str, _: &str) -> Result<Option<PathBuf>, ShareError> {
        not_yet()
    }

    fn show(&self, _: &Path) -> Result<(), ShareError> {
        not_yet()
    }
}

impl ShareSheet for Missing {
    fn folder(&self) -> Result<PathBuf, ShareError> {
        not_yet()
    }

    fn show(&self, _: &str, _: &[PathBuf]) -> Result<(), ShareError> {
        not_yet()
    }
}

impl Notifier for Missing {
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError> {
        if reminders.is_empty() {
            return Ok(());
        }
        Err(NotifyError::Failed(REASON.to_owned()))
    }

    fn clear(&self) -> Result<(), NotifyError> {
        Ok(())
    }
}
