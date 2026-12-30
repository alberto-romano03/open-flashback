//! Puts what the engine reports into words. The words are in `ui/texts.slint`.

use std::path::Path;

use flashback_core::film::Film;
use flashback_core::library::Day;
use flashback_core::messages::{Line, Notice, Problem, Step, Task};
use flashback_core::ports::camera::{LinkError, WebError, WifiError};
use flashback_core::protocol::advert::Advertisement;
use flashback_core::protocol::media::BadFile;
use slint::{SharedString, format};

use crate::Texts;
use crate::rows::as_int;

pub(crate) fn notice(t: &Texts, notice: &Notice) -> SharedString {
    match notice {
        Notice::KeyChanged => t.invoke_key_changed(),
        Notice::UnreadableRolls(count) => t.invoke_unreadable_rolls(as_int(*count)),
        Notice::RollGone => t.invoke_roll_gone(),
        Notice::RollBusy => t.invoke_roll_busy(),
        Notice::RollIncomplete => t.invoke_roll_incomplete(),
        Notice::RollWaiting => t.invoke_roll_waiting(),
        Notice::RollsReleased(count) => t.invoke_rolls_released(as_int(*count)),
        Notice::Recycled => t.invoke_recycled(),
        Notice::AlreadyDeveloping => t.invoke_already_developing(),
        Notice::AlreadyExporting => t.invoke_already_exporting(),
        Notice::AlreadyTransferring => t.invoke_already_transferring(),
        Notice::PhotosMissing => t.invoke_photos_missing(),
        Notice::Exported {
            photos,
            originals,
            folder,
        } => {
            let (photos, folder) = (as_int(*photos), place(folder));
            if *originals == 0 {
                t.invoke_exported(photos, folder)
            } else {
                t.invoke_exported_with_originals(photos, folder)
            }
        }
        Notice::ExportCancelled => t.invoke_export_cancelled(),
        Notice::SharingCancelled => t.invoke_sharing_cancelled(),
        Notice::PhotoFolder(folder) => t.invoke_photo_folder_changed(place(folder)),
        Notice::FilterFolder(folder) => t.invoke_filter_folder_changed(place(folder)),
        Notice::FilterAdded(name) => t.invoke_filter_added(name.into()),
        Notice::FilterGone => t.invoke_filter_gone(),
        Notice::FilterExported {
            file,
            without_effects,
        } => {
            let file = place(file);
            if *without_effects {
                t.invoke_filter_exported_without_effects(file)
            } else {
                t.invoke_filter_exported(file)
            }
        }
        Notice::Failed(failed, reason) => t.invoke_because(task(t, *failed), problem(t, reason)),
    }
}

/// A path the way the user knows it. Phones put the folders of the user into
/// one that no app for files ever mentions.
pub(crate) fn place(path: impl AsRef<Path>) -> SharedString {
    const PHONE: &str = "/storage/emulated/0/";
    let path = path.as_ref().to_string_lossy();
    path.strip_prefix(PHONE).unwrap_or(&path).into()
}

fn task(t: &Texts, task: Task) -> SharedString {
    match task {
        Task::ReadKey => t.invoke_read_key(),
        Task::SaveKey => t.invoke_save_key(),
        Task::ReadNetworks => t.invoke_read_networks(),
        Task::SaveNetworks => t.invoke_save_networks(),
        Task::SaveSettings => t.invoke_save_settings(),
        Task::ReadRoll => t.invoke_read_roll(),
        Task::ReleaseRolls => t.invoke_release_rolls(),
        Task::Rename => t.invoke_rename(),
        Task::Delete => t.invoke_delete(),
        Task::ShowFolder => t.invoke_show_folder(),
        Task::ChooseFolder => t.invoke_choose_folder(),
        Task::OpenFilter => t.invoke_open_filter(),
        Task::SaveFilter => t.invoke_save_filter(),
        Task::RemoveFilter => t.invoke_remove_filter(),
        Task::ExportFilter => t.invoke_export_filter(),
        Task::Export => t.invoke_export(),
        Task::Share => t.invoke_share(),
        Task::Notify => t.invoke_notify(),
    }
}

pub(crate) fn problem(t: &Texts, problem: &Problem) -> SharedString {
    match problem {
        Problem::NoAccess { path, reason } => t.invoke_no_access(place(path), reason.into()),
        Problem::Damaged { path, reason } => t.invoke_damaged(place(path), reason.into()),
        Problem::BadName(name) => t.invoke_bad_name(name.into()),
        Problem::FormIncomplete => t.invoke_form_incomplete(),
        Problem::PasswordTooShort => t.invoke_password_too_short(),
        Problem::NetworkForgotten => t.invoke_network_forgotten(),
        Problem::NoKey => t.invoke_no_key(),
        Problem::NotOwner => t.invoke_not_owner(),
        Problem::NotWound => t.invoke_not_wound(),
        Problem::TakingPhoto => t.invoke_taking_photo(),
        Problem::Bluetooth(LinkError::Unreachable) => t.invoke_camera_out_of_reach(),
        Problem::Bluetooth(LinkError::Refused(code)) => t.invoke_camera_refused((*code).into()),
        Problem::Bluetooth(LinkError::Other(reason)) => t.invoke_bluetooth_failed(reason.into()),
        Problem::CameraWifi(failure) => match failure.0 {
            15 | 204 => t.invoke_handshake_timeout(),
            200 => t.invoke_signal_lost(),
            201 => t.invoke_network_not_found(),
            202 => t.invoke_wrong_wifi_password(),
            203 => t.invoke_network_refused(),
            code => t.invoke_camera_not_connected(code.into()),
        },
        Problem::CameraWifiTimeout => t.invoke_camera_wifi_timeout(),
        Problem::NoJoiner => t.invoke_no_joiner(),
        Problem::Wifi(WifiError::NoAdapter) => t.invoke_no_wifi(),
        Problem::Wifi(WifiError::NotFound) => t.invoke_camera_network_missing(),
        Problem::Wifi(WifiError::Rejected(reason)) => {
            t.invoke_camera_network_refused(reason.into())
        }
        Problem::Wifi(WifiError::Other(reason)) => t.invoke_wifi_failed(reason.into()),
        Problem::CameraUnreachable => t.invoke_camera_unreachable(),
        Problem::Web(WebError::Status(code)) => t.invoke_camera_error((*code).into()),
        Problem::Web(WebError::Unreachable(reason)) => t.invoke_camera_silent(reason.into()),
        Problem::BadReply => t.invoke_bad_reply(),
        Problem::NoPhotos => t.invoke_no_photos(),
        Problem::OnlyDngs => t.invoke_only_dngs(),
        Problem::ConnectionLost => t.invoke_connection_lost(),
        Problem::File(BadFile::Empty) => t.invoke_file_empty(),
        Problem::File(BadFile::WrongSize { .. } | BadFile::CutOff) => t.invoke_file_incomplete(),
        Problem::File(BadFile::NotDng) => t.invoke_file_not_dng(),
        Problem::File(BadFile::NotJpeg) => t.invoke_file_not_jpeg(),
        Problem::BadFileName => t.invoke_file_bad_name(),
        Problem::SameFileName => t.invoke_file_same_name(),
        Problem::RollUnreadable => t.invoke_read_roll(),
        Problem::NothingToDevelop => t.invoke_nothing_to_develop(),
        Problem::PhotosMissing => t.invoke_photos_missing(),
        Problem::BadPhoto { name, reason } => t.invoke_bad_photo(name.into(), reason.into()),
        Problem::FilterMissing(film) => {
            t.invoke_filter_missing(film.label().into(), filter_file(film))
        }
        Problem::FilterUnusable(film) => t.invoke_filter_unusable(film.label().into()),
        Problem::NotAFilter => t.invoke_not_a_filter(),
        Problem::NotificationsOff => t.invoke_notifications_off(),
        Problem::Stopped
        | Problem::Wifi(WifiError::Cancelled)
        | Problem::Web(WebError::Stopped) => t.invoke_stopped(),
        Problem::Other(reason) => reason.into(),
    }
}

pub(crate) fn serial(camera: &Advertisement) -> SharedString {
    format!("SN {}", camera.serial)
}

/// Which camera it is and how it is doing, for the top of a page.
pub(crate) fn camera_line(t: &Texts, camera: &Advertisement) -> SharedString {
    t.invoke_camera_line(
        serial(camera),
        camera.battery_percent.into(),
        camera.shots_remaining.into(),
    )
}

/// The name of the file: for films of the app the usual one, for example
/// `gold.lut.png`.
pub(crate) fn filter_file(film: &Film) -> SharedString {
    if let Film::Own(own) = film {
        let name = own.filter().file.file_name().unwrap_or_default();
        return format!("{}", name.to_string_lossy());
    }
    format!(
        "{}.lut.png",
        film.filters().first().copied().unwrap_or_default()
    )
}

pub(crate) fn step(t: &Texts, step: Step) -> SharedString {
    match step {
        Step::Connecting => t.invoke_connecting(),
        Step::SettingUpWifi => t.invoke_setting_up_wifi(),
        Step::WaitingForWifi => t.invoke_waiting_for_wifi(),
        Step::JoiningCamera => t.invoke_joining_camera(),
        Step::ReadingDetails => t.invoke_reading_details(),
        Step::ListingPhotos => t.invoke_listing_photos(),
        Step::Downloading => t.invoke_downloading(),
        Step::Deleting => t.invoke_deleting(),
    }
}

pub(crate) fn line(t: &Texts, line: &Line) -> SharedString {
    match line {
        Line::Step(now) => step(t, *now),
        Line::CameraAddress(address) => t.invoke_camera_address(format!("{address}")),
        Line::UsualAddress(address) => t.invoke_usual_address(format!("{address}")),
        Line::Film(name) => {
            let film = Film::by_name(name).map_or_else(|| name.into(), |film| film.label().into());
            t.invoke_film(film)
        }
        Line::Arrived(name) => format!("{name} ✓"),
        Line::AlreadyHere(name) => t.invoke_already_here(name.into()),
        Line::FileFailed(name, why) => t.invoke_file_failed(name.into(), problem(t, why)),
        Line::TryingAgain(name, why) => t.invoke_trying_again(name.into(), problem(t, why)),
        Line::StillOnCamera(name, why) => t.invoke_still_on_camera(name.into(), problem(t, why)),
        Line::NoJpegList(why) => t.invoke_no_jpeg_list(problem(t, why)),
        Line::Problem(why) => problem(t, why),
    }
}

pub(crate) fn date(day: Day) -> crate::Date {
    crate::Date {
        weekday: day.weekday.into(),
        day: format!("{:02}", day.day),
        month: day.month.into(),
        // Text, because a number would get separators in some languages.
        year: format!("{}", day.year),
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn folders_of_a_phone_look_like_in_its_app_for_files() {
        let folder = "Documents/OpenFlashback";
        assert_eq!(place(format!("/storage/emulated/0/{folder}")), folder);
        assert_eq!(place("C:\\Users\\me\\Pictures"), "C:\\Users\\me\\Pictures");
    }
}
