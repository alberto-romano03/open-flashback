//! The way to Android: calls into its classes and into the few of this app.

use std::ffi::c_void;

use jni::errors::Error;
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue, JValueOwned};
use jni::refs::{Global, LoaderContext};
use jni::signature::MethodSignature;
use jni::strings::JNIStr;
use jni::{Env, JavaVM, jni_sig, jni_str};

use crate::events::{self, Mailbox, PERMISSION};

// `WindowInsetsController` and, before Android 11, `View`.
const LIGHT_STATUS_BAR: i32 = 8;
const LIGHT_NAVIGATION_BAR: i32 = 16;
const OLD_LIGHT_STATUS_BAR: i32 = 0x2000;
const OLD_LIGHT_NAVIGATION_BAR: i32 = 0x10;
const ANDROID_11: i32 = 30;

/// The window of the app.
pub struct Activity {
    vm: JavaVM,
    activity: Global<JObject<'static>>,
    /// The version of Android as a number, for example 33 for Android 13.
    version: i32,
}

impl Activity {
    /// # Safety
    ///
    /// `vm` must be the `JavaVM` of this process, and `activity` a reference to
    /// an `android.app.Activity` that is valid during this call.
    #[allow(unsafe_code)]
    pub unsafe fn new(vm: *mut c_void, activity: *mut c_void) -> Result<Self, Error> {
        // SAFETY: the caller promises that it is the machine of this process.
        let vm = unsafe { JavaVM::from_raw(vm.cast()) };
        let (activity, version) = vm.attach_current_thread(|env| {
            let activity = activity.cast();
            // SAFETY: the caller promises a valid reference. The cast does not
            // own it, and the new reference is independent of it.
            let borrowed = unsafe { env.as_cast_raw::<JObject>(&activity)? };
            let activity = env.new_global_ref(&*borrowed)?;
            let bridge = class(env, &activity, jni_str!("app.openflashback.Bridge"))?;
            events::connect(env, bridge)?;
            let version = env
                .get_static_field(
                    jni_str!("android/os/Build$VERSION"),
                    jni_str!("SDK_INT"),
                    jni_sig!("I"),
                )?
                .i()?;
            Ok::<_, Error>((activity, version))
        })?;
        Ok(Self {
            vm,
            activity,
            version,
        })
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    /// Whether the simulated camera is wanted.
    pub fn is_demo(&self) -> Result<bool, Error> {
        self.with(|env, activity| {
            env.call_method(activity, jni_str!("isDemo"), jni_sig!("()Z"), &[])?
                .z()
        })
    }

    /// Opens what the system shows about this app, where the user can allow
    /// what was refused.
    pub fn open_settings(&self) -> Result<(), Error> {
        self.with(|env, activity| {
            let kind = jni_sig!("(Landroid/app/Activity;)V");
            let arguments = [JValue::from(activity)];
            PHONE.call(env, activity, jni_str!("openSettings"), kind, &arguments)?;
            Ok(())
        })
    }

    /// Tells the window that memory is short. It then forgets the pictures that
    /// it keeps for the graphics chip, up to 256 MB, and loads the visible ones
    /// again.
    pub fn free_memory(&self) -> Result<(), Error> {
        self.with(|env, activity| {
            env.call_method(activity, jni_str!("onLowMemory"), jni_sig!("()V"), &[])?;
            Ok(())
        })
    }

    /// Whether the app is doing something that must go on in the background.
    pub fn set_busy(&self, busy: bool) -> Result<(), Error> {
        self.with(|env, activity| {
            let kind = jni_sig!("(Landroid/content/Context;Z)V");
            let arguments = [JValue::from(activity), JValue::from(busy)];
            BUSY.call(env, activity, jni_str!("set"), kind, &arguments)?;
            Ok(())
        })
    }

    pub(crate) fn allows(&self, permissions: &[&str]) -> Result<bool, Error> {
        self.with(|env, activity| {
            let names = strings(env, permissions)?;
            let kind = jni_sig!("(Landroid/content/Context;[Ljava/lang/String;)Z");
            let arguments = [JValue::from(activity), JValue::from(&names)];
            PHONE
                .call(env, activity, jni_str!("allowed"), kind, &arguments)?
                .z()
        })
    }

    /// Asks the user. The answer is an event with [`PERMISSION`].
    pub(crate) fn ask(&self, mailbox: &Mailbox, permissions: &[&str]) -> Result<(), Error> {
        self.with(|env, activity| {
            let names = strings(env, permissions)?;
            let kind = jni_sig!("(Landroid/app/Activity;I[Ljava/lang/String;)V");
            let arguments = [
                JValue::from(activity),
                JValue::from(mailbox.id()),
                JValue::from(&names),
            ];
            PHONE.call(env, activity, jni_str!("ask"), kind, &arguments)?;
            Ok(())
        })
    }

    /// Like the Home button: the app stays as it is, and so does a transfer.
    pub fn to_background(&self) -> Result<(), Error> {
        self.with(|env, activity| {
            let (name, kind) = (jni_str!("moveTaskToBack"), jni_sig!("(Z)Z"));
            env.call_method(activity, name, kind, &[JValue::from(true)])?;
            Ok(())
        })
    }

    /// Chooses dark or light icons for the bars of the system.
    pub fn set_dark_icons(&self, status: bool, navigation: bool) -> Result<(), Error> {
        let flags = |light_status, light_navigation| {
            (if status { light_status } else { 0 })
                | (if navigation { light_navigation } else { 0 })
        };
        self.with(|env, activity| {
            let window = env
                .call_method(
                    activity,
                    jni_str!("getWindow"),
                    jni_sig!("()Landroid/view/Window;"),
                    &[],
                )?
                .l()?;
            if self.version >= ANDROID_11 {
                let kind = jni_sig!("()Landroid/view/WindowInsetsController;");
                let bars = env
                    .call_method(&window, jni_str!("getInsetsController"), kind, &[])?
                    .l()?;
                let mask = LIGHT_STATUS_BAR | LIGHT_NAVIGATION_BAR;
                env.call_method(
                    &bars,
                    jni_str!("setSystemBarsAppearance"),
                    jni_sig!("(II)V"),
                    &[
                        JValue::from(flags(LIGHT_STATUS_BAR, LIGHT_NAVIGATION_BAR)),
                        JValue::from(mask),
                    ],
                )?;
                return Ok(());
            }
            let kind = jni_sig!("()Landroid/view/View;");
            let view = env
                .call_method(&window, jni_str!("getDecorView"), kind, &[])?
                .l()?;
            let now = env
                .call_method(
                    &view,
                    jni_str!("getSystemUiVisibility"),
                    jni_sig!("()I"),
                    &[],
                )?
                .i()?;
            let others = now & !(OLD_LIGHT_STATUS_BAR | OLD_LIGHT_NAVIGATION_BAR);
            let wanted = others | flags(OLD_LIGHT_STATUS_BAR, OLD_LIGHT_NAVIGATION_BAR);
            env.call_method(
                &view,
                jni_str!("setSystemUiVisibility"),
                jni_sig!("(I)V"),
                &[JValue::from(wanted)],
            )?;
            Ok(())
        })
    }

    /// An exception of Java comes back as an error.
    pub(crate) fn with<T>(
        &self,
        work: impl FnOnce(&mut Env, &JObject<'static>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.vm
            .attach_current_thread(|env| work(env, &self.activity))
    }
}

/// A class of this app, in android/app/src/main/java.
pub(crate) struct Class(pub &'static JNIStr);

pub(crate) const PHONE: Class = Class(jni_str!("app.openflashback.Phone"));
const BUSY: Class = Class(jni_str!("app.openflashback.BusyService"));

impl Class {
    pub(crate) fn call<'local>(
        &self,
        env: &mut Env<'local>,
        activity: &JObject,
        name: &JNIStr,
        kind: MethodSignature,
        arguments: &[JValue],
    ) -> Result<JValueOwned<'local>, Error> {
        let class = class(env, activity, self.0)?;
        env.call_static_method(class, name, kind, arguments)
    }
}

/// Threads that Java did not start find only classes of Android itself, so
/// this goes through the window.
fn class<'local>(
    env: &mut Env<'local>,
    activity: &JObject,
    name: &JNIStr,
) -> Result<JClass<'local>, Error> {
    LoaderContext::FromObject(activity).load_class(env, name, true)
}

pub(crate) fn strings<'local, T: AsRef<str>>(
    env: &mut Env<'local>,
    list: &[T],
) -> Result<JObjectArray<'local, JString<'local>>, Error> {
    let array = JObjectArray::<JString>::new(env, list.len(), JString::null())?;
    for (index, text) in list.iter().enumerate() {
        let text = JString::new(env, text)?;
        array.set_element(env, index, &text)?;
        env.delete_local_ref(text);
    }
    Ok(array)
}

pub(crate) fn text(env: &mut Env, value: JValueOwned) -> Result<Option<String>, Error> {
    let object = value.l()?;
    if object.is_null() {
        return Ok(None);
    }
    env.cast_local::<JString>(object)?
        .try_to_string(env)
        .map(Some)
}

/// What to tell the user about an error.
pub(crate) fn reason(error: &Error) -> String {
    match error {
        Error::CaughtJavaException { name, msg, .. } if msg == "<NULL>" => name.clone(),
        Error::CaughtJavaException { msg, .. } => msg.clone(),
        error => error.to_string(),
    }
}

/// Whether the user allowed what was asked for.
pub(crate) fn is_allowed(answer: &events::Event) -> bool {
    answer.kind == PERMISSION && answer.code != 0
}
