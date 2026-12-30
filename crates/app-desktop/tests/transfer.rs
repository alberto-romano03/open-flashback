//! Whole transfers against the simulated camera, over a real local connection.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of a test may panic"
)]

mod setup;

use std::fs;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_adapters::fake::{Behaviour, FakeFile, FakeTokens};
use flashback_core::app::{App, Command, Event, Nearby, Outcome, TransferOutcome};
use flashback_core::messages::{Notice, Problem, Task};
use flashback_core::protocol::advert::Model;
use flashback_core::protocol::gatt::{WifiFailure, WifiMode};
use flashback_core::token::OwnerToken;
use flashback_core::transfer::{Order, Phase, Report, Update, Wanted};
use flashback_ports::camera::{BluetoothError, WebError, WifiError};
use flashback_ports::clock::Clock as _;
use flashback_ports::library::{RollFolder, RollId, RollStore as _};
use flashback_ports::owner::{TokenError, TokenStore};
use flashback_ports::settings::Settings;
use setup::{OWNER, Setup, jpg_file, raw_file, setup};

struct Running {
    setup: Setup,
    app: App,
    events: mpsc::Receiver<Event>,
}

/// Three photos on a camera that belongs to this app.
fn start() -> Running {
    start_with(|setup| setup.services.camera.tokens.save(&OWNER).unwrap())
}

fn start_with(change: impl FnOnce(&mut Setup)) -> Running {
    let mut setup = setup();
    setup.camera.change(|camera| {
        camera.raw = (1..=3).map(raw_file).collect();
        camera.jpg = (1..=3).map(jpg_file).collect();
        camera.owner = Some(OWNER);
        camera.wifi_password = Some("home password".to_owned());
    });
    change(&mut setup);
    let (app, events) = launch(&setup);
    Running { setup, app, events }
}

fn launch(setup: &Setup) -> (App, mpsc::Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    (app, events)
}

impl Running {
    fn restart(&mut self) {
        (self.app, self.events) = launch(&self.setup);
    }

    fn wait<T>(&self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(20)).unwrap();
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    fn order(&self, mode: WifiMode) -> Order {
        Order {
            device: self.setup.camera.device(),
            mode,
            network: "Home".to_owned(),
            password: "home password".to_owned(),
            wanted: Wanted::Both,
            delete_after: false,
        }
    }

    fn outcome(&self) -> TransferOutcome {
        self.wait(|event| match event {
            Event::TransferEnded(outcome) => Some(outcome),
            _ => None,
        })
    }

    fn run(&self, order: Order) -> TransferOutcome {
        self.app.send(Command::Transfer(order));
        self.outcome()
    }

    fn done(&self, order: Order) -> Report {
        match self.run(order) {
            TransferOutcome::Done(report) => report,
            other => panic!("{other:?}"),
        }
    }

    fn failure(&self, order: Order) -> Problem {
        match self.run(order) {
            TransferOutcome::Failed(reason) => reason,
            other => panic!("{other:?}"),
        }
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let folder = self.setup.store.roll_dir(&roll_id()).join(folder);
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn roll_id() -> RollId {
    RollId::new("roll-2026-08-15-123456789").unwrap()
}

/// The setup steps and what the camera is asked, without the repetition of
/// the single files.
fn steps(log: Vec<String>) -> Vec<String> {
    log.into_iter()
        .filter(|line| line != "scan" && !line.ends_with(".DNG") && !line.ends_with(".JPG"))
        .collect()
}

/// How every session on the camera's network ends.
const END: [&str; 3] = ["POST /terminate", "restore network", "disconnect"];

/// The app was updated between two transfers of one day.
#[test]
fn a_roll_with_an_older_name_goes_on() {
    let older = RollId::new("123456789_20260815").unwrap();
    let running = start_with(|setup| {
        setup.services.camera.tokens.save(&OWNER).unwrap();
        assert_eq!(setup.add_roll(15, 1), older);
        let dir = setup.store.roll_dir(&older);
        for (name, before) in [
            ("Original DNG", "raw"),
            ("Original JPEG", "jpg"),
            ("Developed", "dev"),
        ] {
            fs::rename(dir.join(name), dir.join(before)).unwrap();
        }
    });
    running.done(running.order(WifiMode::Station));
    let store = &running.setup.store;
    assert_eq!(store.list().unwrap().rolls.len(), 1);
    assert_eq!(running.setup.roll(&older).frames.len(), 4);
    let dir = store.roll_dir(&older);
    assert_eq!(fs::read_dir(dir.join("raw")).unwrap().count(), 3);
    assert_eq!(fs::read_dir(dir.join("jpg")).unwrap().count(), 4);
    assert!(!dir.join("Original DNG").exists());
}

#[test]
fn photos_arrive_over_the_home_network() {
    let running = start();
    let report = running.done(running.order(WifiMode::Station));
    assert_eq!(
        report,
        Report {
            downloaded: 6,
            ..Report::default()
        }
    );

    let roll = running.setup.roll(&roll_id());
    assert_eq!(roll.frames.len(), 3);
    assert_eq!(roll.film_type_name.as_deref(), Some("#flashbackgold"));
    assert!(
        roll.frames
            .iter()
            .all(|frame| frame.dng_downloaded && frame.jpg_downloaded)
    );
    assert_eq!(
        running.names("Original DNG"),
        ["SN_1.DNG", "SN_2.DNG", "SN_3.DNG"]
    );
    let copy = running
        .setup
        .store
        .file_path(&roll_id(), RollFolder::Jpg, "SN_2.JPG")
        .unwrap();
    assert_eq!(fs::read(copy).unwrap(), *jpg_file(2).bytes);

    assert_eq!(
        steps(running.setup.camera.take_log()),
        [
            "connect",
            "write fb00",
            "write fb23",
            "write fb01",
            "write fb05",
            "write fb06",
            "write fb04",
            "GET /camera",
            "GET /params",
            "GET /files/",
            "GET /files/UNPROCESSED_JPG/",
            "POST /terminate",
            "disconnect",
        ]
    );
    assert_eq!(
        running.setup.camera.files().len(),
        6,
        "nothing may be deleted"
    );
}

/// The order at the end matters: network first, Bluetooth last.
#[test]
fn photos_arrive_over_the_cameras_network() {
    let running = start();
    let report = running.done(running.order(WifiMode::AccessPoint));
    assert_eq!(report.downloaded, 6);
    let log = steps(running.setup.camera.take_log());
    assert_eq!(log[7], "join Home");
    assert_eq!(log[log.len() - 3..], END);
}

/// The camera only counts its photos again when the session ends properly.
#[test]
fn the_shot_counter_is_reset_after_deleting() {
    for (wanted, downloaded) in [(Wanted::Both, 6), (Wanted::Raw, 3), (Wanted::Jpg, 3)] {
        resets_the_shot_counter(wanted, downloaded);
    }
}

fn resets_the_shot_counter(wanted: Wanted, downloaded: usize) {
    let running = start();
    let shots = |wanted: u16| {
        running.wait(|event| match event {
            Event::Nearby(Nearby::Looking(cameras)) => cameras
                .first()
                .is_some_and(|camera| camera.state.shots_remaining == wanted)
                .then_some(()),
            _ => None,
        });
    };
    running.app.send(Command::LookForCameras(true));
    shots(24);
    let order = Order {
        wanted,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order);
    // A photo is deleted as a whole, whichever part of it was wanted.
    assert_eq!((report.downloaded, report.deleted), (downloaded, 6));
    let log = running.setup.camera.take_log();
    let at = |wanted: &str| log.iter().rposition(|line| line == wanted).unwrap();
    let last_delete = log
        .iter()
        .rposition(|line| line.starts_with("DELETE"))
        .unwrap();
    let first_jpg = log
        .iter()
        .position(|line| line.starts_with("DELETE /files/UNPROCESSED_JPG/"));
    assert!(log[..first_jpg.unwrap()].contains(&"DELETE /files/SN_3.DNG".to_owned()));
    assert!(last_delete < at("POST /terminate") && at("POST /terminate") < at("disconnect"));
    shots(27);
}

#[test]
fn the_cameras_usual_address_is_used_when_it_reports_none() {
    let running = start();
    running
        .setup
        .camera
        .change(|camera| camera.reports_address = false);
    assert_eq!(
        running
            .done(running.order(WifiMode::AccessPoint))
            .downloaded,
        6
    );
    // On the home network nobody knows where the camera is.
    let reason = running.failure(running.order(WifiMode::Station));
    assert_eq!(reason, Problem::CameraWifiTimeout);
}

#[test]
fn a_second_transfer_skips_what_is_here_and_adds_the_rest() {
    let running = start();
    running.done(running.order(WifiMode::Station));
    running.app.send(Command::Develop(roll_id(), None));
    running.wait(|event| {
        matches!(
            event,
            Event::Developed {
                outcome: Outcome::Done(_),
                ..
            }
        )
        .then_some(())
    });
    running
        .app
        .send(Command::Rename(roll_id(), "Summer".to_owned()));
    // One copy is damaged, and there is a new photo.
    let damaged = running
        .setup
        .store
        .file_path(&roll_id(), RollFolder::Raw, "SN_1.DNG")
        .unwrap();
    fs::write(damaged, b"II*\0 short").unwrap();
    running
        .setup
        .camera
        .change(|camera| camera.jpg.push(jpg_file(4)));

    let report = running.done(running.order(WifiMode::Station));
    assert_eq!(
        report,
        Report {
            downloaded: 2,
            skipped: 5,
            ..Report::default()
        }
    );
    let roll = running.setup.roll(&roll_id());
    assert_eq!(
        (roll.frames.len(), roll.name.as_deref()),
        (4, Some("Summer"))
    );
    assert_eq!(
        roll.frames
            .iter()
            .filter(|frame| !frame.developed.is_empty())
            .count(),
        3
    );
    assert!(!roll.developed, "the new photo waits in the Lab");
}

#[test]
fn nothing_is_deleted_if_a_file_failed() {
    let running = start();
    running.setup.camera.change(|camera| {
        camera.cut_off = vec![("SN_1.DNG".to_owned(), 2), ("SN_2.DNG".to_owned(), 1)];
        // Not a photo, although it says so.
        camera.jpg[0].bytes = b"nothing useful".to_vec().into();
    });
    let order = Order {
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order.clone());
    let failed: Vec<_> = report.failed.iter().map(|(name, _)| &**name).collect();
    assert_eq!(failed, ["SN_1.DNG", "SN_1.JPG"]);
    assert_eq!((report.downloaded, report.deleted), (4, 0));
    assert!(report.kept_all);
    assert_eq!(running.setup.camera.files().len(), 6);
    let log = running.setup.camera.take_log();
    assert!(!log.iter().any(|line| line.starts_with("DELETE")));
    assert_eq!(
        running.names("Original DNG"),
        ["SN_2.DNG", "SN_3.DNG"],
        "no leftovers"
    );

    let roll = running.setup.roll(&roll_id());
    let first = roll
        .frames
        .iter()
        .find(|frame| frame.dng_name == "SN_1.DNG")
        .unwrap();
    assert!(!first.dng_downloaded && !first.jpg_downloaded);

    // The next attempt gets the rest, and only then the camera is emptied.
    running.setup.camera.change(|camera| {
        camera.jpg[0] = jpg_file(1);
        camera.protected.insert("SN_3.JPG".to_owned());
    });
    let report = running.done(order);
    assert_eq!((report.downloaded, report.skipped), (2, 4));
    assert_eq!((report.deleted, report.not_deleted), (5, 1));
    assert!(!report.kept_all);
    assert_eq!(running.setup.camera.files(), ["SN_3.JPG"]);
}

#[test]
fn nothing_is_deleted_if_the_connection_is_lost_or_cancelled() {
    let running = start();
    let order = Order {
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    running
        .setup
        .camera
        .change(|camera| camera.dies_after = Some(4));
    assert_eq!(running.failure(order.clone()), Problem::ConnectionLost);
    assert_eq!(running.setup.camera.files().len(), 6);

    running
        .setup
        .camera
        .change(|camera| camera.dies_after = None);
    slow(&running);
    running.app.send(Command::Transfer(order));
    wait_for_download(&running);
    running.app.send(Command::CancelTransfer);
    assert_eq!(running.outcome(), TransferOutcome::Cancelled);
    let log = running.setup.camera.take_log();
    assert!(!log.iter().any(|line| line.starts_with("DELETE")));
    assert_eq!(running.setup.camera.files().len(), 4);
}

#[test]
fn only_the_dngs() {
    let running = start();
    let order = Order {
        wanted: Wanted::Raw,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order);
    assert_eq!((report.downloaded, report.deleted), (3, 0));
    assert_eq!(running.names("Original DNG").len(), 3);
    assert!(running.names("Original JPEG").is_empty());
    assert_eq!(running.setup.camera.files().len(), 6);
    let log = running.setup.camera.take_log();
    assert!(!log.iter().any(|line| line == "GET /files/UNPROCESSED_JPG/"));

    // Films cannot use this roll, but its files can be shown.
    let can_develop = || {
        running.app.send(Command::Refresh);
        running.wait(|event| match event {
            Event::Library(rolls) => Some(rolls[0].can_develop),
            _ => None,
        })
    };
    running.app.send(Command::ShowFolder(roll_id()));
    running.app.send(Command::Develop(roll_id(), None));
    running.wait(|event| match event {
        Event::Developed {
            outcome: Outcome::Failed(_),
            ..
        } => Some(()),
        _ => None,
    });
    let note = running.setup.folder.path().join("shown.txt");
    assert!(
        fs::read_to_string(note)
            .unwrap()
            .ends_with("roll-2026-08-15-123456789")
    );

    // The JPEGs that stayed on the camera complete the same roll.
    let order = Order {
        wanted: Wanted::Jpg,
        ..running.order(WifiMode::Station)
    };
    assert_eq!(running.done(order).downloaded, 3);
    let roll = running.setup.roll(&roll_id());
    assert_eq!(roll.frames.len(), 3);
    running
        .app
        .send(Command::Rename(roll_id(), "Again".to_owned()));
    assert!(can_develop());
}

#[test]
fn only_the_jpegs() {
    let running = start();
    let order = Order {
        wanted: Wanted::Jpg,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    // Without a list there is nothing to do, and nothing to delete.
    let status = |status| {
        let camera = &running.setup.camera;
        camera.change(|camera| camera.jpg_folder_status = status);
    };
    status(500);
    running.failure(order.clone());
    assert_eq!(running.setup.camera.files().len(), 6);
    status(200);

    let report = running.done(order);
    assert_eq!((report.downloaded, report.deleted), (3, 6));
    assert!(running.names("Original DNG").is_empty());
}

/// Seen on a real camera: its JPEGs were deleted before, but not its DNGs. Its
/// number of shots stayed too low until they were gone.
#[test]
fn dngs_without_a_jpeg_are_saved_before_they_are_deleted() {
    let running = start();
    let camera = &running.setup.camera;
    camera.change(|camera| {
        camera.jpg.remove(1);
    });
    let order = Order {
        wanted: Wanted::Jpg,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    // One that does not arrive keeps everything on the camera.
    camera.change(|camera| camera.cut_off = vec![("SN_2.DNG".to_owned(), 2)]);
    let report = running.done(order.clone());
    assert_eq!((report.downloaded, report.deleted), (2, 0));
    assert!(report.kept_all && camera.files().len() == 5);

    let report = running.done(order.clone());
    assert_eq!((report.downloaded, report.skipped), (1, 2));
    assert_eq!(report.deleted, 5);
    assert_eq!(running.names("Original DNG"), ["SN_2.DNG"]);
    assert!(camera.files().is_empty());
    assert_eq!(running.failure(order.clone()), Problem::NoPhotos);

    // Without deleting, nobody asked for DNGs.
    camera.change(|camera| camera.raw = vec![raw_file(4)]);
    let keep = Order {
        delete_after: false,
        ..order
    };
    assert_eq!(running.failure(keep), Problem::OnlyDngs);
    assert_eq!(camera.files(), ["SN_4.DNG"]);
}

#[test]
fn nothing_is_deleted_if_the_other_halves_are_unknown() {
    let running = start();
    let camera = &running.setup.camera;
    camera.change(|camera| camera.jpg_folder_status = 500);
    let order = Order {
        wanted: Wanted::Raw,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order);
    assert_eq!((report.downloaded, report.deleted), (3, 0));
    assert!(report.kept_all);
    assert_eq!(camera.files().len(), 6);
}

#[test]
fn networks_are_saved_once_they_work() {
    let running = start();
    let networks = |running: &Running| {
        running.wait(|event| match event {
            Event::Networks(names) => Some(names),
            _ => None,
        })
    };
    assert!(networks(&running).is_empty());
    let store = running.setup.services.camera.networks.clone();
    let order = |name: &str, password: &str| Order {
        network: name.to_owned(),
        password: password.to_owned(),
        ..running.order(WifiMode::Station)
    };
    running.failure(order("Home", "wrong"));
    running.run(running.order(WifiMode::AccessPoint));
    assert!(store.load().unwrap().is_empty(), "nothing worth saving");

    for name in ["Home", "Garden", "Home"] {
        running.done(order(name, "home password"));
    }
    let names: Vec<_> = store
        .load()
        .unwrap()
        .into_iter()
        .map(|network| network.name)
        .collect();
    assert_eq!(names, ["Home", "Garden"], "the last one first, once each");

    running
        .app
        .send(Command::TransferWithSaved(order("Garden", "")));
    assert!(matches!(running.outcome(), TransferOutcome::Done(_)));
    assert_eq!(store.load().unwrap()[0].name, "Garden");

    running
        .app
        .send(Command::ForgetNetwork("Garden".to_owned()));
    assert_eq!(networks(&running), ["Home"]);
    running
        .app
        .send(Command::TransferWithSaved(order("Garden", "")));
    match running.outcome() {
        TransferOutcome::Failed(reason) => assert_eq!(reason, Problem::NetworkForgotten),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_phases_follow_each_other() {
    let running = start();
    let order = Order {
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    running.app.send(Command::Transfer(order));
    let mut phases = Vec::new();
    running.wait(|event| match event {
        Event::Transfer(Update::Progress(progress)) => {
            if phases.last() != Some(&progress.phase) {
                phases.push(progress.phase);
            }
            None
        }
        Event::Transfer(Update::NetworkWorks) => panic!("this is for the engine only"),
        Event::TransferEnded(_) => Some(()),
        _ => None,
    });
    let all = [
        Phase::Connecting,
        Phase::Wifi,
        Phase::Listing,
        Phase::Downloading,
        Phase::Deleting,
    ];
    assert_eq!(phases, all);
}

#[test]
fn nothing_is_deleted_if_the_jpgs_are_unknown() {
    let running = start();
    running
        .setup
        .camera
        .change(|camera| camera.jpg_folder_status = 500);
    let order = Order {
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order);
    assert_eq!(
        (report.downloaded, report.failed.len(), report.deleted),
        (3, 1, 0)
    );
    assert!(report.kept_all);
    assert_eq!(running.setup.camera.files().len(), 6);
}

#[test]
fn the_camera_gets_the_local_time() {
    let running = start();
    let camera = &running.setup.camera;
    camera.change(|camera| camera.refuses_clock = true);
    let report = running.done(running.order(WifiMode::Station));
    assert_eq!((report.downloaded, report.failed.len()), (6, 0));
    assert_eq!(camera.time(), None);

    camera.change(|camera| camera.refuses_clock = false);
    running.done(running.order(WifiMode::Station));
    // Noon on 15 August 2026, which is today in these tests.
    assert_eq!(camera.time(), Some(1_786_795_200));
}

#[test]
fn without_a_list_of_dngs_the_jpgs_still_arrive() {
    let running = start();
    let camera = &running.setup.camera;
    camera.change(|camera| camera.raw_folder_status = 500);
    let order = |wanted| Order {
        wanted,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order(Wanted::Both));
    assert_eq!((report.downloaded, report.deleted), (3, 0));
    let unknown = Problem::Web(WebError::Status(500));
    assert_eq!(report.failed, [("DNG".to_owned(), unknown.clone())]);
    assert!(report.kept_all);

    let report = running.done(order(Wanted::Jpg));
    assert_eq!((report.skipped, report.deleted), (3, 0));
    assert!(report.kept_all);
    assert_eq!(running.failure(order(Wanted::Raw)), unknown);
    // Neither list: that is a failure and not an empty camera.
    camera.change(|camera| camera.jpg_folder_status = 500);
    assert_eq!(running.failure(order(Wanted::Both)), unknown);
    assert_eq!(camera.files().len(), 6);
}

#[test]
fn a_one75_with_a_long_roll_works_like_a_v2() {
    let running = start();
    let camera = &running.setup.camera;
    camera.change(|camera| {
        camera.model = 373;
        camera.variant = 1;
        camera.firmware = (9, 9);
        camera.roll_length = 54;
        camera.raw = (1..=54).map(raw_file).collect();
        camera.jpg = (1..=54).map(jpg_file).collect();
    });
    let shots_left = |shots: u16| {
        running.app.send(Command::LookForCameras(true));
        running.wait(|event| match event {
            Event::Nearby(Nearby::Looking(cameras)) => cameras
                .first()
                .is_some_and(|camera| {
                    let state = &camera.state;
                    assert_eq!((state.model, state.variant), (Model::One75, 1));
                    assert_eq!(state.roll_length, Some(54));
                    state.shots_remaining == shots
                })
                .then_some(()),
            _ => None,
        });
        running.app.send(Command::LookForCameras(false));
    };
    shots_left(0);
    let order = Order {
        wanted: Wanted::Jpg,
        delete_after: true,
        ..running.order(WifiMode::Station)
    };
    let report = running.done(order);
    assert_eq!((report.downloaded, report.failed.len()), (54, 0));
    assert!(camera.files().is_empty());
    shots_left(54);
}

#[test]
fn a_camera_without_sizes_params_or_jpg_folder_works() {
    let running = start();
    running.setup.camera.change(|camera| {
        camera.hide_sizes = true;
        camera.params = None;
        camera.unreadable_status = 3;
    });
    assert_eq!(running.done(running.order(WifiMode::Station)).downloaded, 6);
    assert_eq!(running.setup.roll(&roll_id()).film_type_name, None);

    let running = start();
    running
        .setup
        .camera
        .change(|camera| camera.jpg_folder_status = 404);
    let report = running.done(running.order(WifiMode::Station));
    assert_eq!((report.downloaded, report.failed.len()), (3, 0));
}

#[test]
fn problems_are_explained() {
    let running = start();
    let station = || running.order(WifiMode::Station);

    let order = Order {
        password: "wrong".to_owned(),
        ..station()
    };
    assert_eq!(
        running.failure(order),
        Problem::CameraWifi(WifiFailure(202))
    );
    let order = Order {
        password: String::new(),
        ..station()
    };
    assert_eq!(running.failure(order), Problem::FormIncomplete);

    running
        .setup
        .camera
        .change(|camera| camera.network_hidden = true);
    let reason = running.failure(running.order(WifiMode::AccessPoint));
    assert_eq!(reason, Problem::Wifi(WifiError::NotFound));

    running
        .setup
        .camera
        .change(|camera| camera.owner = Some([9; 16]));
    assert_eq!(running.failure(station()), Problem::NotOwner);
    let log = running.setup.camera.take_log();
    assert_eq!(
        log[log.len() - 2..],
        ["write fb00", "disconnect"],
        "nothing after a refusal"
    );

    running
        .setup
        .camera
        .change(|camera| *camera = Behaviour::default());
    assert_eq!(running.failure(station()), Problem::NoPhotos);

    running
        .setup
        .camera
        .change(|camera| camera.bluetooth = Some(BluetoothError::Off));
    assert!(matches!(running.failure(station()), Problem::Bluetooth(_)));
}

#[test]
fn a_lost_connection_keeps_what_arrived() {
    let running = start();
    running
        .setup
        .camera
        .change(|camera| camera.dies_after = Some(2));
    let reason = running.failure(running.order(WifiMode::Station));
    assert_eq!(reason, Problem::ConnectionLost);
    assert_eq!(running.names("Original DNG"), ["SN_1.DNG", "SN_2.DNG"]);
    assert_eq!(running.setup.roll(&roll_id()).frames.len(), 3);

    running
        .setup
        .camera
        .change(|camera| camera.dies_after = None);
    let report = running.done(running.order(WifiMode::Station));
    assert_eq!((report.downloaded, report.skipped), (4, 2));
}

#[test]
fn a_damaged_roll_is_never_overwritten() {
    let running = start();
    let folder = running.setup.store.roll_dir(&roll_id());
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("roll.json"), "{ damaged").unwrap();
    running.failure(running.order(WifiMode::Station));
    assert_eq!(
        fs::read_to_string(folder.join("roll.json")).unwrap(),
        "{ damaged"
    );
    assert!(running.names("Original DNG").is_empty());
}

/// Slow enough that a transfer takes minutes.
fn slow(running: &Running) {
    running.setup.camera.change(|camera| {
        camera.raw = vec![FakeFile {
            name: "SN_1.DNG".to_owned(),
            bytes: [b"II*\0".to_vec(), vec![0; 60 * 1024 * 1024]]
                .concat()
                .into(),
        }];
        camera.slowness = Duration::from_millis(100);
    });
}

fn wait_for_download(running: &Running) {
    running.wait(|event| match event {
        Event::Transfer(Update::Progress(progress)) if progress.current_part > 0.0 => Some(()),
        _ => None,
    });
}

#[test]
fn cancelling_cleans_up_at_once() {
    let running = start();
    slow(&running);
    running
        .app
        .send(Command::Transfer(running.order(WifiMode::AccessPoint)));
    wait_for_download(&running);
    running.app.send(Command::Delete(roll_id()));
    running.app.send(Command::CancelTransfer);
    assert_eq!(running.outcome(), TransferOutcome::Cancelled);
    assert!(running.names("Original DNG").is_empty(), "no leftovers");
    let log = running.setup.camera.take_log();
    assert_eq!(log[log.len() - 3..], END);
}

#[test]
fn closing_the_app_restores_the_network() {
    let running = start();
    slow(&running);
    running
        .app
        .send(Command::Transfer(running.order(WifiMode::AccessPoint)));
    wait_for_download(&running);
    let Running { setup, app, .. } = running;
    drop(app);
    let log = setup.camera.take_log();
    assert_eq!(log[log.len() - 3..], END);
}

/// The Flutter app had a bug here: it never searched again after a transfer.
#[test]
fn the_search_pauses_during_a_transfer_and_continues() {
    let running = start();
    let camera = || {
        running.wait(|event| match event {
            Event::Nearby(Nearby::Looking(cameras)) => cameras.into_iter().next(),
            _ => None,
        })
    };
    running.app.send(Command::LookForCameras(true));
    let found = camera();
    assert_eq!(
        (found.state.serial, found.state.battery_percent),
        (123_456_789, 87)
    );

    running.done(running.order(WifiMode::Station));
    camera();
    let log = running.setup.camera.take_log();
    let scans: Vec<_> = (0..log.len()).filter(|line| log[*line] == "scan").collect();
    assert_eq!(
        scans,
        [0, log.len() - 1],
        "one before and one after: {log:?}"
    );

    running
        .setup
        .camera
        .change(|camera| camera.bluetooth = Some(BluetoothError::Off));
    running.wait(|event| {
        (event == Event::Nearby(Nearby::Unavailable(BluetoothError::Off))).then_some(())
    });
    running
        .setup
        .camera
        .change(|camera| camera.bluetooth = None);
    running.app.send(Command::LookForCameras(true));
    camera();
}

#[test]
fn the_first_start_makes_a_key_that_owns_the_camera() {
    let mut running = start_with(|_| ());
    let owner = |running: &Running| {
        running.wait(|event| match event {
            Event::Owner(key) => Some(key.map(|key| *key.as_bytes())),
            _ => None,
        })
    };
    let owner_of_camera = |running: &Running| {
        let mut owner = None;
        running.setup.camera.change(|camera| owner = camera.owner);
        owner
    };
    let first = Some(FakeTokens::FIRST);
    assert_eq!(owner(&running), first);
    assert_eq!(running.setup.services.camera.tokens.load().unwrap(), first);

    // A camera without an owner takes the key.
    running.setup.camera.change(|camera| camera.owner = None);
    running.done(running.order(WifiMode::Station));
    assert_eq!(owner_of_camera(&running), first);

    // The next start uses the same one.
    running.restart();
    assert_eq!(owner(&running), first);
    running.done(running.order(WifiMode::Station));

    // The camera refuses another key until somebody resets it.
    running.app.send(Command::NewKey);
    let second = owner(&running);
    assert!(second.is_some() && second != first);
    let refusal = running.failure(running.order(WifiMode::Station));
    assert_eq!(refusal, Problem::NotOwner);
    running.setup.camera.change(|camera| camera.owner = None);
    running.done(running.order(WifiMode::Station));
    assert_eq!(owner_of_camera(&running), second);

    // The key of another device works without a reset.
    running
        .setup
        .camera
        .change(|camera| camera.owner = Some(OWNER));
    let key = OwnerToken::from_bytes(OWNER);
    assert!(!format!("{:?}", Command::UseKey(key.clone())).contains("107"));
    running.app.send(Command::UseKey(key));
    assert_eq!(owner(&running), Some(OWNER));
    running.done(running.order(WifiMode::Station));
}

/// Storage that does not work.
struct BrokenTokens {
    readable: bool,
}

impl TokenStore for BrokenTokens {
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError> {
        if self.readable {
            Ok(None)
        } else {
            Err(TokenError("damaged".to_owned()))
        }
    }

    fn save(&self, _token: &[u8; 16]) -> Result<(), TokenError> {
        assert!(self.readable, "a key that cannot be read is not replaced");
        Err(TokenError("disk full".to_owned()))
    }

    fn clear(&self) -> Result<(), TokenError> {
        panic!("nobody asked for this");
    }
}

/// A camera would belong to a key that is gone tomorrow.
#[test]
fn a_key_that_cannot_be_kept_is_never_shown_to_a_camera() {
    for (readable, task) in [(true, Task::SaveKey), (false, Task::ReadKey)] {
        let running = start_with(|setup| {
            setup.services.camera.tokens = Arc::new(BrokenTokens { readable });
        });
        let failed = running.wait(|event| match event {
            Event::Notice(Notice::Failed(task, _)) => Some(task),
            _ => None,
        });
        assert_eq!(failed, task);
        running.wait(|event| (event == Event::Owner(None)).then_some(()));
        running.setup.camera.take_log();
        let reason = running.failure(running.order(WifiMode::Station));
        assert_eq!(reason, Problem::NoKey);
        assert!(running.setup.camera.take_log().is_empty());
    }
}

#[test]
fn photos_of_the_film_mode_wait_a_day() {
    let running = start();
    let film = |film_mode| {
        running.app.send(Command::SaveSettings(Settings {
            film_mode,
            ..Settings::default()
        }));
    };
    let order = |wanted| Order {
        wanted,
        ..running.order(WifiMode::Station)
    };
    let ready_at = || running.setup.roll(&roll_id()).ready_at;

    // Negatives need no lab.
    film(true);
    assert_eq!(running.done(order(Wanted::Raw)).hours_left, None);
    assert_eq!(ready_at(), None);
    assert_eq!(running.done(order(Wanted::Both)).hours_left, Some(24));
    let first = ready_at().unwrap();

    // Neither the same photos nor the other mode change the time.
    running.setup.clock.sleep(Duration::from_secs(3 * 60 * 60));
    assert_eq!(running.done(order(Wanted::Both)).hours_left, Some(21));
    film(false);
    running
        .setup
        .camera
        .change(|camera| camera.jpg.push(jpg_file(4)));
    assert_eq!(running.done(order(Wanted::Both)).hours_left, Some(21));
    assert_eq!(ready_at(), Some(first));

    // New photos need a new day.
    film(true);
    running
        .setup
        .camera
        .change(|camera| camera.jpg.push(jpg_file(5)));
    assert_eq!(running.done(order(Wanted::Both)).hours_left, Some(24));
    assert!(ready_at().unwrap() > first);
}

#[test]
fn a_cancelled_transfer_does_not_shorten_the_wait() {
    let running = start();
    running.app.send(Command::SaveSettings(Settings {
        film_mode: true,
        ..Settings::default()
    }));
    running.setup.camera.change(|camera| {
        camera.slowness = Duration::from_millis(100);
        camera.jpg = (1..=8).map(jpg_file).collect();
    });
    let wanted = Wanted::Jpg;
    let order = running.order(WifiMode::Station);
    running
        .app
        .send(Command::Transfer(Order { wanted, ..order }));
    running.wait(|event| match event {
        Event::Transfer(Update::Progress(progress)) if progress.files_done > 1 => Some(()),
        _ => None,
    });
    running.app.send(Command::CancelTransfer);
    assert_eq!(running.outcome(), TransferOutcome::Cancelled);
    assert!(running.setup.roll(&roll_id()).ready_at.is_some());
}
