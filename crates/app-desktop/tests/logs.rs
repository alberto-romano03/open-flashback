//! Nothing secret may reach the log, even at the most detailed level.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

mod setup;

use std::io;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flashback_core::app::{App, Command, Event};
use flashback_core::protocol::gatt::WifiMode;
use flashback_core::token::OwnerToken;
use flashback_core::transfer::{Order, Wanted};
use setup::{jpg_file, raw_file, setup};

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl io::Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn secrets_stay_out_of_the_log() {
    let written = Written::default();
    let writer = written.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .init();

    let setup = setup();
    let (sender, events) = mpsc::channel();
    let app = App::start(setup.services.clone(), move |event| {
        let _ = sender.send(event);
    });
    let wait = |done: &dyn Fn(&Event) -> bool| {
        while !done(&events.recv_timeout(Duration::from_secs(20)).unwrap()) {}
    };
    wait(&|event| matches!(event, Event::Owner(Some(_))));
    app.send(Command::NewKey);
    wait(&|event| matches!(event, Event::Owner(Some(_))));
    let owner = setup.services.camera.tokens.load().unwrap().unwrap();

    // The first transfer fails, because the camera belongs to somebody else.
    for camera_owner in [[7; 16], owner] {
        setup.camera.change(|camera| {
            camera.raw = vec![raw_file(1)];
            camera.jpg = vec![jpg_file(1)];
            camera.owner = Some(camera_owner);
            camera.wifi_password = Some("wifi-secret".to_owned());
        });
        app.send(Command::Transfer(Order {
            device: setup.camera.device(),
            mode: WifiMode::Station,
            network: "Private home".to_owned(),
            password: "wifi-secret".to_owned(),
            wanted: Wanted::Both,
            delete_after: false,
        }));
        wait(&|event| matches!(event, Event::TransferEnded(_)));
    }

    let log = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("Downloading"), "the log works: {log}");
    let hex: String = owner.iter().map(|byte| format!("{byte:02x}")).collect();
    let list = format!("{owner:?}");
    let text = String::from_utf8_lossy(&owner).into_owned();
    let shared = OwnerToken::from_bytes(owner).to_text();
    let secrets = ["wifi-secret", "Private home", &hex, &list, &text, &shared];
    for secret in secrets {
        assert!(!log.contains(secret), "found {secret:?} in {log}");
    }
}
