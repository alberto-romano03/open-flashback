//! Encryption with a key that never leaves the phone's own key store.

use std::sync::Arc;

use jni::errors::Error;
use jni::objects::{JByteArray, JValue};
use jni::strings::JNIStr;
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, reason};
use crate::secrets::Cipher;

const SECRETS: Class = Class(jni_str!("app.openflashback.Secrets"));

pub struct KeyStore {
    activity: Arc<Activity>,
}

impl KeyStore {
    pub fn new(activity: Arc<Activity>) -> Self {
        Self { activity }
    }

    fn call(&self, name: &JNIStr, input: &[u8]) -> Result<Vec<u8>, String> {
        let output = self.activity.with(|env, activity| -> Result<_, Error> {
            let input = env.byte_array_from_slice(input)?;
            let arguments = [JValue::from(&input)];
            let output = SECRETS
                .call(env, activity, name, jni_sig!("([B)[B"), &arguments)?
                .l()?;
            let output = env.cast_local::<JByteArray>(output)?;
            env.convert_byte_array(&output)
        });
        output.map_err(|error| reason(&error))
    }
}

impl Cipher for KeyStore {
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        self.call(jni_str!("encrypt"), plain)
    }

    fn decrypt(&self, secret: &[u8]) -> Result<Vec<u8>, String> {
        self.call(jni_str!("decrypt"), secret)
    }
}
