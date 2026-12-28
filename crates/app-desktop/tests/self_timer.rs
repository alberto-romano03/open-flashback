//! The self-timer against the simulated camera.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

mod setup;

use std::sync::{Arc, mpsc};
use std::time::Duration;

use flashback_core::app::{App, Command, Event, Nearby, TransferOutcome};
use flashback_core::messages::{Notice, Problem, Task};
use flashback_core::protocol::gatt::WifiMode;
use flashback_core::self_timer::{Order, Update};
use flashback_core::transfer::{self, Wanted};
use flashback_platform_windows::clock::SystemClock;
use flashback_ports::camera::{BluetoothError, LinkError};
use setup::{OWNER, Setup, jpg_file, raw_file, setup};

struct Running {
    setup: Setup,
    app: App,
    events: mpsc::Receiver<Event>,
}

/// A camera with two photos that belongs to this app.
fn start(change: impl FnOnce(&mut Setup)) -> Running {
    let mut setup = setup();
    setup.services.camera.tokens.save(&OWNER).unwrap();
    setup.camera.change(|camera| {
        camera.raw = vec![raw_file(1), raw_file(2)];
        camera.jpg = vec![jpg_file(1), jpg_file(2)];
        camera.owner = Some(OWNER);
    });
    change(&mut setup);
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    Running { setup, app, events }
}

fn with_real_time(setup: &mut Setup) {
    setup.services.camera.clock = Arc::new(SystemClock::new().unwrap());
}

impl Running {
    fn start_timer(&self) {
        self.app.send(Command::StartSelfTimer(Order {
            device: self.setup.camera.device(),
            delay: 3,
        }));
    }

    fn wait<T>(&self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(20)).unwrap();
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    /// Every update until the end, without the countdown.
    fn updates(&self) -> Vec<Update> {
        let mut updates = Vec::new();
        self.wait(|event| {
            let Event::SelfTimer(update) = event else {
                return None;
            };
            let end = update == Update::Ended;
            if !matches!(update, Update::Counting(_)) {
                updates.push(update);
            }
            end.then_some(())
        });
        updates
    }

    fn log(&self) -> Vec<String> {
        let log = self.setup.camera.take_log().into_iter();
        log.filter(|line| line != "scan").collect()
    }
}

#[test]
fn takes_a_photo_and_disconnects() {
    let running = start(|_| ());
    running.app.send(Command::LookForCameras(true));
    let seen = |shots: u16, wound: bool| {
        running.wait(|event| match event {
            Event::Nearby(Nearby::Looking(cameras)) => cameras
                .first()
                .is_some_and(|camera| {
                    (camera.state.shots_remaining, camera.state.wound) == (shots, wound)
                })
                .then_some(()),
            _ => None,
        });
    };
    seen(25, true);
    running.setup.camera.take_log();
    running.start_timer();
    assert_eq!(
        running.updates(),
        [Update::Firing, Update::Taken, Update::Ended]
    );
    assert_eq!(
        running.log(),
        ["connect", "write fb00", "write fb11", "disconnect"]
    );
    // The search goes on and shows what changed.
    seen(24, false);
    assert_eq!(running.setup.camera.files().len(), 6);

    // Nobody wound the camera.
    running.start_timer();
    assert_eq!(
        running.updates(),
        [
            Update::Firing,
            Update::Failed(Problem::NotWound),
            Update::Ended
        ]
    );
    assert_eq!(running.log().last().unwrap(), "disconnect");
    assert_eq!(running.setup.camera.files().len(), 6);
}

#[test]
fn says_why_there_is_no_photo() {
    let failure = |running: &Running| {
        running.start_timer();
        let updates = running.updates();
        assert_eq!(updates.last(), Some(&Update::Ended));
        assert!(running.setup.camera.files().len() == 4);
        updates.into_iter().find_map(|update| match update {
            Update::Failed(reason) => Some(reason),
            _ => None,
        })
    };
    let running = start(|_| ());
    let camera = &running.setup.camera;
    camera.change(|camera| camera.owner = Some([7; 16]));
    assert_eq!(failure(&running), Some(Problem::NotOwner));
    assert_eq!(running.log(), ["connect", "write fb00", "disconnect"]);
    camera.change(|camera| camera.bluetooth = Some(BluetoothError::Off));
    let unreachable = Problem::Bluetooth(LinkError::Unreachable);
    assert_eq!(failure(&running), Some(unreachable));
}

#[test]
fn a_countdown_can_be_cancelled_and_ends_with_the_app() {
    let running = start(with_real_time);
    let counting = || {
        running.start_timer();
        running.wait(|event| (event == Event::SelfTimer(Update::Counting(3))).then_some(()));
    };
    counting();
    // A second one changes nothing.
    running.start_timer();
    running.app.send(Command::CancelSelfTimer);
    assert_eq!(running.updates(), [Update::Ended]);

    counting();
    drop(running.app);
    assert!(
        running.setup.camera.take_log().is_empty(),
        "never connected"
    );
}

/// They would use the radio, or the key, at the same time.
#[test]
fn a_transfer_and_a_new_key_wait_for_the_photo() {
    let running = start(with_real_time);
    running.start_timer();
    running.app.send(Command::NewKey);
    let busy = Notice::Failed(Task::SaveKey, Problem::TakingPhoto);
    running.wait(|event| (event == Event::Notice(busy.clone())).then_some(()));
    running.app.send(Command::Transfer(transfer::Order {
        device: running.setup.camera.device(),
        mode: WifiMode::Station,
        network: "Home".to_owned(),
        password: "home password".to_owned(),
        wanted: Wanted::Both,
        delete_after: false,
    }));
    let refused = TransferOutcome::Failed(Problem::TakingPhoto);
    running.wait(|event| (event == Event::TransferEnded(refused.clone())).then_some(()));
    assert_eq!(
        running.updates(),
        [Update::Firing, Update::Taken, Update::Ended]
    );
}
