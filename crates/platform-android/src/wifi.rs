//! The network of the camera, for this app only.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use flashback_ports::camera::{JoinedWifi, WifiError, WifiJoiner};
use jni::errors::Error;
use jni::objects::{JObject, JString, JValue};
use jni::refs::Global;
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, reason};
use crate::events::{JOINED, Mailbox, NOT_JOINED};

const WIFI: Class = Class(jni_str!("app.openflashback.Wifi"));
/// Android shows a question first, and the user has to find the answer.
const TIMEOUT: Duration = Duration::from_secs(90);
const NAP: Duration = Duration::from_millis(100);

pub struct AndroidWifi {
    activity: Arc<Activity>,
}

struct Joined {
    activity: Arc<Activity>,
    network: Global<JObject<'static>>,
}

impl JoinedWifi for Joined {}

impl Drop for Joined {
    fn drop(&mut self) {
        let left = self.activity.with(|env, _| {
            env.call_method(&self.network, jni_str!("leave"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        if let Err(error) = left {
            tracing::warn!(%error, "leaving the network of the camera failed");
        }
    }
}

/// The message of Android could quote the password.
fn failed(error: &Error) -> WifiError {
    match error {
        Error::CaughtJavaException { name, .. } if name.ends_with("IllegalArgumentException") => {
            WifiError::Rejected("its name or password is not valid".to_owned())
        }
        error => WifiError::Other(reason(error)),
    }
}

impl AndroidWifi {
    pub fn new(activity: Arc<Activity>) -> Self {
        Self { activity }
    }

    fn is_on(&self) -> Result<bool, Error> {
        self.activity.with(|env, activity| {
            let kind = jni_sig!("(Landroid/content/Context;)Z");
            let arguments = [JValue::from(activity)];
            WIFI.call(env, activity, jni_str!("isOn"), kind, &arguments)?
                .z()
        })
    }

    fn ask(&self, mailbox: &Mailbox, name: &str, password: &str) -> Result<Joined, Error> {
        let network = self.activity.with(|env, activity| {
            let (name, password) = (JString::new(env, name)?, JString::new(env, password)?);
            let kind = jni_sig!(
                "(Landroid/content/Context;JLjava/lang/String;Ljava/lang/String;I)Lapp/openflashback/Wifi;"
            );
            let timeout = i32::try_from(TIMEOUT.as_millis()).unwrap_or(i32::MAX);
            let arguments = [
                JValue::from(activity),
                JValue::from(i64::from(mailbox.id())),
                JValue::from(&name),
                JValue::from(&password),
                JValue::from(timeout),
            ];
            let network = WIFI
                .call(env, activity, jni_str!("join"), kind, &arguments)?
                .l()?;
            env.new_global_ref(network)
        })?;
        Ok(Joined {
            activity: self.activity.clone(),
            network,
        })
    }
}

impl WifiJoiner for AndroidWifi {
    fn join(
        &self,
        name: &str,
        password: &str,
        cancel: &AtomicBool,
    ) -> Result<Box<dyn JoinedWifi>, WifiError> {
        if !self.is_on().map_err(|error| failed(&error))? {
            return Err(WifiError::NoAdapter);
        }
        let mailbox = Mailbox::new();
        // Leaves the network again on every way out but the good one.
        let joined = self
            .ask(&mailbox, name, password)
            .map_err(|error| failed(&error))?;
        let end = Instant::now() + TIMEOUT;
        while Instant::now() < end {
            if cancel.load(Ordering::Relaxed) {
                return Err(WifiError::Cancelled);
            }
            match mailbox.wait_for(NAP).map(|event| event.kind) {
                Some(JOINED) => return Ok(Box::new(joined)),
                // Android does not tell whether it was missing or refused.
                Some(NOT_JOINED) => break,
                _ => {}
            }
        }
        Err(WifiError::NotFound)
    }
}
