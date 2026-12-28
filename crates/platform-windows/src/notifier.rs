//! Notifications that Windows shows at their time, also without the app.
//!
//! Windows drops a notification if the computer is off, or sleeps for more
//! than a few minutes, at that moment.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use flashback_ports::notifier::{Notifier, NotifyError, Reminder};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{DateTime, IReference};
use windows::UI::Notifications::{
    NotificationSetting, ScheduledToastNotification, ToastNotification, ToastNotificationManager,
    ToastNotifier,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::core::{HSTRING, h};

/// Seconds from 1601, where Windows starts to count, to 1970.
const EPOCH: u64 = 11_644_473_600;
/// Windows counts in steps of 100 ns.
const TICKS: u64 = 10_000_000;

/// Shows notifications in the name of this app.
///
/// Windows accepts them only from programs it knows, so an entry with name and
/// picture is written to the registry of the user when the first one is
/// planned, and deleted by [`Notifier::clear`].
pub struct WindowsNotifier {
    id: HSTRING,
    name: HSTRING,
    picture: PathBuf,
    png: &'static [u8],
    /// See [`introduce`].
    introduced: AtomicBool,
}

impl WindowsNotifier {
    /// `id` looks like `Company.App`. The PNG is stored at `picture`, because
    /// Windows needs a file.
    pub fn new(id: &str, name: &str, picture: PathBuf, png: &'static [u8]) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            picture,
            png,
            introduced: AtomicBool::new(false),
        }
    }

    fn key(&self) -> HSTRING {
        format!(
            r"Software\Classes\AppUserModelId\{}",
            self.id.to_string_lossy()
        )
        .into()
    }

    fn register(&self) -> Result<(), NotifyError> {
        // Without its picture a notification is still useful.
        let stored = fs::read(&self.picture).is_ok_and(|old| old == self.png);
        if !stored && let Err(error) = fs::write(&self.picture, self.png) {
            tracing::warn!(%error, "no picture for notifications");
        }
        self.set_value(h!("DisplayName"), &self.name)?;
        self.set_value(h!("IconUri"), &HSTRING::from(self.picture.as_path()))
    }

    #[allow(unsafe_code)]
    fn set_value(&self, name: &HSTRING, value: &HSTRING) -> Result<(), NotifyError> {
        // With the zero at the end.
        let text: Vec<u16> = value.iter().copied().chain([0]).collect();
        let bytes = u32::try_from(size_of_val(&*text)).map_err(failed)?;
        // SAFETY: the pointer and the length describe `text`, which outlives
        // the call.
        let result = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &self.key(),
                name,
                REG_SZ.0,
                Some(text.as_ptr().cast()),
                bytes,
            )
        };
        check(result)
    }

    /// Forgets what is planned but not shown yet.
    fn forget(&self) -> windows::core::Result<ToastNotifier> {
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&self.id)?;
        for planned in notifier.GetScheduledToastNotifications()? {
            notifier.RemoveFromSchedule(&planned)?;
        }
        Ok(notifier)
    }
}

impl Notifier for WindowsNotifier {
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError> {
        self.register()?;
        let notifier = self.forget().map_err(failed)?;
        let now = SystemTime::UNIX_EPOCH.elapsed().map_err(failed)?.as_secs();
        if !self.introduced.load(Ordering::Relaxed) {
            introduce(&notifier, now).map_err(failed)?;
            self.introduced.store(true, Ordering::Relaxed);
        }
        for reminder in reminders.iter().filter(|reminder| reminder.at > now) {
            schedule(&notifier, reminder).map_err(failed)?;
        }
        tracing::info!(count = reminders.len(), "reminders are planned");
        // An app that has never shown one may have no setting yet.
        match notifier.Setting() {
            Ok(NotificationSetting::Enabled) | Err(_) => Ok(()),
            Ok(_) => Err(NotifyError::TurnedOff),
        }
    }

    #[allow(unsafe_code)]
    fn clear(&self) -> Result<(), NotifyError> {
        let forgotten = self.forget();
        // SAFETY: the function only reads the name of the key.
        let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &self.key()) };
        if result != ERROR_FILE_NOT_FOUND {
            check(result)?;
        }
        if let Err(error) = fs::remove_file(&self.picture) {
            tracing::debug!(%error, "no picture to delete");
        }
        self.introduced.store(false, Ordering::Relaxed);
        forgotten.map(|_| ()).map_err(failed)
    }
}

/// Windows silently drops what is planned by a program that has never shown a
/// notification. So the first one is shown without a sound or a window, and
/// is gone from the notification centre a moment later. Microsoft's own
/// Community Toolkit does the same.
fn introduce(notifier: &ToastNotifier, now: u64) -> windows::core::Result<()> {
    let content = XmlDocument::new()?;
    content.LoadXml(h!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>OpenFlashback</text></binding></visual><audio silent=\"true\"/></toast>"
    ))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    toast.SetSuppressPopup(true)?;
    toast.SetExpirationTime(&IReference::from(time(now + 5)))?;
    notifier.Show(&toast)
}

/// From seconds since 1970.
fn time(unix: u64) -> DateTime {
    DateTime {
        universal_time: ((unix + EPOCH) * TICKS).cast_signed(),
    }
}

fn schedule(notifier: &ToastNotifier, reminder: &Reminder) -> windows::core::Result<()> {
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(xml(reminder)))?;
    let time = time(reminder.at);
    let toast = ScheduledToastNotification::CreateScheduledToastNotification(&content, time)?;
    notifier.AddToSchedule(&toast)
}

fn xml(reminder: &Reminder) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escaped(&reminder.title),
        escaped(&reminder.text)
    )
}

/// The title may be any text the user typed.
fn escaped(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            // XML has no way to write these.
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if c.is_control() => result.push(' '),
            c => result.push(c),
        }
    }
    result
}

fn check(result: WIN32_ERROR) -> Result<(), NotifyError> {
    result.ok().map_err(failed)
}

fn failed(error: impl std::fmt::Display) -> NotifyError {
    NotifyError::Failed(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_understands_any_name() {
        for title in [
            "Estate & <mare>",
            "a\0b\u{1}\n\u{FFFF}c",
            "夏休み 🌻",
            "]]>\"'",
        ] {
            let reminder = Reminder {
                at: 0,
                title: title.to_owned(),
                text: "It is ready.".to_owned(),
            };
            let content = XmlDocument::new().unwrap();
            content.LoadXml(&HSTRING::from(xml(&reminder))).unwrap();
            let shown = content.InnerText().unwrap().to_string_lossy();
            assert!(shown.ends_with("It is ready."), "{shown}");
        }
    }

    /// Run it from a normal terminal and watch the corner of the screen:
    /// `cargo test -p flashback-platform-windows -- --ignored --nocapture reminder`
    #[test]
    #[ignore = "shows a notification and writes to the registry"]
    fn a_reminder_appears_and_is_cleaned_up() {
        let folder = tempfile::tempdir().unwrap();
        let picture = folder.path().join("picture.png");
        let png = include_bytes!("../../app-desktop/notification.png");
        let notifier =
            WindowsNotifier::new("OpenFlashback.Test", "OpenFlashback test", picture, png);
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs();
        let reminder = |after, title: &str| Reminder {
            at: now + after,
            title: title.to_owned(),
            text: "Your photos are ready in the Lab.".to_owned(),
        };
        let count = || {
            let id = &notifier.id;
            let system = ToastNotificationManager::CreateToastNotifierWithId(id).unwrap();
            system
                .GetScheduledToastNotifications()
                .unwrap()
                .Size()
                .unwrap()
        };

        notifier
            .plan(&[reminder(5000, "Never shown"), reminder(6000, "Neither")])
            .unwrap();
        assert_eq!(count(), 2);
        notifier
            .plan(&[reminder(8, "Test & <more>"), reminder(0, "Too late")])
            .unwrap();
        assert_eq!(count(), 1);
        std::thread::sleep(std::time::Duration::from_secs(20));
        assert_eq!(count(), 0, "it was shown");
        let shown = ToastNotificationManager::History()
            .unwrap()
            .GetHistoryWithId(&notifier.id)
            .unwrap();
        let texts: Vec<_> = shown
            .into_iter()
            .map(|toast| toast.Content().unwrap().InnerText().unwrap())
            .collect();
        notifier.clear().unwrap();
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert!(texts[0].to_string_lossy().starts_with("Test & <more>"));
    }
}
