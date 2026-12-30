//! Handing photos to other apps.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flashback_ports::sharing::{ShareError, ShareSheet};
use jni::errors::Error;
use jni::objects::{JString, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, Class, PHONE, reason, strings, text};

const FILES: Class = Class(jni_str!("app.openflashback.SharedFiles"));
/// Nobody knows when the other app has read everything.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

pub struct AndroidShareSheet {
    activity: Arc<Activity>,
    /// Only what is in here can be read by another app.
    folder: PathBuf,
    last: AtomicU64,
}

fn failed(error: impl std::fmt::Display) -> ShareError {
    ShareError::Failed(error.to_string())
}

impl AndroidShareSheet {
    pub fn new(activity: Arc<Activity>) -> Result<Self, Error> {
        let folder = activity.with(|env, activity| {
            let kind = jni_sig!("(Landroid/content/Context;)Ljava/lang/String;");
            let arguments = [JValue::from(activity)];
            let path = FILES.call(env, activity, jni_str!("folderPath"), kind, &arguments)?;
            text(env, path)
        })?;
        Ok(Self {
            activity,
            folder: PathBuf::from(folder.unwrap_or_default()),
            last: AtomicU64::new(0),
        })
    }

    /// Deletes copies that were shared more than a day ago.
    pub fn tidy_up(&self) {
        let Ok(folders) = fs::read_dir(&self.folder) else {
            // Nothing was shared yet.
            return;
        };
        for folder in folders.flatten() {
            let age = folder
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map(|time| time.elapsed().unwrap_or_default());
            if age.is_ok_and(|age| age > KEEP)
                && let Err(error) = fs::remove_dir_all(folder.path())
            {
                tracing::warn!(%error, "files that were shared are still there");
            }
        }
    }

    fn new_folder(&self) -> io::Result<PathBuf> {
        self.tidy_up();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let number = self.last.fetch_add(1, Ordering::Relaxed);
        let folder = self.folder.join(format!("{}-{number}", now.as_secs()));
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }
}

/// The paths below `shared`. What is not there yet is copied, so that no app
/// ever reads from the library itself.
fn copies(shared: &Path, new: &Path, files: &[PathBuf]) -> io::Result<Vec<String>> {
    let copy = |(index, file): (usize, &PathBuf)| {
        let target = if file.starts_with(shared) {
            file.clone()
        } else {
            // Two photos may have the same name.
            let folder = new.join(index.to_string());
            fs::create_dir_all(&folder)?;
            let target = folder.join(file.file_name().unwrap_or_default());
            fs::copy(file, &target)?;
            target
        };
        let inside = target.strip_prefix(shared).map_err(io::Error::other)?;
        Ok(inside.to_string_lossy().into_owned())
    };
    files.iter().enumerate().map(copy).collect()
}

fn kind_of(files: &[PathBuf]) -> &'static str {
    let all = |ending: &str| {
        files.iter().all(|file| {
            file.extension()
                .is_some_and(|other| other.eq_ignore_ascii_case(ending))
        })
    };
    if all("jpg") {
        "image/jpeg"
    } else if all("zip") {
        "application/zip"
    } else {
        "*/*"
    }
}

fn open(activity: &Activity, title: &str, kind: &str, files: &[String]) -> Result<(), Error> {
    activity.with(|env, activity| {
        let (title, kind) = (JString::new(env, title)?, JString::new(env, kind)?);
        let files = strings(env, files)?;
        let signature = jni_sig!(
            "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;)V"
        );
        let arguments = [
            JValue::from(activity),
            JValue::from(&title),
            JValue::from(&kind),
            JValue::from(&files),
        ];
        PHONE.call(env, activity, jni_str!("share"), signature, &arguments)?;
        Ok(())
    })
}

fn say(activity: &Activity, message: &str) -> Result<(), Error> {
    activity.with(|env, activity| {
        let message = JString::new(env, message)?;
        let kind = jni_sig!("(Landroid/app/Activity;Ljava/lang/String;)V");
        let arguments = [JValue::from(activity), JValue::from(&message)];
        PHONE.call(env, activity, jni_str!("say"), kind, &arguments)?;
        Ok(())
    })
}

impl ShareSheet for AndroidShareSheet {
    fn folder(&self) -> Result<PathBuf, ShareError> {
        self.new_folder().map_err(failed)
    }

    fn show(&self, title: &str, files: &[PathBuf]) -> Result<(), ShareError> {
        let new = self.new_folder().map_err(failed)?;
        let (activity, shared) = (self.activity.clone(), self.folder.clone());
        let (title, files) = (title.to_owned(), files.to_vec());
        // Copying a whole roll takes a moment, and this is the thread of the
        // window.
        thread::spawn(move || {
            let shown = copies(&shared, &new, &files)
                .map_err(|error| error.to_string())
                .and_then(|copies| {
                    open(&activity, &title, kind_of(&files), &copies)
                        .map_err(|error| reason(&error))
                });
            if let Err(error) = shown {
                tracing::error!(%error, "the photos could not be shared");
                let _ = say(&activity, &format!("Sharing failed: {error}"));
            }
        });
        Ok(())
    }
}
