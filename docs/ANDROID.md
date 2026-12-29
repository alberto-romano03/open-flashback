# Android

Unfinished. There is no release, and the app cannot use a real camera yet.

| Part | State |
|---|---|
| Pages, themes, developing, filter editor | Built, not tested on a phone |
| Transfer and self-timer | With a simulated camera only |
| Bluetooth, Wi-Fi, notifications, sharing, choosing a folder | Missing |
| Photos and settings | In the private storage of the app. They disappear when it is uninstalled |

It is made for Android 8 (API 26) and later on 64-bit phones (`arm64-v8a`). The library that draws the pages, Skia, comes ready-made
only for these.

## Building

On Linux, x86-64:

1. Install [Rust](https://rustup.rs), then `rustup target add aarch64-linux-android` and
   `cargo install cargo-ndk --version 4.1.2 --locked`
2. Install a JDK, version 17 or later (tested with 21), and the Android SDK with `platforms;android-36`, `build-tools;36.1.0` and
   `ndk;30.0.16248370`. Google asks you to accept its licence
3. Set `JAVA_HOME`, `ANDROID_HOME` and `ANDROID_NDK_HOME` to their folders
4. Run `./scripts/build-android.sh`

The script downloads Gradle 9.6.0 and checks it. It leaves `target/OpenFlashback-<version>-debug.apk`, checks it and lists its
contents. Install it with `adb install -r <file>`. It is called `app.openflashback.debug`, so it does not replace a release.

`adb logcat -s RustStdoutStderr` shows the log of the app.

## Differences from Windows

- The system has no Recycle Bin. Deleted rolls and filters move to the folder `Deleted` beside the rolls, and the app erases them
  after 30 days.
- The Back button of the phone closes what is open, then returns to the first page, then leaves the app.
- Two fingers zoom in an open photo.
