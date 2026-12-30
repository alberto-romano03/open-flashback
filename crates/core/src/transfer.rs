//! Moves the photos from the camera to the library.
//!
//! Bluetooth stays connected from the first to the last step, because the
//! camera leaves the Wi-Fi as soon as the connection drops.

use std::collections::HashSet;
use std::fmt;
use std::net::Ipv4Addr;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use flashback_ports::camera::{
    Bluetooth, CameraLink, CameraWeb, DeviceId, JoinedWifi, LinkError, WebError, WifiError,
    WifiJoiner,
};
use flashback_ports::clock::Clock;
use flashback_ports::library::{Roll, RollFolder, RollId, RollStore, StoreError};

use crate::library::{new_roll, older_roll_id, roll_id};
use crate::messages::{Line, Problem, Step};
use crate::protocol::gatt::{
    ACCESS_POINT_ADDRESS, Characteristic, ERROR_NOT_OWNER, SERVICE, WifiFailure, WifiMode,
    WifiStatus, set_clock, wifi_setup,
};
use crate::protocol::http::{
    CAMERA_PATH, CameraInfo, PARAMS_PATH, ReplyError, RollParams, TERMINATE_PATH, parse_listing,
};
use crate::protocol::media::{BadFile, MediaKind, RemoteFile, local_name};
use crate::token::OwnerToken;

const WIFI_TIMEOUT: Duration = Duration::from_secs(30);
const REACHABLE_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_EVERY: Duration = Duration::from_secs(1);
const ATTEMPTS: usize = 2;
const RETRY_AFTER: Duration = Duration::from_millis(500);
/// Progress within a file is reported this often.
const REPORT_EVERY: Duration = Duration::from_millis(100);
/// Waiting is cut into pieces of this length, to notice when the user cancels.
const NAP: Duration = Duration::from_millis(100);

/// Name and password that are suggested for the camera's own network.
pub const ACCESS_POINT_NAME: &str = "FlashbackCam";
pub const ACCESS_POINT_PASSWORD: &str = "flashbackcam";
/// WPA2 does not allow shorter passwords.
const SHORTEST_PASSWORD: usize = 8;

/// Which files to fetch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Wanted {
    #[default]
    Both,
    /// Only the DNGs.
    Raw,
    /// Only the JPEGs.
    Jpg,
}

impl Wanted {
    /// The kind that stays behind, if any.
    fn left_out(self) -> Option<MediaKind> {
        match self {
            Self::Both => None,
            Self::Raw => Some(MediaKind::Jpg),
            Self::Jpg => Some(MediaKind::Raw),
        }
    }

    fn includes(self, kind: MediaKind) -> bool {
        match self {
            Self::Both => true,
            Self::Raw => kind == MediaKind::Raw,
            Self::Jpg => kind == MediaKind::Jpg,
        }
    }
}

/// What the user filled in.
#[derive(Clone, PartialEq, Eq)]
pub struct Order {
    pub device: DeviceId,
    pub mode: WifiMode,
    /// The network to join, or the one the camera should open.
    pub network: String,
    pub password: String,
    pub wanted: Wanted,
    /// Delete photos from the camera once they are safely here. A photo goes
    /// as a whole, with the file that was not wanted: the camera counts its
    /// DNGs, so its number of shots would stay too low otherwise. For the same
    /// reason, DNGs that have no JPEG are fetched and deleted with
    /// [`Wanted::Jpg`].
    pub delete_after: bool,
}

impl fmt::Debug for Order {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Order({:?}, delete: {})", self.mode, self.delete_after)
    }
}

impl Order {
    /// Finds mistakes before the camera is involved.
    pub fn check(&self) -> Result<(), Problem> {
        if self.network.is_empty() || self.password.is_empty() {
            Err(Problem::FormIncomplete)
        } else if self.mode == WifiMode::AccessPoint && self.password.len() < SHORTEST_PASSWORD {
            Err(Problem::PasswordTooShort)
        } else {
            Ok(())
        }
    }
}

/// The parts of the outside world that a transfer needs.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub bluetooth: &'a dyn Bluetooth,
    pub web: &'a dyn CameraWeb,
    pub wifi: Option<&'a dyn WifiJoiner>,
    pub store: &'a dyn RollStore,
    pub clock: &'a dyn Clock,
}

/// The parts of a transfer, in this order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Connecting,
    /// Until the camera can be reached.
    Wifi,
    Listing,
    Downloading,
    Deleting,
}

/// How far the transfer is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    pub step: Step,
    pub files_done: usize,
    /// 0 until the camera has listed its photos.
    pub files_total: usize,
    pub current_file: String,
    /// The part of the current file that has arrived, from 0 to 1.
    pub current_part: f32,
}

/// What [`run`] reports along the way.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Progress(Progress),
    /// A line for the log on screen.
    Line(Line),
    /// The camera joined the network at home, so name and password are right.
    NetworkWorks,
}

/// One file was handled; the roll's index must be updated.
#[derive(Debug, Clone)]
pub struct Record {
    pub id: RollId,
    /// The roll to start with if there is none yet.
    pub new_roll: Roll,
    pub file: RemoteFile,
    pub downloaded: bool,
}

/// The transfer reached its end, but maybe not every file made it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub downloaded: usize,
    /// They were here already.
    pub skipped: usize,
    /// Name and reason. If the JPEGs could not be listed, one entry stands for
    /// all of them.
    pub failed: Vec<(String, Problem)>,
    pub deleted: usize,
    /// Should have been deleted from the camera, but are still there.
    pub not_deleted: usize,
    /// Something failed, so nothing was deleted although it was asked for.
    pub kept_all: bool,
    /// Hours until the roll can be developed, if it has to wait.
    pub hours_left: Option<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("The transfer was cancelled")]
    Cancelled,
    #[error("The camera belongs to another key")]
    NotOwner,
    #[error("Bluetooth: {0}")]
    Link(#[from] LinkError),
    #[error("The camera is not on the Wi-Fi: {0}")]
    CameraWifi(WifiFailure),
    #[error("The camera did not get onto the Wi-Fi in time")]
    CameraWifiTimeout,
    #[error("The camera's own network cannot be used on this device")]
    NoJoiner,
    #[error("Wi-Fi: {0}")]
    Wifi(#[from] WifiError),
    #[error("The camera cannot be reached over Wi-Fi")]
    CameraUnreachable,
    #[error("{0}")]
    Web(#[from] WebError),
    #[error("{0}")]
    Reply(#[from] ReplyError),
    #[error("There are no photos on the camera")]
    NoPhotos,
    #[error("There are no JPEGs on the camera, only DNGs")]
    OnlyDngs,
    #[error("The connection to the camera was lost. Photos that already arrived are safe.")]
    ConnectionLost,
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("The transfer stopped unexpectedly")]
    Crashed,
}

/// Why one file did not arrive.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FileError {
    #[error(transparent)]
    Web(#[from] WebError),
    #[error(transparent)]
    Bad(#[from] BadFile),
    #[error("its name cannot be used here")]
    BadName,
    #[error("another photo has the same name")]
    SameName,
}

/// Runs a whole transfer. `record` must save the roll before it returns.
pub fn run(
    tools: Tools<'_>,
    order: &Order,
    token: &OwnerToken,
    cancel: &AtomicBool,
    record: &mut dyn FnMut(Record) -> Result<(), StoreError>,
    report: &mut dyn FnMut(Update),
) -> Result<Report, TransferError> {
    let mut run = Run {
        tools,
        order,
        cancel,
        report,
        progress: Progress::default(),
    };

    run.step(Phase::Connecting, Step::Connecting)?;
    // Declared first, so it is dropped last.
    let link = tools.bluetooth.connect(&order.device, SERVICE)?;
    let result = run.with_link(&*link, token, record);
    // The photos are done or given up; the network was restored already.
    drop(link);
    result
}

struct Run<'a> {
    tools: Tools<'a>,
    order: &'a Order,
    cancel: &'a AtomicBool,
    report: &'a mut dyn FnMut(Update),
    progress: Progress,
}

impl Run<'_> {
    fn check_cancelled(&self) -> Result<(), TransferError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(TransferError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn line(&mut self, line: Line) {
        (self.report)(Update::Line(line));
    }

    fn show(&mut self) {
        (self.report)(Update::Progress(self.progress.clone()));
    }

    fn step(&mut self, phase: Phase, step: Step) -> Result<(), TransferError> {
        self.check_cancelled()?;
        self.progress.phase = phase;
        self.progress.step = step;
        tracing::info!(?step, "transfer");
        self.show();
        self.line(Line::Step(step));
        Ok(())
    }

    fn wait(&self, duration: Duration) -> Result<(), TransferError> {
        let end = self.tools.clock.now() + duration;
        loop {
            self.check_cancelled()?;
            let left = end.saturating_sub(self.tools.clock.now());
            if left.is_zero() {
                return Ok(());
            }
            self.tools.clock.sleep(left.min(NAP));
        }
    }

    fn with_link(
        &mut self,
        link: &dyn CameraLink,
        token: &OwnerToken,
        record: &mut dyn FnMut(Record) -> Result<(), StoreError>,
    ) -> Result<Report, TransferError> {
        self.step(Phase::Wifi, Step::SettingUpWifi)?;
        let order = self.order;
        for write in wifi_setup(token, order.mode, &order.network, &order.password) {
            self.check_cancelled()?;
            match link.write(write.characteristic.uuid(), &write.value) {
                Err(LinkError::Refused(ERROR_NOT_OWNER)) => return Err(TransferError::NotOwner),
                result => result?,
            }
            if write.characteristic == Characteristic::Token {
                self.set_clock(link);
            }
        }

        let address = self.camera_address(link)?;
        // Restores the previous network when it is dropped, which happens
        // before Bluetooth disconnects.
        let _wifi = self.join_camera(address)?;
        let result = self.photos(address, record);
        if !matches!(result, Err(TransferError::ConnectionLost)) {
            self.end_session(address);
        }
        result
    }

    /// The camera writes its time into the photos. They are worth more than the
    /// right date, so a failure changes nothing.
    fn set_clock(&self, link: &dyn CameraLink) {
        let write = set_clock(&self.tools.clock.local());
        match link.write(write.characteristic.uuid(), &write.value) {
            Ok(()) => tracing::info!("the clock of the camera is set"),
            Err(error) => tracing::warn!(%error, "the clock of the camera was not set"),
        }
    }

    /// Without this the camera keeps showing the old number of shots after its
    /// photos were deleted, until it is switched off. The photos are safe by
    /// now, so a failure changes nothing.
    fn end_session(&self, address: Ipv4Addr) {
        match self.tools.web.post(address, TERMINATE_PATH) {
            Ok(()) => tracing::info!("the camera ended the session"),
            Err(error) => tracing::warn!(%error, "the camera did not confirm the end"),
        }
    }

    /// Waits until the camera is on the network and says where.
    fn camera_address(&mut self, link: &dyn CameraLink) -> Result<Ipv4Addr, TransferError> {
        self.step(Phase::Wifi, Step::WaitingForWifi)?;
        let end = self.tools.clock.now() + WIFI_TIMEOUT;
        while self.tools.clock.now() < end {
            match link.read(Characteristic::WifiStatus.uuid()) {
                Ok(data) => match WifiStatus::decode(&data) {
                    WifiStatus::Connected(address) => {
                        self.line(Line::CameraAddress(address));
                        if self.order.mode == WifiMode::Station {
                            (self.report)(Update::NetworkWorks);
                        }
                        return Ok(address);
                    }
                    WifiStatus::Failed(failure) => return Err(TransferError::CameraWifi(failure)),
                    WifiStatus::Waiting => {}
                },
                // The next attempt may work.
                Err(error) => self.line(Line::Problem(Problem::Bluetooth(error))),
            }
            self.wait(POLL_EVERY)?;
        }
        if self.order.mode == WifiMode::AccessPoint {
            // Normal in this mode: the camera has a fixed address there.
            self.line(Line::UsualAddress(ACCESS_POINT_ADDRESS));
            return Ok(ACCESS_POINT_ADDRESS);
        }
        Err(TransferError::CameraWifiTimeout)
    }

    /// Joins the camera's own network, if that was chosen.
    fn join_camera(
        &mut self,
        address: Ipv4Addr,
    ) -> Result<Option<Box<dyn JoinedWifi>>, TransferError> {
        if self.order.mode == WifiMode::Station {
            return Ok(None);
        }
        let joiner = self.tools.wifi.ok_or(TransferError::NoJoiner)?;
        self.step(Phase::Wifi, Step::JoiningCamera)?;
        let joined = joiner.join(&self.order.network, &self.order.password, self.cancel);
        let joined = match joined {
            Err(WifiError::Cancelled) => return Err(TransferError::Cancelled),
            joined => joined?,
        };
        let end = self.tools.clock.now() + REACHABLE_TIMEOUT;
        while self.tools.web.get(address, CAMERA_PATH).is_err() {
            if self.tools.clock.now() >= end {
                return Err(TransferError::CameraUnreachable);
            }
            self.wait(POLL_EVERY)?;
        }
        Ok(Some(joined))
    }

    fn photos(
        &mut self,
        address: Ipv4Addr,
        record: &mut dyn FnMut(Record) -> Result<(), StoreError>,
    ) -> Result<Report, TransferError> {
        let web = self.tools.web;
        self.step(Phase::Listing, Step::ReadingDetails)?;
        let info = CameraInfo::parse(&web.get(address, CAMERA_PATH)?)?;
        // For testers with another model. The serial number is private.
        tracing::info!(model = ?info.model_id, variant = ?info.variant_id, firmware = info.firmware_version, "the camera answers");
        let params = match web.get(address, PARAMS_PATH) {
            Ok(body) => RollParams::parse(&body).unwrap_or_default(),
            Err(error) => {
                tracing::warn!(%error, "no film details");
                RollParams::default()
            }
        };
        if let Some(film) = &params.film_type_name {
            self.line(Line::Film(film.clone()));
        }

        self.step(Phase::Listing, Step::ListingPhotos)?;
        let mut report = Report::default();
        let list = |kind: MediaKind| -> Result<Vec<RemoteFile>, TransferError> {
            let listing = parse_listing(&web.get(address, kind.folder())?)?;
            Ok(RemoteFile::select(kind, listing))
        };
        let wanted = self.order.wanted;
        let mut files = Vec::new();
        if wanted.includes(MediaKind::Raw) {
            match list(MediaKind::Raw) {
                Ok(raws) => files = raws,
                // The official app expects this from full cameras. The JPEGs
                // can still be fetched, and then nothing is deleted.
                Err(TransferError::Web(error @ WebError::Status(_))) if wanted == Wanted::Both => {
                    tracing::warn!(%error, "no list of DNGs");
                    report.failed.push(("DNG".to_owned(), Problem::Web(error)));
                }
                Err(error) => return Err(error),
            }
        }
        let jpgs = if wanted.includes(MediaKind::Jpg) {
            list(MediaKind::Jpg)
        } else {
            Ok(Vec::new())
        };
        match jpgs {
            Ok(jpgs) => files.extend(jpgs),
            // A camera without this folder has no JPGs.
            Err(TransferError::Web(WebError::Status(404))) => {}
            // There is nothing else to fetch.
            Err(error) if wanted == Wanted::Jpg || !report.failed.is_empty() => return Err(error),
            Err(error) => {
                tracing::warn!(%error, "no list of JPEGs");
                let problem = Problem::from(&error);
                self.line(Line::NoJpegList(problem.clone()));
                report.failed.push(("JPEG".to_owned(), problem));
            }
        }
        // The other halves of the photos. Looked up first, because a camera
        // that cannot say what it has must keep everything.
        let mut others = Vec::new();
        if let Some(kind) = wanted.left_out().filter(|_| self.order.delete_after) {
            match list(kind) {
                Ok(list) => {
                    let (paired, alone): (Vec<_>, Vec<_>) = list
                        .into_iter()
                        .partition(|other| files.iter().any(|file| file.same_photo(other)));
                    others = paired;
                    // A DNG without a JPEG is the only copy of its photo, and
                    // the camera counts it until it is gone. So it is fetched
                    // too. JPEGs without a DNG are not counted.
                    if kind == MediaKind::Raw {
                        files.extend(alone);
                    }
                }
                Err(TransferError::Web(WebError::Status(404))) if kind == MediaKind::Jpg => {}
                Err(error) => {
                    tracing::warn!(%error, ?kind, "no list of the files to delete");
                    let name = match kind {
                        MediaKind::Raw => "DNG",
                        MediaKind::Jpg => "JPEG",
                    };
                    report.failed.push((name.to_owned(), Problem::from(&error)));
                }
            }
        }
        if files.is_empty() && report.failed.is_empty() {
            let raws = wanted == Wanted::Jpg && !list(MediaKind::Raw)?.is_empty();
            return Err(if raws {
                TransferError::OnlyDngs
            } else {
                TransferError::NoPhotos
            });
        }

        let today = self.tools.clock.local();
        let mut id = roll_id(&info.serial_number, &today)
            .ok_or_else(|| StoreError::BadName(info.serial_number.clone()))?;
        // A damaged index must stop this before anything is downloaded.
        if self.tools.store.load(&id)?.is_none()
            // An earlier version of the app may have begun the roll of today.
            && let Some(older) = older_roll_id(&info.serial_number, &today)
            && self.tools.store.load(&older)?.is_some()
        {
            id = older;
        }
        let new_roll = new_roll(&info, &params, today);

        self.progress.files_total = files.len();
        self.step(Phase::Downloading, Step::Downloading)?;
        let mut safe = Vec::new();
        let mut used = HashSet::new();
        for file in files {
            self.check_cancelled()?;
            self.progress.current_file.clone_from(&file.name);
            self.progress.current_part = 0.0;
            self.show();
            let result = self.one_file(address, &id, &file, &mut used)?;
            let downloaded = result.is_ok();
            record(Record {
                id: id.clone(),
                new_roll: new_roll.clone(),
                file: file.clone(),
                downloaded,
            })?;
            match result {
                Ok(new) => {
                    if new {
                        report.downloaded += 1;
                        self.line(Line::Arrived(file.name.clone()));
                    } else {
                        report.skipped += 1;
                        self.line(Line::AlreadyHere(file.name.clone()));
                    }
                    safe.push(file);
                }
                Err(error) => {
                    tracing::warn!(name = %file.name, %error, "a file did not arrive");
                    let problem = Problem::from(&error);
                    self.line(Line::FileFailed(file.name.clone(), problem.clone()));
                    report.failed.push((file.name, problem));
                    // Otherwise every other file would take its time to fail.
                    if matches!(error, FileError::Web(WebError::Unreachable(_)))
                        && web.get(address, CAMERA_PATH).is_err()
                    {
                        return Err(TransferError::ConnectionLost);
                    }
                }
            }
            self.progress.files_done += 1;
        }
        self.progress.current_file.clear();
        self.progress.current_part = 0.0;
        self.show();

        // All or nothing: after any failure the next transfer finds the whole
        // roll on the camera again.
        report.kept_all = self.order.delete_after && !report.failed.is_empty();
        if report.kept_all {
            tracing::warn!(failed = report.failed.len(), "nothing is deleted");
        } else if self.order.delete_after {
            self.step(Phase::Deleting, Step::Deleting)?;
            others.retain(|other| safe.iter().any(|file| file.same_photo(other)));
            safe.append(&mut others);
            // The camera removes a JPEG without its DNG by itself, but not the
            // other way round.
            safe.sort_by_key(|file| file.kind != MediaKind::Raw);
            for file in safe {
                self.check_cancelled()?;
                match web.delete(address, &file.url_path()) {
                    // It was gone already.
                    Ok(()) | Err(WebError::Status(404)) => report.deleted += 1,
                    Err(error) => {
                        self.line(Line::StillOnCamera(file.name.clone(), Problem::Web(error)));
                        report.not_deleted += 1;
                    }
                }
            }
            let left = web.get(address, PARAMS_PATH).ok();
            let left = left.and_then(|body| RollParams::parse(&body).ok());
            tracing::info!(
                deleted = report.deleted,
                not_deleted = report.not_deleted,
                camera_counts = left.and_then(|params| params.captured_media),
                "photos deleted"
            );
        }
        Ok(report)
    }

    /// `true` if the file was downloaded, `false` if it was here already. The
    /// outer error ends the transfer, the inner one is about this file only.
    fn one_file(
        &mut self,
        address: Ipv4Addr,
        id: &RollId,
        file: &RemoteFile,
        used: &mut HashSet<String>,
    ) -> Result<Result<bool, FileError>, TransferError> {
        let folder = match file.kind {
            MediaKind::Raw => RollFolder::Raw,
            MediaKind::Jpg => RollFolder::Jpg,
        };
        let Some(name) = local_name(&file.name) else {
            return Ok(Err(FileError::BadName));
        };
        // Windows ignores case in file names.
        if !used.insert(name.to_lowercase()) {
            return Ok(Err(FileError::SameName));
        }
        let path = self.tools.store.file_path(id, folder, &name)?;
        if let Some(ends) = self.tools.store.ends(&path)?
            && file.verify(ends.length, &ends.head, &ends.tail).is_ok()
        {
            return Ok(Ok(false));
        }

        let mut attempt = 1;
        loop {
            let result = self.download(address, id, folder, &name, file)?;
            match result {
                Ok(()) => return Ok(Ok(true)),
                // Asking again would not change these.
                Err(FileError::Web(WebError::Status(404))) => return Ok(result.map(|()| true)),
                Err(error) if attempt >= ATTEMPTS => return Ok(Err(error)),
                Err(error) => {
                    self.line(Line::TryingAgain(name.clone(), (&error).into()));
                    attempt += 1;
                    self.wait(RETRY_AFTER)?;
                }
            }
        }
    }

    fn download(
        &mut self,
        address: Ipv4Addr,
        id: &RollId,
        folder: RollFolder,
        name: &str,
        file: &RemoteFile,
    ) -> Result<Result<(), FileError>, TransferError> {
        // Whatever is not finished disappears again.
        let mut target = self.tools.store.start_download(id, folder, name)?;
        let web = self.tools.web;
        let mut ends = Ends::default();
        let mut store_error = None;
        let mut reported = self.tools.clock.now();
        let result = web.download(address, &file.url_path(), &mut |piece| {
            if self.cancel.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            if let Err(error) = target.write(piece) {
                store_error = Some(error);
                return ControlFlow::Break(());
            }
            ends.add(piece);
            let now = self.tools.clock.now();
            if let Some(size) = file.size
                && now.saturating_sub(reported) >= REPORT_EVERY
            {
                reported = now;
                self.progress.current_part = (ends.length as f32 / size as f32).min(1.0);
                (self.report)(Update::Progress(self.progress.clone()));
            }
            ControlFlow::Continue(())
        });
        if let Some(error) = store_error {
            return Err(error.into());
        }
        self.check_cancelled()?;
        if let Err(error) = result {
            return Ok(Err(error.into()));
        }
        if let Err(error) = file.verify(ends.length, &ends.head, &ends.tail) {
            return Ok(Err(error.into()));
        }
        target.finish()?;
        Ok(Ok(()))
    }
}

/// Length, first and last bytes of a file while it arrives.
#[derive(Default)]
struct Ends {
    length: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Ends {
    const KEPT: usize = 4;

    fn add(&mut self, piece: &[u8]) {
        self.length += piece.len() as u64;
        let missing = Self::KEPT.saturating_sub(self.head.len()).min(piece.len());
        self.head.extend_from_slice(&piece[..missing]);
        self.tail
            .extend_from_slice(&piece[piece.len().saturating_sub(Self::KEPT)..]);
        let extra = self.tail.len().saturating_sub(Self::KEPT);
        self.tail.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_of_a_file_in_pieces() {
        let bytes: Vec<u8> = (0..23).collect();
        for size in 1..=23 {
            let mut ends = Ends::default();
            bytes.chunks(size).for_each(|piece| ends.add(piece));
            assert_eq!(ends.length, 23);
            assert_eq!(
                (&*ends.head, &*ends.tail),
                (&bytes[..4], &bytes[19..]),
                "{size}"
            );
        }
    }

    #[test]
    fn mistakes_in_the_form() {
        let order = |mode, network: &str, password: &str| Order {
            device: DeviceId("a".to_owned()),
            mode,
            network: network.to_owned(),
            password: password.to_owned(),
            wanted: Wanted::Both,
            delete_after: false,
        };
        assert!(order(WifiMode::Station, "home", "short").check().is_ok());
        assert!(order(WifiMode::Station, "", "password").check().is_err());
        assert!(order(WifiMode::Station, "home", "").check().is_err());
        assert!(
            order(WifiMode::AccessPoint, "cam", "1234567")
                .check()
                .is_err()
        );
        assert!(
            order(WifiMode::AccessPoint, "cam", "12345678")
                .check()
                .is_ok()
        );
        let secret = order(WifiMode::Station, "my home", "my password");
        assert!(!format!("{secret:?}").contains("my"));
    }
}
