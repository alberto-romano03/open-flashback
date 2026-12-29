# Android

Unfinished. There is no release, and the app cannot use a real camera yet.

| Part | State |
|---|---|
| Pages, themes, developing, filter editor | Work |
| Transfer and self-timer | Work with a simulated camera, not tested with a real one |
| Bluetooth, Wi-Fi, notifications, sharing, choosing a folder | Missing |
| Photos | In `Documents/OpenFlashback` on Android 11 and later, in the private storage of the app before |
| Settings | In the private storage of the app. They disappear when it is uninstalled |

It is made for Android 8 (API 26) and later on 64-bit phones (`arm64-v8a`). The library that draws the pages, Skia, comes ready-made
only for these.

Tested on one phone:

| Phone | Android | Result | First start | Memory |
|---|---|---|---|---|
| Samsung Galaxy A32 (SM-A325F) | 13 | Everything above works | 3.8 s, of which about 1.4 s for the simulated camera | 175 MB at the start, 485 MB after using every page, of which 290 MB are graphics |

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

- The system has no Recycle Bin. Deleted rolls and filters move to the folder `Deleted` beside the rolls, which the gallery app does
  not show. The app erases them after 30 days.
- The Back button of the phone closes what is open, then returns to the first page, then leaves the app. The app stays open in the
  background, so a transfer goes on.
- Photos in `Documents/OpenFlashback` stay when the app is uninstalled. Android does not let the app see them after it is installed
  again, because they belong to the first installation.
- Two fingers zoom in an open photo.
