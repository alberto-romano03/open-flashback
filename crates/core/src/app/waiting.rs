//! Rolls of the film mode, which have to wait before they can be developed.

use std::time::Duration;

use flashback_ports::library::{Roll, RollId, StoreError};
use flashback_ports::notifier::Reminder;
use flashback_ports::settings::Settings;

use super::{Engine, Event};
use crate::library::{hours_left, next_change, title};
use crate::messages::{Notice, Task};

/// The computer may sleep and its clock may be set, so the time is checked
/// more often than the hours change.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Waiting {
    /// When a number of hours on screen changes, in seconds since 1970.
    next_change: Option<u64>,
    /// What a reminder says, in the language of the user.
    text: String,
    planned: Option<Vec<Reminder>>,
    /// The user has just turned the reminders on, and wants to know at once if
    /// the system does not allow them.
    turned_on: bool,
}

impl Engine {
    pub(super) fn hours_left(&self, roll: &Roll) -> Option<u8> {
        hours_left(roll, self.services.camera.clock.unix())
    }

    pub(super) fn set_reminder_text(&mut self, text: String) {
        self.waiting.text = text;
    }

    /// Must see every list of rolls that is read.
    pub(super) fn watch(&mut self, rolls: &[(RollId, Roll)]) {
        let now = self.services.camera.clock.unix();
        self.waiting.next_change = rolls
            .iter()
            .filter_map(|(_, roll)| next_change(roll, now))
            .min();
        if !self.settings.notify {
            return;
        }
        let waiting = rolls
            .iter()
            .filter(|(_, roll)| hours_left(roll, now).is_some());
        let reminders: Vec<_> = waiting
            .filter_map(|(_, roll)| {
                Some(Reminder {
                    at: roll.ready_at?,
                    title: title(roll),
                    text: self.waiting.text.clone(),
                })
            })
            .collect();
        // The system may be about to show one whose time has just come, so
        // that alone is no reason to plan again.
        let planned = self.waiting.planned.as_mut();
        let planned = planned.map(|planned| {
            planned.retain(|reminder| reminder.at > now);
            &*planned
        });
        if planned == Some(&reminders) {
            return;
        }
        if let Err(error) = self.services.notifier.plan(&reminders) {
            if self.waiting.turned_on || !reminders.is_empty() {
                self.report(Task::Notify, &error);
            } else {
                tracing::warn!(%error, "no reminders");
            }
        }
        // Not tried again if it failed: that would only fail again.
        self.waiting.planned = Some(reminders);
    }

    /// Ends the wait of all rolls. The next look at the library also takes
    /// back their reminders.
    pub(super) fn release_rolls(&mut self) {
        let mut released = 0;
        let result = self.release_each(&mut released);
        if let Err(error) = result {
            self.report(Task::ReleaseRolls, &error);
        } else if released > 0 {
            self.emit(Event::Notice(Notice::RollsReleased(released)));
        }
        self.refresh();
    }

    fn release_each(&self, released: &mut usize) -> Result<(), StoreError> {
        let store = &self.services.store;
        for (id, mut roll) in store.list()?.rolls {
            if self.hours_left(&roll).is_some() {
                roll.ready_at = None;
                store.save(&id, &roll)?;
                *released += 1;
            }
        }
        Ok(())
    }

    /// Takes over new settings for everything that waits.
    pub(super) fn settings_changed(&mut self, before: Settings) {
        if self.settings.notify == before.notify {
            return;
        }
        if self.settings.notify {
            self.waiting.planned = None;
            self.waiting.turned_on = true;
            self.refresh();
            self.waiting.turned_on = false;
        } else {
            self.waiting.planned = None;
            if let Err(error) = self.services.notifier.clear() {
                self.report(Task::Notify, &error);
            }
        }
    }

    /// How long the engine may sleep before a roll has to be checked.
    pub(super) fn next_roll_check(&self) -> Option<Duration> {
        let now = self.services.camera.clock.unix();
        let left = self.waiting.next_change?.saturating_sub(now);
        Some(Duration::from_secs(left).min(LONGEST_PAUSE))
    }

    pub(super) fn check_rolls(&mut self) {
        let now = self.services.camera.clock.unix();
        if self.waiting.next_change.is_some_and(|time| time <= now) {
            self.refresh();
        }
    }
}
