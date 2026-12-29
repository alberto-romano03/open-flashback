//! Where the user finds the photos.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use jni::errors::Error;
use jni::objects::{JString, JValue};
use jni::{jni_sig, jni_str};

use crate::activity::Activity;

/// Android's own name for the folder, in every language.
const DOCUMENTS: &str = "Documents";
/// Hides the pictures in a folder from the gallery app.
const HIDDEN: &str = ".nomedia";

impl Activity {
    /// The folder `Documents` that all apps and the user share.
    pub fn documents(&self) -> Result<PathBuf, Error> {
        self.with(|env, _| {
            let name = JString::new(env, DOCUMENTS)?;
            let folder = env
                .call_static_method(
                    jni_str!("android/os/Environment"),
                    jni_str!("getExternalStoragePublicDirectory"),
                    jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                    &[JValue::from(&name)],
                )?
                .l()?;
            let kind = jni_sig!("()Ljava/lang/String;");
            let path = env
                .call_method(&folder, jni_str!("getPath"), kind, &[])?
                .l()?;
            let path = env.cast_local::<JString>(path)?.try_to_string(env)?;
            Ok(PathBuf::from(path))
        })
    }
}

/// Creates `folder` and makes sure that the app may write there. Android 10 and
/// earlier need a permission for that.
pub fn prepare(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let test = folder.join(format!(".openflashback-test-{}", std::process::id()));
    File::create(&test)?;
    fs::remove_file(test)
}

/// Creates `folder` for pictures that the gallery app should not show.
pub fn prepare_hidden(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    match File::create_new(folder.join(HIDDEN)) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}
