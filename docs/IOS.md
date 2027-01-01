# iPhone

New. **Nobody has tried it on a real iPhone yet.** In a simulated one it starts, draws the Camera page and finds a simulated camera. There is no iPhone app in the [Releases](../../../releases): Apple lets an iPhone
run only apps that are signed for it, so everybody has to sign the app with an Apple ID of their own. That is free, needs no Mac, and is
described below.

| Part | State |
|---|---|
| Pages, themes, developing, photo editor | Written, not tested on an iPhone |
| Finding the camera, transfer over the own Wi-Fi, "Delete from camera after", self-timer | Written, not tested on an iPhone |
| Transfer over the camera's own Wi-Fi | Written, not tested on an iPhone |
| Adding and exporting filters, adding fonts, exporting to a folder | Written, not tested on an iPhone |
| Save to Photos, Pick and Share, showing folders, reminders | Written, not tested on an iPhone |
| Encrypted camera key and Wi-Fi passwords | Written, not tested on an iPhone |
| A transfer while another app is open | Written, not tested on an iPhone |

It is made for iPhones with iOS 16 or later.

## Installing

You need the file that ends in `ios-unsigned.ipa`, an Apple ID, a PC or Mac, and a cable.

1. Get the IPA. GitHub builds it: open **Actions > iOS**, choose the newest run with a green mark, and download `OpenFlashback-iPhone`
   at the bottom. That needs a GitHub account. Unpack the zip file. In a fork of your own you can start a build with **Run workflow**
2. Install [AltStore Classic](https://faq.altstore.io) as its site describes. It signs the app with your Apple ID and renews it.
   [iloader](https://github.com/nab138/iloader) is another free tool for this
3. On the iPhone, switch on **Settings > Privacy & Security > Developer Mode**. The entry is there only after an app was installed in
   this way
4. In AltStore on the iPhone, open **My Apps**, press **+** and choose the IPA

An Apple ID that does not pay for Apple's developer program has limits, set by Apple:

- The app stops opening after 7 days until it is signed again. AltStore does that by itself while the PC with AltServer is on and in the same
  network. Photos and settings stay
- At most three apps at a time can be installed like this. AltStore is one of them
- The app cannot join a Wi-Fi network by itself, see below

These tools need the password of your Apple ID to get the signature from Apple. Use one that you made only for this if that worries
you.

## Differences from Windows

- **The camera's Wi-Fi**: you join it yourself. When the app says so, open **Settings > Wi-Fi**, choose `FlashbackCam` and paste the
  password, which the app has already copied. Then return to the app. With **Your Wi-Fi** nothing of this is needed.
- Photos are in the app Files, under **On My iPhone > OpenFlashback**. **They are deleted together with the app.** Copy them elsewhere
  before you delete it. An update keeps them.
- They are also part of an iCloud backup of the iPhone. You can switch that off for this app in the settings of iCloud.
- The system has no Recycle Bin. Deleted rolls and filters move to the folder `Deleted`, and the app erases them after 30 days.
- **Save to Photos** copies the photos of a roll to the app Photos. The app may only add photos there, not look at them, so saving a
  roll again makes second copies, and they are in no album of their own.
- **Add new filter** and **Add font** copy the file into the folders `Filters` and `Fonts` of the app. You can also put filters there
  yourself with the app Files. An exported filter goes to the folder `Exported`, without a question for the place.
- The folders for photos and filters cannot be changed. iOS gives an app the folders of others only for a while.
- iOS lets an app work for about half a minute after you leave it. Keep the app open during a transfer. The screen stays on.
- The log is in the folder `Logs`. It contains no password and no key, but the serial number of your camera.

## Permissions

| Permission | When iOS asks | Without it |
|---|---|---|
| Bluetooth | On the Camera page | No camera is found. Everything else works |
| Local network | At the first transfer | No photos can be downloaded |
| Photos, only to add | At the first **Save to Photos** | Nothing is saved there |
| Notifications | When the first roll has to wait for a day | No reminders |

All of them can be changed in the settings of the iPhone, under the name of the app.

## Building

iOS apps can only be linked on a Mac, so GitHub does it: `.github/workflows/ios.yml` builds the unsigned IPA. It also starts the app
in a simulated iPhone, once as it is and once with a simulated camera, and keeps pictures of it. No account at Apple is involved.

On a Mac with Xcode, Rust and PowerShell:

```
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
pwsh ./scripts/licenses.ps1 target/LICENSES-ios.txt -IPhone
./scripts/build-ios.sh
```

This leaves `target/OpenFlashback-<version>-ios-unsigned.ipa`. To look at the app in the simulator, run
`./scripts/build-ios.sh simulator demo` and `./scripts/try-ios.sh demo`.

On Windows and Linux the code can be checked but not linked. `scripts/check.ps1` does so for everything except the window, after
`rustup target add aarch64-apple-ios`.

## How it is built

`crates/platform-ios` implements the ports with the system libraries of iOS, called from Rust. There is no Swift and no Xcode project.
`ios/Info.plist` tells iOS the name, the icon and the reasons for each permission.

- The app is always drawn by the graphics chip. Slint offers nothing else on an iPhone.
- iOS fails every connection while it asks for the local network. Until the camera has answered once, the app therefore tries for 20
  seconds before it believes a failure (`patient_web.rs`).
- While the user joins the camera's Wi-Fi, the app asks at the camera's address until a Flashback camera answers. Routers at home can have
  the same address.
- The key of the camera and the Wi-Fi passwords are in the Keychain. iOS keeps them when the app is deleted.
