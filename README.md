<p align="center"><img src="crates/ui/assets/images/logo.svg" width="112" alt=""></p>

# OpenFlashback

OpenFlashback is an unofficial Windows and Android app for the Flashback ONE35 V2 camera. It copies the photos from the camera to
your PC or phone, applies a film look to them and keeps them in a gallery of rolls. It is written in Rust and free under the MIT
license.

![The Gallery on Windows, with five rolls](docs/images/gallery.png)

![The app on a phone: Camera, Lab, Gallery and an open roll](docs/images/android.png)

This project is not affiliated with, endorsed by or supported by Flashback. "Flashback", "ONE35" and "ONE75" belong to their
owner and are used here only to say which cameras the app works with.

## Status

The current version is 1.4.0.

| System | |
|---|---|
| Windows 10 and 11 | Everything that uses the camera has been tested with a real ONE35 V2, except setting its clock |
| Android 8 and later | New, and tested on one phone with Android 13. [ANDROID.md](docs/ANDROID.md) lists what has been tested |
| iPhone with iOS 16 and later | Not part of the releases and not tested yet. [IOS.md](docs/IOS.md) explains how to install it |

| Camera | |
|---|---|
| ONE35 V2 | Supported and tested |
| The first ONE35 | Not tested |
| ONE75 | Beta: built from what is known about it, not tested with a real one. [Can you test it?](docs/HARDWARE_TEST.md#one75) |

"Delete from camera after" is switched on, except for a ONE75. Switch it off the first time, until you have checked that your photos
arrived. With "Only JPEG", the DNGs on the camera are deleted too, without being downloaded.

## Features

- Needs no account and no internet connection. The app owns the camera with [its own key](#who-owns-the-camera).
- Finds the camera over Bluetooth and shows its battery level, the shots left and whether the shutter is wound.
- Takes a photo after 3, 5 or 10 seconds with the self-timer.
- Downloads JPEG and DNG files, or only one of the two. After an interruption, files that already arrived are skipped.
- Can delete the photos from the camera afterwards. If one photo did not arrive, none are deleted.
- Develops rolls with one built-in look, and with six more films if you [add their filters](#film-filters).
- Takes your own filters too: put a PNG into the filter folder, or use **Add new filter** in the app.
- Edits single photos or several at once: look, crop, frame, and a date in the font and colour you like. See [EDITOR.md](docs/EDITOR.md).
- Makes new filters from your photos, with sliders for light and colour and effects such as grain, and exports them as PNG.
- Changes the film of a roll at any time. The original files are never altered.
- Can print the date on photos, and can make new rolls wait 24 hours before they can be developed.
- Shows photos full screen with zoom, and exports a roll to a folder, with the originals in a zip file if you want them.
- Saves a roll to the gallery of the phone (Android).
- Sends all photos of a roll, or the ones you pick, to other apps through the share window of Windows or Android, as single photos or
  as one zip file.
- Works on phones and in windows of any size, with touch, mouse or keyboard, in eight colour themes with a dark mode.

![Choosing a film](docs/images/films.png)

![Editing a photo](docs/images/editor.png)

![Setting up a transfer, during the transfer, and after it](docs/images/transfer.png)

![Three of the colour themes](docs/images/themes.png)

The screenshots show the app with drawn sample pictures, a simulated camera and made-up film looks. They were made on a PC, those of
the phone too.

## Requirements

- Windows 10 or 11, 64-bit, or a 64-bit phone (`arm64-v8a`) with Android 8 or later
- Bluetooth and Wi-Fi
- A Flashback ONE35 V2, or a ONE75 to help with testing

## Installation

### Windows

1. Download the file that ends in `windows-x64.zip` from [Releases](../../releases) and unpack it to a folder of your choice.
2. Start `OpenFlashback.exe`. The program is not signed, so Windows may show a warning the first time.
3. Switch the camera on. When it appears on the **Camera** page, choose **Transfer photos**.
4. If the app says that the camera has another owner, read [Who owns the camera](#who-owns-the-camera) before you press the reset button.

New rolls appear in the **Lab**. Once developed, they move to the **Gallery**.

To remove the app, delete its folder and `%LOCALAPPDATA%\OpenFlashback`. Your photos are stored elsewhere and are not affected.

### Android

1. Download the file that ends in `android-arm64.apk` from [Releases](../../releases) on the phone.
2. Open it. Android asks whether you allow apps from this source.
3. Switch the camera on and open the **Camera** page. Android asks for the permission to find devices nearby. From there on it works as
   on Windows.

The app does not look for updates. To update it, install a newer file over it.

Photos stay on the phone when you uninstall the app. [ANDROID.md](docs/ANDROID.md) explains the permissions and what differs from
Windows.

### Who owns the camera

A camera gives its photos to one owner. It remembers the owner as a key of 16 bytes and refuses every other key. OpenFlashback
makes a random key at its first start and keeps it on your PC or phone, encrypted by the system. No account is involved.

- A camera without an owner takes the key of the app that connects to it first.
- A camera that has another owner, such as the official app or another person, refuses the key. The app then shows a warning.
  Pressing the reset button on the camera briefly frees it, and the next transfer makes this app its owner.
- **Do not hold the reset button down.** A long press also erases the photos on the camera. After a short press they are still
  there, and this app can download them.
- After that, the other app no longer owns the camera. To go back to it, press the reset button briefly again.
- To use one camera with several PCs and phones, copy the key from **Settings > Share key** to the other device.
- If you lose the key, for example with a new installation of Windows or of the Android app, you need the reset button again.

If you used an earlier version of this app or its Flutter predecessor, it keeps the key you had, and no reset is needed.

### Film filters

The app includes one look of its own, called Sample. The filters for Classic, Cine, Beta, Mono, Gold and Retro Haze belong to
Flashback and are not included. You can export them from the official app for your own use:

1. Open **Lab > Film Types**.
2. Choose a photo that uses the filter you want.
3. Open **Finishing Look > Advanced > Export > LUT template**. The result is a PNG file.
4. Copy the file into `Documents\OpenFlashback\filters`. **Settings > Filter folder > Open** creates and shows this folder. On Android,
   use **Add new filter** instead, because the app cannot see files that something else put into its folder.
5. Rename it so that the name contains the film: `classic.lut.png`, `cine.lut.png`, `beta.lut.png`, `mono.lut.png`,
   `gold.lut.png` or `haze.lut.png`.

If a roll's film has no filter yet, the Lab uses Sample. You can change the film later. Please do not publish the official
filters.

#### Your own filters

Every other filter in the folder becomes a film of its own, named after its file. **Add new filter**, on the page where you choose a
film and in the settings, copies a PNG into the folder and asks for a name, a description, the author, the strength and whether the
photos should be black and white. The app keeps these details in a small `.json` file next to the picture, which you can also write
yourself. [FILTERS.md](docs/FILTERS.md) describes both files.

To make a filter yourself, choose **Create filter** in the Lab, or **Edit** on an open photo and then **Save as filter**.
Start from a film, move the sliders until you like the photo, then save the filter under a name of your own or export it as a PNG file.
A filter can also crop the photos, give them a frame and print the date on them.

## Files and privacy

| | Windows | Android |
|---|---|---|
| Photos | `Pictures\OpenFlashback`, or the folder chosen in Settings | `Documents/OpenFlashback`, or the folder chosen in Settings |
| Settings, camera key, saved networks, thumbnails | `%LOCALAPPDATA%\OpenFlashback` | Inside the app, where other apps cannot read them |
| Logs | `%LOCALAPPDATA%\OpenFlashback` | The log of the system |
| Filters | `Documents\OpenFlashback\filters`, or the folder chosen in Settings | `Documents/OpenFlashback/Filters`, or the folder chosen in Settings |
| Fonts for the date | `Documents\OpenFlashback\fonts` | `Documents/OpenFlashback/Fonts` |

Every roll has a folder of its own, named after the day of the transfer and the serial number of the camera, for example
`roll-2026-08-12-123456789`. These three are inside:

| Folder | Contents | Film look |
|---|---|---|
| `Original DNG` | The raw data of the sensor, for editing in a photo program | none |
| `Original JPEG` | The photos as the camera made them. The Lab develops these | none |
| `Developed` | The photos with the film you chose | yes |

- Rolls from version 1.0.0 and before keep their names, such as `123456789_20260812`, and their folders `raw`, `jpg` and `dev`, in
  the same order as above. To get the new names, close the app and rename them.
- Choosing another photo folder affects new rolls only. Existing rolls stay where they are and remain visible in the app,
  including those in `Documents\rolls`, which earlier versions used.
- Deleted rolls go to the Recycle Bin. On Android they go to the folder `Deleted` beside the rolls, and are erased after 30 days.
- On Windows, a zip file made for sharing is kept in `%LOCALAPPDATA%\OpenFlashback\shared` until you share again or start the app the
  next time.
- The app has no analytics and no account. It connects to the camera and to nothing else.
  Photos leave your PC or phone only when you share them, through the app that you choose for it.
- The camera key and saved Wi-Fi passwords are encrypted, for your Windows user or by the key store of the phone.
- Logs contain the serial number of the camera, but no passwords, keys or network names.

## Building from source

### Windows

You need [Rust](https://rustup.rs) 1.95 or newer and the Visual Studio C++ build tools.

```powershell
cargo run --release -p app-desktop
```

To work on the app without a camera, use the simulated one:

```powershell
cargo run -p app-desktop --features fake-camera -- --fake-camera
```

`--fake-camera=one75` and `--fake-camera=one75-black` simulate a ONE75.

Set the environment variable `OPENFLASHBACK_LIBRARY` to a test folder to keep your own rolls out of it.

### Android

On an x86-64 Linux computer with Rust, a JDK and the Android SDK and NDK, `./scripts/build-android.sh` makes the APK, for tests or for
a release. [ANDROID.md](docs/ANDROID.md#building) names the versions and all steps.

### Scripts

| Script | Purpose |
|---|---|
| `./scripts/check.ps1` | Formatting, linter, tests and Android check |
| `./scripts/package.ps1` | Release zip in `target/dist` |
| `./scripts/build-android.sh` | Android app, on Linux |
| `./scripts/licenses.ps1` | License texts of everything inside the app |
| `./scripts/texts.ps1` | Collects the texts for translators |

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Android: state, building and differences](docs/ANDROID.md)
- [Camera protocol](docs/PROTOCOL.md)
- [Test plan for a real camera](docs/HARDWARE_TEST.md)
- [Translating](docs/TRANSLATING.md)
- [Changelog](CHANGELOG.md)

## Contributing

Bug reports, fixes, translations and new features are welcome. Tests on more Android phones, a version for iOS and support for other
Flashback cameras are the largest open tasks. The transfer and film code does not depend on Windows. See
[CONTRIBUTING.md](CONTRIBUTING.md).

Much of the code, text and artwork was produced with AI tools, directed by a person who also tested the app with a real camera.

## Disclaimer

The communication with the camera was worked out by studying the camera and the official app. A change by Flashback to the
firmware can stop this app from working.

You use OpenFlashback at your own risk. It comes without warranty. As far as the law allows, the authors and contributors are
not liable for any damage or loss, including damaged cameras, lost photos and lost warranty. Keep the official
app available, and keep a second copy of photos that matter to you.

## License

The code, texts and artwork of OpenFlashback are available under the [MIT license](LICENSE). You may use, copy, change and
redistribute them, provided the license text is kept.

The following parts have their own licenses, which also apply when you redistribute the app:

| Part | License | Main condition |
|---|---|---|
| [Slint](https://slint.dev) | [Royalty-free 2.0](https://github.com/slint-ui/slint/blob/v1.19.1/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), GPL 3 or commercial | Royalty-free: keep the "Made with Slint" credit in the About window; not for embedded systems |
| Fonts: [Inter](https://github.com/rsms/inter), [Bricolage Grotesque](https://github.com/ateliertriay/bricolage), digits of [DSEG](https://www.keshikan.net/fonts-e.html) | SIL OFL 1.1 | Keep the license text; do not sell the fonts on their own |
| [Lucide](https://lucide.dev) icons | ISC, some MIT | Keep the license text |
| Rust libraries, and [Skia](https://skia.org) on Android | MIT, Apache 2.0, BSD and similar | Keep the license texts, collected in `LICENSES.txt` of every release. In the APK it is in the folder `assets` |

Details are in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). The official filters and the names "Flashback" and
"ONE35" belong to Flashback and are not covered by the MIT license.
