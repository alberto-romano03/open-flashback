//! What the app asks of its Android window that Slint does not offer.

use std::ffi::c_void;

use jni::errors::Error;
use jni::objects::{JObject, JValue};
use jni::refs::Global;
use jni::{Env, JavaVM, jni_sig, jni_str};

// `WindowInsetsController` and, before Android 11, `View`.
const LIGHT_STATUS_BAR: i32 = 8;
const LIGHT_NAVIGATION_BAR: i32 = 16;
const OLD_LIGHT_STATUS_BAR: i32 = 0x2000;
const OLD_LIGHT_NAVIGATION_BAR: i32 = 0x10;
const ANDROID_11: i32 = 30;

/// The window of the app. Its functions must run on the main thread of Android.
pub struct Activity {
    vm: JavaVM,
    activity: Global<JObject<'static>>,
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
        let activity = vm.attach_current_thread(|env| {
            let activity = activity.cast();
            // SAFETY: the caller promises a valid reference. The cast does not
            // own it, and the new reference is independent of it.
            let borrowed = unsafe { env.as_cast_raw::<JObject>(&activity)? };
            env.new_global_ref(&*borrowed)
        })?;
        Ok(Self { vm, activity })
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
            let version = env
                .get_static_field(
                    jni_str!("android/os/Build$VERSION"),
                    jni_str!("SDK_INT"),
                    jni_sig!("I"),
                )?
                .i()?;
            let window = env
                .call_method(
                    activity,
                    jni_str!("getWindow"),
                    jni_sig!("()Landroid/view/Window;"),
                    &[],
                )?
                .l()?;
            if version >= ANDROID_11 {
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

    pub(crate) fn with<T>(
        &self,
        work: impl FnOnce(&mut Env, &JObject<'static>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.vm.attach_current_thread(|env| {
            let result = work(env, &self.activity);
            // An exception that stayed would stop the whole app.
            env.exception_catch()?;
            result
        })
    }
}
