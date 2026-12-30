//! What Android tells the app later. All of it comes through one function.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jni::errors::{Error, LogErrorAndDefault};
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, NativeMethod, jni_str};

// The same numbers are in Bridge.java.
pub(crate) const CHOSEN: i32 = 1;
pub(crate) const PERMISSION: i32 = 2;
pub(crate) const SEEN: i32 = 10;
pub(crate) const STOPPED: i32 = 11;
pub(crate) const LINK: i32 = 20;
pub(crate) const MTU: i32 = 21;
pub(crate) const SERVICES: i32 = 22;
pub(crate) const READ: i32 = 23;
pub(crate) const WRITTEN: i32 = 24;
pub(crate) const JOINED: i32 = 30;
pub(crate) const NOT_JOINED: i32 = 31;
/// Not from Android: whoever waits is no longer needed.
pub(crate) const END: i32 = 0;

#[derive(Debug, Default)]
pub(crate) struct Event {
    pub kind: i32,
    pub code: i32,
    pub data: Vec<u8>,
    pub text: Option<String>,
}

static MAILBOXES: Mutex<BTreeMap<i32, Sender<Event>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicI32 = AtomicI32::new(1);

/// Receives the events for one question to Android.
pub(crate) struct Mailbox {
    id: i32,
    sender: Sender<Event>,
    events: Receiver<Event>,
}

impl Mailbox {
    pub(crate) fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut mailboxes = MAILBOXES.lock().unwrap_or_else(PoisonError::into_inner);
        mailboxes.insert(id, sender.clone());
        Self { id, sender, events }
    }

    /// Android sends it back with every event.
    pub(crate) fn id(&self) -> i32 {
        self.id
    }

    pub(crate) fn ender(&self) -> Ender {
        Ender(self.sender.clone())
    }

    pub(crate) fn wait(&self) -> Event {
        // It holds a sender itself, so this never fails.
        self.events.recv().unwrap_or_default()
    }

    pub(crate) fn wait_for(&self, time: Duration) -> Option<Event> {
        self.events.recv_timeout(time).ok()
    }

    pub(crate) fn next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        let mut mailboxes = MAILBOXES.lock().unwrap_or_else(PoisonError::into_inner);
        mailboxes.remove(&self.id);
    }
}

/// Dropping it ends the wait.
pub(crate) struct Ender(Sender<Event>);

impl Drop for Ender {
    fn drop(&mut self) {
        // Nobody waits any more if this fails.
        let _ = self.0.send(Event::default());
    }
}

/// Tells Java where its events go.
#[allow(unsafe_code)]
pub(crate) fn connect(env: &mut Env, bridge: JClass) -> Result<(), Error> {
    // SAFETY: `receive` takes what the signature says, for a static method.
    unsafe {
        let method = NativeMethod::from_raw_parts(
            jni_str!("event"),
            jni_str!("(JII[BLjava/lang/String;)V"),
            receive as *mut c_void,
        );
        env.register_native_methods(bridge, &[method])
    }
}

extern "system" fn receive<'local>(
    mut env: EnvUnowned<'local>,
    _bridge: JClass<'local>,
    id: jlong,
    kind: jint,
    code: jint,
    data: JByteArray<'local>,
    text: JString<'local>,
) {
    let outcome = env.with_env(|env| -> Result<(), Error> {
        let data = if data.is_null() {
            Vec::new()
        } else {
            env.convert_byte_array(&data)?
        };
        let text = if text.is_null() {
            None
        } else {
            Some(text.try_to_string(env)?)
        };
        let mailboxes = MAILBOXES.lock().unwrap_or_else(PoisonError::into_inner);
        let mailbox = i32::try_from(id).ok().and_then(|id| mailboxes.get(&id));
        if let Some(mailbox) = mailbox {
            let _ = mailbox.send(Event {
                kind,
                code,
                data,
                text,
            });
        }
        Ok(())
    });
    outcome.resolve::<LogErrorAndDefault>();
}
