//! The pictures that the gallery app of the phone shows.

use std::path::Path;
use std::sync::Arc;

use flashback_ports::sharing::{PhotoGallery, ShareError};
use jni::objects::{JString, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, reason};

const ALBUM: Class = Class(jni_str!("app.openflashback.Album"));

pub struct AndroidGallery(Arc<Activity>);

impl AndroidGallery {
    pub fn new(activity: Arc<Activity>) -> Self {
        Self(activity)
    }
}

impl PhotoGallery for AndroidGallery {
    fn add(&self, photo: &Path, name: &str) -> Result<(), ShareError> {
        let added = self.0.with(|env, activity| {
            let photo = JString::new(env, photo.to_string_lossy())?;
            let name = JString::new(env, name)?;
            let kind = jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(&photo),
                JValue::from(&name),
            ];
            ALBUM.call(env, activity, jni_str!("add"), kind, &arguments)?;
            Ok(())
        });
        added.map_err(|error| ShareError::Failed(reason(&error)))
    }
}
