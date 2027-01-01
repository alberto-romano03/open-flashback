//! Reminders of the system. They come with the app closed as well.

use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use block2::RcBlock;
use flashback_ports::notifier::{Notifier, NotifyError, Reminder};
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
    UNNotificationRequest, UNNotificationSettings, UNNotificationSound,
    UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
};

use crate::main_thread::reason;

const TIMEOUT: Duration = Duration::from_secs(10);

pub struct IosNotifier;

fn silent<E>(_: E) -> NotifyError {
    NotifyError::Failed("iOS does not answer".to_owned())
}

/// What the user decided.
fn status() -> Result<UNAuthorizationStatus, NotifyError> {
    let (sender, status) = mpsc::channel();
    let answer = RcBlock::new(move |settings: std::ptr::NonNull<UNNotificationSettings>| {
        // SAFETY: iOS keeps the settings during this call.
        let _ = sender.send(unsafe { settings.as_ref() }.authorizationStatus());
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationSettingsWithCompletionHandler(&answer);
    status.recv_timeout(TIMEOUT).map_err(silent)
}

/// iOS keeps what was added until its time has come.
fn add(reminders: &[Reminder], done: &mpsc::Sender<Option<String>>) {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    for (number, reminder) in reminders.iter().enumerate() {
        let left = reminder.at as f64 - now.as_secs_f64();
        // iOS would end the app.
        if left <= 0.0 {
            let _ = done.send(None);
            continue;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&reminder.title));
        content.setBody(&NSString::from_str(&reminder.text));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let trigger =
            UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(left, false);
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&format!("roll {number}")),
            &content,
            Some(&trigger),
        );
        let done = done.clone();
        let answer = RcBlock::new(move |error: *mut NSError| {
            let _ = done.send(reason(error));
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&answer));
    }
}

/// Plans the reminders once the user has allowed them. Nobody waits for the
/// answer, because that would stop the whole app meanwhile.
fn ask_first(reminders: Vec<Reminder>) {
    let answer = RcBlock::new(move |allowed: Bool, _error: *mut NSError| {
        if allowed.as_bool() {
            let (sender, _) = mpsc::channel();
            add(&reminders, &sender);
        } else {
            tracing::info!("the user wants no notifications");
        }
    });
    let wanted = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(wanted, &answer);
}

impl Notifier for IosNotifier {
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError> {
        self.clear()?;
        match status()? {
            UNAuthorizationStatus::Denied => Err(NotifyError::TurnedOff),
            UNAuthorizationStatus::NotDetermined => {
                // No question before there is a reason for it.
                if !reminders.is_empty() {
                    ask_first(reminders.to_vec());
                }
                Ok(())
            }
            _ => {
                let (sender, done) = mpsc::channel();
                add(reminders, &sender);
                for _ in reminders {
                    if let Some(reason) = done.recv_timeout(TIMEOUT).map_err(silent)? {
                        return Err(NotifyError::Failed(reason));
                    }
                }
                Ok(())
            }
        }
    }

    fn clear(&self) -> Result<(), NotifyError> {
        UNUserNotificationCenter::currentNotificationCenter()
            .removeAllPendingNotificationRequests();
        Ok(())
    }
}
