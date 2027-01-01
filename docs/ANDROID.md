# Android

Part of the releases since 1.2.0, and tested on one phone so far.

| Part | State |
|---|---|
| Pages, themes, developing | Work |
| Photos in `Documents/OpenFlashback` | Work on Android 13. Not tested on Android 10 and earlier, where the app asks for a permission first |
| Finding the camera, transfer over the own Wi-Fi, "Delete from camera after", self-timer | Work on Android 13 with a ONE35 V2 |
| Joining the camera's own Wi-Fi | Works on Android 13. Not tested on Android 8 and 9, which do it in another way |
| Choosing a folder, adding and exporting filters, Pick and Share | Work on Android 13 |
| Photo editor | Written, not tested on a phone |
| Save to gallery | Written, not tested on a phone |
| Showing folders | Written, not tested on a phone |
| Reminders | A test reminder works on Android 13. Not tested with a real roll or after the phone was switched off |
| Work in the background | Written, not tested on a phone |
| Encrypted camera key and Wi-Fi passwords | The key works on Android 13 and stays after an update. Passwords not checked |

It is made for Android 8 (API 26) and later on 64-bit phones (`arm64-v8a`). The library that draws the pages, Skia, comes ready-made
only for these.

Tested on one phone:

| Phone | Android | Result | First start | Memory |
|---|---|---|---|---|
| Samsung Galaxy A32 (SM-A325F) | 13 | What is marked with "Work" above | 3.8 s, of which about 1.4 s for the simulated camera | 175 MB at the start, 485 MB after using every page, of which 290 MB are graphics |

## Building

On Linux, x86-64:

1. Install [Rust](https://rustup.rs), then `rustup target add aarch64-linux-android` and
   `cargo install cargo-ndk --version 4.1.2 --locked`
2. Install a JDK, version 17 or later (tested with 21), and the Android SDK with `platforms;android-36`, `build-tools;36.1.0` and
   `ndk;30.0.16248370`. Google asks you to accept its license
3. Set `JAVA_HOME`, `ANDROID_HOME` and `ANDROID_NDK_HOME` to their folders
4. Run `./scripts/build-android.sh`

The script downloads Gradle 9.6.0 and checks it. It leaves `target/OpenFlashback-<version>-debug.apk`, checks it and lists its
contents. Install it with `adb install -r <file>`. It is called `app.openflashback.debug`, so it does not replace a release.

A test build has three icons. **OpenFlashback** is the app. **OpenFlashback demo** has a simulated camera, a process and photos of its
own, and touches neither your camera nor your photos. **Test notification** shows a made-up reminder after about ten seconds, in the
same way as for a real roll.

`adb logcat -s RustStdoutStderr` shows the log of the app.

### Release

A release has no simulated camera and no other icons, and is signed. Android installs an update only if it is signed with the same key as
the version before, so the owner of the project keeps that key, outside the project.

1. `./scripts/licenses.ps1 target/LICENSES-android.txt -Android` collects the license texts, in PowerShell
2. Set `OPENFLASHBACK_KEY` to the key store and `OPENFLASHBACK_KEY_PASSWORD` to its password
3. `./scripts/build-android.sh release` leaves `target/OpenFlashback-<version>-android-arm64.apk`. Without a key, the name ends in
   `unsigned`, and Android refuses to install it

## Differences from Windows

- The system has no Recycle Bin. Deleted rolls and filters move to the folder `Deleted` beside the rolls, which the gallery app does
  not show. The app erases them after 30 days.
- The Back button of the phone closes what is open, then returns to the first page, then leaves the app. The app stays open in the
  background, so a transfer goes on.
- Photos in `Documents/OpenFlashback` stay when the app is uninstalled. Android does not let the app see them after it is installed
  again or after its data is cleared in the settings of the phone. An update keeps them.
- Two fingers zoom in an open photo.
- Android shows a start screen of its own before the app draws anything. It has the sun of the opening, and follows the dark mode of
  the phone, not the one of the app.
- The app can save only in `Documents` and `Download` on the phone itself, not on a memory card or in a cloud. Android 11 and later
  allow no more without access to all files, which the app does not ask for.
- **Add new filter** copies the picture into the app's folder `Filters`. Filters that another app or a PC put there stay hidden from
  the app. An exported filter goes to `Download/OpenFlashback`, without a question for the place.
- **Add font** in the editor does the same with the folder `Fonts`. **Export** in the editor of a photo saves to the gallery.
- **Save to gallery**, on the card of a roll and at the top of an open one, copies its photos to the album `OpenFlashback` in
  `Pictures`. Saving a roll again replaces its photos there. Android 10 and later lets the app replace only what it saved itself, so
  after a new installation there can be two copies.
- **Pick and Share** gives copies to the other app. The app deletes them after a day.
- Reminders may be some minutes late, because an exact time costs more power.

## Permissions

| Permission | When the app asks | Without it |
|---|---|---|
| Nearby devices (Android 12 and later), Location (Android 11 and earlier) | On the Camera page | No camera is found. Everything else works |
| Notifications (Android 13 and later) | When reminders are turned on | No reminders. A transfer still goes on in the background |
| Files (Android 10 and earlier) | At the first start | Photos stay inside the app |

Android 11 and earlier also find nothing over Bluetooth while Location is turned off. The app never reads where the phone is.

## How it is built

`crates/platform-android` implements the ports and decides everything. The classes in `android/app/src/main/java` only pass calls on:
Android accepts some answers only in classes of Java. All answers come through `Bridge.event` and are sorted in `events.rs`.
There are no libraries of Google or others in the Java part.

- The search for cameras runs only while the Camera page or the self-timer can be seen. The app starts no more than four searches in
  30 seconds, because Android ignores the sixth.
- While the app is joined to the camera, all its connections go there. Without that, Android would use mobile data, because the
  camera has no internet. Other apps are not affected.
- During transfers, developing and exports a notification keeps the app running. It ends with the work.
- The graphics memory is given back when photos are closed and when Android asks for it.
- The key that encrypts `owner.dat` and `networks.dat` stays in the key store of the phone. Both files are left out of backups.
