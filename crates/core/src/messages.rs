//! What the user is told, as facts. The frontend puts them into words, so
//! that they can be translated. A `String` inside is a detail from the system
//! or a name, and is shown as it is.

use std::net::Ipv4Addr;
use std::path::PathBuf;

use flashback_ports::camera::{LinkError, WebError, WifiError};
use flashback_ports::library::StoreError;
use flashback_ports::networks::NetworkStoreError;
use flashback_ports::notifier::NotifyError;
use flashback_ports::owner::TokenError;
use flashback_ports::settings::SettingsError;
use flashback_ports::sharing::ShareError;
use flashback_ports::trash::TrashError;

use crate::develop::DevelopError;
use crate::film::{Film, LookError};
use crate::protocol::gatt::WifiFailure;
use crate::protocol::media::BadFile;
use crate::self_timer::ShotError;
use crate::transfer::{FileError, TransferError};

/// A short message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The app owns cameras with another key from now on.
    KeyChanged,
    /// This many rolls could not be read and are not shown.
    UnreadableRolls(usize),
    RollGone,
    /// It is being developed.
    RollBusy,
    /// Its photos are still arriving.
    RollIncomplete,
    /// It has to wait in the film mode.
    RollWaiting,
    /// This many rolls do not have to wait any longer.
    RollsReleased(usize),
    Recycled,
    AlreadyDeveloping,
    AlreadyExporting,
    AlreadyTransferring,
    PhotosMissing,
    Exported {
        photos: usize,
        originals: usize,
        folder: PathBuf,
    },
    ExportCancelled,
    /// This many photos are among the pictures of the phone.
    SavedToGallery(usize),
    SharingCancelled,
    /// New rolls go into this folder from now on.
    PhotoFolder(PathBuf),
    /// The filters are read from this folder from now on.
    FilterFolder(PathBuf),
    /// The user has a new film with this name.
    FilterAdded(String),
    FilterGone,
    /// A filter was written to this file.
    FilterExported {
        file: PathBuf,
        /// It has effects, a crop, a frame or a date, which are not part of
        /// the file.
        colours_only: bool,
    },
    /// A single photo was written to this file.
    PhotoExported(PathBuf),
    Failed(Task, Problem),
}

/// Something that can fail and end in a [`Notice::Failed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    ReadKey,
    SaveKey,
    ReadNetworks,
    SaveNetworks,
    SaveSettings,
    ReadRoll,
    ReleaseRolls,
    Rename,
    Delete,
    ShowFolder,
    ChooseFolder,
    OpenFilter,
    SaveFilter,
    RemoveFilter,
    ExportFilter,
    AddFont,
    ExportPhoto,
    Export,
    SaveToGallery,
    Share,
    Notify,
}

/// Why something did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    // Files on this device.
    NoAccess {
        path: String,
        reason: String,
    },
    Damaged {
        path: String,
        reason: String,
    },
    BadName(String),
    // Before a transfer.
    FormIncomplete,
    PasswordTooShort,
    NetworkForgotten,
    /// The app has no key with which it could own a camera.
    NoKey,
    // During a transfer.
    /// The camera knows another key. Its reset button makes it forget it.
    NotOwner,
    /// The camera cannot take a photo before it is wound.
    NotWound,
    /// Something else has to wait until the photo is taken.
    TakingPhoto,
    Bluetooth(LinkError),
    CameraWifi(WifiFailure),
    CameraWifiTimeout,
    NoJoiner,
    Wifi(WifiError),
    CameraUnreachable,
    Web(WebError),
    BadReply,
    NoPhotos,
    OnlyDngs,
    ConnectionLost,
    // One file from the camera.
    File(BadFile),
    BadFileName,
    SameFileName,
    // Developing.
    RollUnreadable,
    NothingToDevelop,
    PhotosMissing,
    BadPhoto {
        name: String,
        reason: String,
    },
    /// The user has to add the filter of this film first.
    FilterMissing(Film),
    FilterUnusable(Film),
    /// A look was made from a film whose filter is gone.
    FilmGone,
    /// The chosen picture is no filter.
    NotAFilter,
    /// The chosen file is no font, or has no digits.
    NotAFont,
    /// Notifications are off in the system settings.
    NotificationsOff,
    /// A part of the app crashed.
    Stopped,
    Other(String),
}

/// What a transfer does now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Connecting,
    SettingUpWifi,
    WaitingForWifi,
    JoiningCamera,
    ReadingDetails,
    ListingPhotos,
    Downloading,
    Deleting,
}

/// A line in the log on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Step(Step),
    CameraAddress(Ipv4Addr),
    UsualAddress(Ipv4Addr),
    Film(String),
    Arrived(String),
    AlreadyHere(String),
    FileFailed(String, Problem),
    TryingAgain(String, Problem),
    StillOnCamera(String, Problem),
    /// The list of JPEGs cannot be had.
    NoJpegList(Problem),
    Problem(Problem),
}

impl From<&StoreError> for Problem {
    fn from(error: &StoreError) -> Self {
        match error {
            StoreError::Io { path, source } => Self::NoAccess {
                path: path.display().to_string(),
                reason: source.to_string(),
            },
            StoreError::Damaged { path, source } => Self::Damaged {
                path: path.display().to_string(),
                reason: source.to_string(),
            },
            StoreError::BadName(name) => Self::BadName(name.clone()),
        }
    }
}

impl From<&TransferError> for Problem {
    fn from(error: &TransferError) -> Self {
        match error {
            TransferError::NotOwner => Self::NotOwner,
            TransferError::Link(error) => Self::Bluetooth(error.clone()),
            TransferError::CameraWifi(failure) => Self::CameraWifi(*failure),
            TransferError::CameraWifiTimeout => Self::CameraWifiTimeout,
            TransferError::NoJoiner => Self::NoJoiner,
            TransferError::Wifi(error) => Self::Wifi(error.clone()),
            TransferError::CameraUnreachable => Self::CameraUnreachable,
            TransferError::Web(error) => Self::Web(error.clone()),
            TransferError::Reply(_) => Self::BadReply,
            TransferError::NoPhotos => Self::NoPhotos,
            TransferError::OnlyDngs => Self::OnlyDngs,
            TransferError::ConnectionLost => Self::ConnectionLost,
            TransferError::Store(error) => error.into(),
            TransferError::Cancelled | TransferError::Crashed => Self::Stopped,
        }
    }
}

impl From<&ShotError> for Problem {
    fn from(error: &ShotError) -> Self {
        match error {
            ShotError::NotOwner => Self::NotOwner,
            ShotError::NotWound => Self::NotWound,
            ShotError::Link(error) => Self::Bluetooth(error.clone()),
            ShotError::Cancelled => Self::Stopped,
        }
    }
}

impl From<&FileError> for Problem {
    fn from(error: &FileError) -> Self {
        match error {
            FileError::Web(error) => Self::Web(error.clone()),
            FileError::Bad(bad) => Self::File(*bad),
            FileError::BadName => Self::BadFileName,
            FileError::SameName => Self::SameFileName,
        }
    }
}

impl From<&LookError> for Problem {
    fn from(error: &LookError) -> Self {
        match error {
            LookError::Missing(film) => Self::FilterMissing(film.clone()),
            LookError::Unusable(film) => Self::FilterUnusable(film.clone()),
            LookError::Gone(_) => Self::FilmGone,
            LookError::Unreadable { .. } => Self::Other(error.to_string()),
        }
    }
}

impl From<&DevelopError> for Problem {
    fn from(error: &DevelopError) -> Self {
        match error {
            DevelopError::NoPhotos => Self::NothingToDevelop,
            DevelopError::PhotosMissing => Self::PhotosMissing,
            DevelopError::Image { name, source } => Self::BadPhoto {
                name: name.clone(),
                reason: source.to_string(),
            },
            DevelopError::Store(error) => error.into(),
            DevelopError::Look(error) => error.into(),
            DevelopError::Stamp(error) => Self::Other(error.to_string()),
            DevelopError::Cancelled | DevelopError::Crashed => Self::Stopped,
        }
    }
}

impl From<&NotifyError> for Problem {
    fn from(error: &NotifyError) -> Self {
        match error {
            NotifyError::TurnedOff => Self::NotificationsOff,
            NotifyError::Failed(reason) => Self::Other(reason.clone()),
        }
    }
}

macro_rules! details_only {
    ($($error:ty),*) => {$(
        impl From<&$error> for Problem {
            fn from(error: &$error) -> Self {
                Self::Other(error.to_string())
            }
        }
    )*};
}
details_only!(
    TokenError,
    NetworkStoreError,
    SettingsError,
    TrashError,
    ShareError
);
