//! Choosing files and folders through the system, and showing them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flashback_ports::sharing::{FileKind, FolderPicker, ShareError};
use jni::errors::Error;
use jni::objects::{JString, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::{Activity, PHONE, reason, text};
use crate::events::{CHOSEN, Mailbox};
use crate::rules::{chosen_folder, document_name, free_name, may_write, plain_name};

const ANDROID_11: i32 = 30;
/// Larger than any filter, and than fonts for all languages of Asia.
const LARGEST_FILE: i64 = 48 * 1024 * 1024;

pub struct AndroidFolders {
    activity: Arc<Activity>,
    /// The shared storage of the phone.
    root: PathBuf,
    /// For copies of files that the user chose.
    copies: PathBuf,
}

fn failed(error: &Error) -> ShareError {
    ShareError::Failed(reason(error))
}

fn refused(reason: &str) -> ShareError {
    ShareError::Failed(reason.to_owned())
}

impl AndroidFolders {
    pub fn new(activity: Arc<Activity>, root: PathBuf, copies: PathBuf) -> Self {
        Self {
            activity,
            root,
            copies,
        }
    }

    fn answer(&self, mailbox: &Mailbox) -> Result<Option<String>, ShareError> {
        let answer = mailbox.wait();
        if answer.kind == CHOSEN {
            Ok(answer.text)
        } else {
            Err(refused("this phone has no app for choosing files"))
        }
    }

    fn describe(&self, folder: &str) -> Result<Option<String>, Error> {
        self.activity.with(|env, activity| {
            let folder = JString::new(env, folder)?;
            let kind = jni_sig!("(Ljava/lang/String;)Ljava/lang/String;");
            let arguments = [JValue::from(&folder)];
            let answer = PHONE.call(env, activity, jni_str!("describe"), kind, &arguments)?;
            text(env, answer)
        })
    }

    fn name_of(&self, file: &str) -> Result<Option<String>, Error> {
        self.activity.with(|env, activity| {
            let file = JString::new(env, file)?;
            let kind = jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;");
            let arguments = [JValue::from(activity), JValue::from(&file)];
            let answer = PHONE.call(env, activity, jni_str!("nameOf"), kind, &arguments)?;
            text(env, answer)
        })
    }

    fn copy(&self, file: &str, target: &Path) -> Result<(), Error> {
        self.activity.with(|env, activity| {
            let file = JString::new(env, file)?;
            let target = JString::new(env, target.to_string_lossy())?;
            let kind =
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;J)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(&file),
                JValue::from(&target),
                JValue::from(LARGEST_FILE),
            ];
            PHONE.call(env, activity, jni_str!("copy"), kind, &arguments)?;
            Ok(())
        })
    }
}

impl FolderPicker for AndroidFolders {
    fn pick(&self, _title: &str) -> Result<Option<PathBuf>, ShareError> {
        let mailbox = Mailbox::new();
        let asked = self.activity.with(|env, activity| {
            let start = JString::new(env, "primary:Documents")?;
            let kind = jni_sig!("(Landroid/app/Activity;ILjava/lang/String;)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(mailbox.id()),
                JValue::from(&start),
            ];
            PHONE
                .call(env, activity, jni_str!("chooseFolder"), kind, &arguments)
                .map(drop)
        });
        asked.map_err(|error| failed(&error))?;
        let Some(chosen) = self.answer(&mailbox)? else {
            return Ok(None);
        };
        let described = self.describe(&chosen).map_err(|error| failed(&error))?;
        let folder = described.and_then(|described| chosen_folder(&described, &self.root));
        let is_old = self.activity.version() < ANDROID_11;
        match folder {
            Some(folder) if is_old || may_write(&folder, &self.root) => Ok(Some(folder)),
            _ => Err(refused(
                "Android lets the app save only in Documents and Download on the phone itself. Choose or make a folder there",
            )),
        }
    }

    fn pick_file(&self, _title: &str, kind: FileKind) -> Result<Option<PathBuf>, ShareError> {
        let mailbox = Mailbox::new();
        let asked = self.activity.with(|env, activity| {
            let wanted = JString::new(
                env,
                match kind {
                    FileKind::Filter => "image/png",
                    // Many apps do not know what a font is.
                    FileKind::Font => "*/*",
                    FileKind::Photo => "image/jpeg",
                },
            )?;
            let kind = jni_sig!("(Landroid/app/Activity;ILjava/lang/String;)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(mailbox.id()),
                JValue::from(&wanted),
            ];
            PHONE
                .call(env, activity, jni_str!("chooseFile"), kind, &arguments)
                .map(drop)
        });
        asked.map_err(|error| failed(&error))?;
        let Some(chosen) = self.answer(&mailbox)? else {
            return Ok(None);
        };
        let name = self.name_of(&chosen).map_err(|error| failed(&error))?;
        let unusable = |error: std::io::Error| ShareError::Failed(error.to_string());
        // Only the last one is needed.
        if self.copies.exists() {
            fs::remove_dir_all(&self.copies).map_err(unusable)?;
        }
        fs::create_dir_all(&self.copies).map_err(unusable)?;
        let copy = self.copies.join(plain_name(&name.unwrap_or_default()));
        self.copy(&chosen, &copy).map_err(|error| failed(&error))?;
        Ok(Some(copy))
    }

    /// Without a question, because Android would give only a place to write to
    /// and no path. The app says where the file is.
    fn save_file(
        &self,
        _title: &str,
        _kind: FileKind,
        name: &str,
    ) -> Result<Option<PathBuf>, ShareError> {
        let folder = self.root.join("Download").join("OpenFlashback");
        fs::create_dir_all(&folder).map_err(|error| ShareError::Failed(error.to_string()))?;
        Ok(Some(free_name(&folder, name)))
    }

    fn show(&self, folder: &Path) -> Result<(), ShareError> {
        let name = document_name(folder, &self.root)
            .ok_or_else(|| refused("it is inside the app, where no other app can look"))?;
        let shown = self.activity.with(|env, activity| {
            let name = JString::new(env, name)?;
            let kind = jni_sig!("(Landroid/app/Activity;Ljava/lang/String;)V");
            let arguments = [JValue::from(activity), JValue::from(&name)];
            PHONE
                .call(env, activity, jni_str!("show"), kind, &arguments)
                .map(drop)
        });
        shown.map_err(|error| {
            tracing::warn!(%error, "no app shows folders");
            refused("this phone has no app that opens folders. Look for the folder in your app for files")
        })
    }
}
