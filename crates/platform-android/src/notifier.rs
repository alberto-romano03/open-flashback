//! Reminders of the system. They come with the app closed as well.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use flashback_ports::notifier::{Notifier, NotifyError, Reminder};
use jni::errors::Error;
use jni::objects::{JLongArray, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, reason, strings};
use crate::events::Mailbox;

const REMINDERS: Class = Class(jni_str!("app.openflashback.Reminders"));
const ANDROID_13: i32 = 33;
const PERMISSION: &str = "android.permission.POST_NOTIFICATIONS";

pub struct AndroidNotifier {
    activity: Arc<Activity>,
    /// Once per start is enough.
    asked: AtomicBool,
}

impl AndroidNotifier {
    pub fn new(activity: Arc<Activity>) -> Self {
        Self {
            activity,
            asked: AtomicBool::new(false),
        }
    }

    fn save(&self, reminders: &[Reminder]) -> Result<(), Error> {
        self.activity.with(|env, activity| {
            let times: Vec<_> = reminders
                .iter()
                .map(|reminder| i64::try_from(reminder.at).unwrap_or(i64::MAX))
                .collect();
            let array = JLongArray::new(env, times.len())?;
            array.set_region(env, 0, &times)?;
            let titles: Vec<_> = reminders.iter().map(|reminder| &reminder.title).collect();
            let texts: Vec<_> = reminders.iter().map(|reminder| &reminder.text).collect();
            let (titles, texts) = (strings(env, &titles)?, strings(env, &texts)?);
            let kind =
                jni_sig!("(Landroid/content/Context;[J[Ljava/lang/String;[Ljava/lang/String;)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(&array),
                JValue::from(&titles),
                JValue::from(&texts),
            ];
            REMINDERS.call(env, activity, jni_str!("plan"), kind, &arguments)?;
            Ok(())
        })
    }

    fn are_shown(&self) -> Result<bool, Error> {
        self.activity.with(|env, activity| {
            let kind = jni_sig!("(Landroid/content/Context;)Z");
            let arguments = [JValue::from(activity)];
            REMINDERS
                .call(env, activity, jni_str!("allowed"), kind, &arguments)?
                .z()
        })
    }

    /// Whether the user is being asked now.
    fn ask(&self) -> Result<bool, Error> {
        if self.activity.version() < ANDROID_13
            || self.activity.allows(&[PERMISSION])?
            || self.asked.swap(true, Ordering::Relaxed)
        {
            return Ok(false);
        }
        // Nobody waits for the answer: the reminders are planned either way,
        // and Android shows them only if it was a yes.
        self.activity.ask(&Mailbox::new(), &[PERMISSION])?;
        Ok(true)
    }
}

fn failed(error: &Error) -> NotifyError {
    NotifyError::Failed(reason(error))
}

impl Notifier for AndroidNotifier {
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError> {
        self.save(reminders).map_err(|error| failed(&error))?;
        let shown = self.are_shown().map_err(|error| failed(&error))?;
        if shown || self.ask().map_err(|error| failed(&error))? {
            Ok(())
        } else {
            Err(NotifyError::TurnedOff)
        }
    }

    fn clear(&self) -> Result<(), NotifyError> {
        self.save(&[]).map_err(|error| failed(&error))
    }
}
