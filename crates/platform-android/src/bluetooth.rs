//! Bluetooth Low Energy. Never pairs: the camera would drop the connection.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use flashback_ports::camera::{
    Bluetooth, BluetoothError, CameraLink, DeviceId, LinkError, Scan, ScanEvent, ScanSink, Sighting,
};
use jni::errors::Error;
use jni::objects::{JObject, JString, JValue};
use jni::refs::Global;
use jni::signature::MethodSignature;
use jni::strings::JNIStr;
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, is_allowed, reason};
use crate::events::{
    END, Ender, Event, LINK, MTU, Mailbox, READ, SEEN, SERVICES, STOPPED, WRITTEN,
};
use crate::rules::{check_status, uuid};

const SCANNER: Class = Class(jni_str!("app.openflashback.Scanner"));
const LINKS: Class = Class(jni_str!("app.openflashback.Link"));

// The same numbers are in Scanner.java.
const MISSING: i32 = 1;
const OFF: i32 = 2;
const NO_LOCATION: i32 = 3;

const ANDROID_12: i32 = 31;
/// Connecting can take long when the signal is weak.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const TIMEOUT: Duration = Duration::from_secs(15);
const SHORT: Duration = Duration::from_secs(3);
/// The largest that Android offers. Windows asks for as much by itself.
const LARGEST_MESSAGE: i32 = 517;

/// Android ignores an app that starts more than five scans in 30 seconds.
const SCANS: usize = 4;
const SCANS_PERIOD: Duration = Duration::from_secs(31);

pub struct AndroidBluetooth {
    activity: Arc<Activity>,
    starts: Arc<Mutex<VecDeque<Instant>>>,
}

impl AndroidBluetooth {
    pub fn new(activity: Arc<Activity>) -> Self {
        Self {
            activity,
            starts: Arc::default(),
        }
    }
}

fn permissions(activity: &Activity) -> &'static [&'static str] {
    if activity.version() >= ANDROID_12 {
        &[
            "android.permission.BLUETOOTH_SCAN",
            "android.permission.BLUETOOTH_CONNECT",
        ]
    } else {
        &["android.permission.ACCESS_FINE_LOCATION"]
    }
}

fn no_scan(error: &Error) -> BluetoothError {
    BluetoothError::Other(reason(error))
}

fn check_radio(activity: &Activity) -> Result<(), BluetoothError> {
    let state = activity.with(|env, activity| {
        let kind = jni_sig!("(Landroid/content/Context;)I");
        let arguments = [JValue::from(activity)];
        SCANNER
            .call(env, activity, jni_str!("state"), kind, &arguments)?
            .i()
    });
    match state.map_err(|error| no_scan(&error))? {
        MISSING => Err(BluetoothError::Missing),
        OFF => Err(BluetoothError::Off),
        NO_LOCATION => Err(BluetoothError::Other(
            "Turn on Location too. This version of Android finds nothing over Bluetooth without it."
                .to_owned(),
        )),
        _ => Ok(()),
    }
}

/// Dropping it tells the thread below to stop.
struct Running(#[allow(dead_code, reason = "its end is what counts")] Ender);

impl Scan for Running {}

struct Scanner<'a> {
    activity: &'a Activity,
    scanner: Global<JObject<'static>>,
}

impl Drop for Scanner<'_> {
    fn drop(&mut self) {
        let stopped = self.activity.with(|env, _| {
            env.call_method(&self.scanner, jni_str!("stop"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        if let Err(error) = stopped {
            tracing::warn!(%error, "stopping the search failed");
        }
    }
}

fn start<'a>(
    activity: &'a Activity,
    mailbox: &Mailbox,
    company: u16,
) -> Result<Scanner<'a>, Error> {
    let scanner = activity.with(|env, activity| {
        let kind = jni_sig!("(Landroid/content/Context;JI)Lapp/openflashback/Scanner;");
        let arguments = [
            JValue::from(activity),
            JValue::from(i64::from(mailbox.id())),
            JValue::from(i32::from(company)),
        ];
        let scanner = SCANNER
            .call(env, activity, jni_str!("start"), kind, &arguments)?
            .l()?;
        env.new_global_ref(scanner)
    })?;
    Ok(Scanner { activity, scanner })
}

/// How long to wait before the next scan. Counts it if that is now.
fn pause(starts: &Mutex<VecDeque<Instant>>) -> Option<Duration> {
    let now = Instant::now();
    let mut starts = starts.lock().unwrap_or_else(PoisonError::into_inner);
    starts.retain(|start| now.duration_since(*start) < SCANS_PERIOD);
    if starts.len() >= SCANS
        && let Some(first) = starts.front()
    {
        return Some(SCANS_PERIOD - now.duration_since(*first));
    }
    starts.push_back(now);
    None
}

/// Asks for the permission if needed, then searches until it is told to stop.
fn search(
    activity: &Activity,
    mailbox: &Mailbox,
    starts: &Mutex<VecDeque<Instant>>,
    company: u16,
    sink: &ScanSink,
) -> Result<(), BluetoothError> {
    let needed = permissions(activity);
    if !activity.allows(needed).map_err(|error| no_scan(&error))? {
        activity
            .ask(mailbox, needed)
            .map_err(|error| no_scan(&error))?;
        let answer = mailbox.wait();
        if answer.kind == END {
            return Ok(());
        }
        if !is_allowed(&answer) {
            return Err(BluetoothError::NotAllowed);
        }
    }
    check_radio(activity)?;
    while let Some(time) = pause(starts) {
        if mailbox
            .wait_for(time)
            .is_some_and(|event| event.kind == END)
        {
            return Ok(());
        }
    }
    let _scanner = start(activity, mailbox, company).map_err(|error| no_scan(&error))?;
    loop {
        let event = mailbox.wait();
        match event.kind {
            END => return Ok(()),
            STOPPED if event.code == 0 => return Err(BluetoothError::Off),
            STOPPED => {
                let reason = format!("Android stopped the search ({})", event.code);
                return Err(BluetoothError::Other(reason));
            }
            SEEN => sink(ScanEvent::Seen(Sighting {
                device: DeviceId(event.text.unwrap_or_default()),
                data: event.data,
                signal: i16::try_from(event.code).unwrap_or(i16::MIN),
            })),
            _ => {}
        }
    }
}

impl Bluetooth for AndroidBluetooth {
    fn scan(&self, company: u16, sink: ScanSink) -> Result<Box<dyn Scan>, BluetoothError> {
        let mailbox = Mailbox::new();
        let running = Running(mailbox.ender());
        let (activity, starts) = (self.activity.clone(), self.starts.clone());
        // The question for the permission waits for the user, and the caller
        // must not.
        thread::spawn(move || {
            if let Err(error) = search(&activity, &mailbox, &starts, company, &sink) {
                sink(ScanEvent::Stopped(error));
            }
        });
        Ok(Box::new(running))
    }

    fn connect(&self, device: &DeviceId, service: u128) -> Result<Box<dyn CameraLink>, LinkError> {
        let end = Instant::now() + CONNECT_TIMEOUT;
        loop {
            match Link::open(&self.activity, device, service, end) {
                Ok(link) => return Ok(Box::new(link)),
                // Android often fails at the first attempt without a reason.
                Err(LinkError::Unreachable) if Instant::now() + SHORT < end => {
                    tracing::info!("Bluetooth: trying again");
                    thread::sleep(Duration::from_millis(500));
                }
                Err(error) => return Err(error),
            }
        }
    }
}

struct Link {
    activity: Arc<Activity>,
    link: Global<JObject<'static>>,
    mailbox: Mailbox,
    /// The connection ended.
    lost: Cell<bool>,
}

fn no_link(error: &Error) -> LinkError {
    LinkError::Other(reason(error))
}

impl Link {
    fn open(
        activity: &Arc<Activity>,
        device: &DeviceId,
        service: u128,
        end: Instant,
    ) -> Result<Self, LinkError> {
        let mailbox = Mailbox::new();
        let link = activity.with(|env, activity| {
            let address = JString::new(env, &device.0)?;
            let kind =
                jni_sig!("(Landroid/content/Context;JLjava/lang/String;)Lapp/openflashback/Link;");
            let arguments = [
                JValue::from(activity),
                JValue::from(i64::from(mailbox.id())),
                JValue::from(&address),
            ];
            let link = LINKS
                .call(env, activity, jni_str!("connect"), kind, &arguments)?
                .l()?;
            env.new_global_ref(link)
        });
        // Disconnects on every way out but the good one.
        let link = Self {
            activity: activity.clone(),
            link: link.map_err(|error| no_link(&error))?,
            mailbox,
            lost: Cell::new(false),
        };
        link.wait(LINK, end.saturating_duration_since(Instant::now()))?;
        tracing::info!("Bluetooth: connected");
        // Names of networks and passwords are longer than the usual message.
        // The camera decides, and a refusal is no problem.
        let size = [JValue::from(LARGEST_MESSAGE)];
        if link.is_true(jni_str!("requestMtu"), jni_sig!("(I)Z"), &size)?
            && link.wait(MTU, SHORT).is_err()
            && link.is_lost()
        {
            return Err(LinkError::Unreachable);
        }
        link.order(jni_str!("discover"), jni_sig!("()Z"), &[])?;
        let found = link.wait(SERVICES, TIMEOUT)?;
        check_status(found.code)?;
        if !link.about(jni_str!("choose"), service)? {
            let reason = "this device is not a Flashback camera";
            return Err(LinkError::Other(reason.to_owned()));
        }
        Ok(link)
    }

    /// Waits for one kind of event. Without a connection none will come.
    fn wait(&self, kind: i32, time: Duration) -> Result<Event, LinkError> {
        let end = Instant::now() + time;
        while let Some(event) = self
            .mailbox
            .wait_for(end.saturating_duration_since(Instant::now()))
        {
            if event.kind == LINK && event.code == 0 {
                let status = event.text.unwrap_or_default();
                tracing::info!(status, "Bluetooth: the connection is gone");
                self.lost.set(true);
                return Err(LinkError::Unreachable);
            }
            if event.kind == kind {
                return Ok(event);
            }
        }
        Err(LinkError::Unreachable)
    }

    /// Throws away what nobody waits for, but not the end of the connection.
    fn is_lost(&self) -> bool {
        while let Some(event) = self.mailbox.next() {
            if event.kind == LINK && event.code == 0 {
                self.lost.set(true);
            }
        }
        self.lost.get()
    }

    fn is_true(
        &self,
        name: &JNIStr,
        kind: MethodSignature,
        arguments: &[JValue],
    ) -> Result<bool, LinkError> {
        let answer = self
            .activity
            .with(|env, _| env.call_method(&self.link, name, kind, arguments)?.z());
        answer.map_err(|error| no_link(&error))
    }

    /// Android says no if it is still busy or the connection is gone.
    fn order(
        &self,
        name: &JNIStr,
        kind: MethodSignature,
        arguments: &[JValue],
    ) -> Result<(), LinkError> {
        if self.is_true(name, kind, arguments)? {
            Ok(())
        } else {
            Err(LinkError::Unreachable)
        }
    }

    /// Calls a function that takes the number of a service or characteristic.
    fn about(&self, name: &JNIStr, id: u128) -> Result<bool, LinkError> {
        let answer = self.activity.with(|env, _| {
            let id = JString::new(env, uuid(id))?;
            let kind = jni_sig!("(Ljava/lang/String;)Z");
            env.call_method(&self.link, name, kind, &[JValue::from(&id)])?
                .z()
        });
        answer.map_err(|error| no_link(&error))
    }

    /// Before every order: an answer that came too late belongs to an earlier
    /// one.
    fn check(&self, characteristic: u128) -> Result<(), LinkError> {
        if self.is_lost() {
            return Err(LinkError::Unreachable);
        }
        if self.about(jni_str!("has"), characteristic)? {
            return Ok(());
        }
        let short = (characteristic >> 96) as u16;
        Err(LinkError::Other(format!("the camera has no {short:04x}")))
    }
}

impl CameraLink for Link {
    fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
        self.check(characteristic)?;
        let started = self.activity.with(|env, _| {
            let id = JString::new(env, uuid(characteristic))?;
            let value = env.byte_array_from_slice(value)?;
            let kind = jni_sig!("(Ljava/lang/String;[B)Z");
            let arguments = [JValue::from(&id), JValue::from(&value)];
            env.call_method(&self.link, jni_str!("write"), kind, &arguments)?
                .z()
        });
        if !started.map_err(|error| no_link(&error))? {
            return Err(LinkError::Unreachable);
        }
        check_status(self.wait(WRITTEN, TIMEOUT)?.code)
    }

    /// Android asks the camera every time.
    fn read(&self, characteristic: u128) -> Result<Vec<u8>, LinkError> {
        self.check(characteristic)?;
        if !self.about(jni_str!("read"), characteristic)? {
            return Err(LinkError::Unreachable);
        }
        let answer = self.wait(READ, TIMEOUT)?;
        check_status(answer.code)?;
        Ok(answer.data)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let call = |name: &JNIStr| {
            let done = self.activity.with(|env, _| {
                env.call_method(&self.link, name, jni_sig!("()V"), &[])?;
                Ok(())
            });
            if let Err(error) = done {
                tracing::warn!(%error, "Bluetooth: closing failed");
            }
        };
        if !self.is_lost() {
            call(jni_str!("disconnect"));
            // Closing at once would leave the camera connected for a while.
            let _ = self.wait(END, SHORT);
        }
        call(jni_str!("close"));
    }
}
