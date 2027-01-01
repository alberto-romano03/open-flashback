# Architecture

## Parts

```
crates/
  ports/             interfaces, shared types and errors. No I/O
  core/              all rules: protocol, transfer, library, films, engine
  adapters/          works everywhere: files, JPEG, HTTP, zip, simulated camera
  platform-windows/  Bluetooth, Wi-Fi, encryption, folders, Recycle Bin
  platform-android/  what only Android can do: Bluetooth, Wi-Fi, key store, reminders, sharing
  platform-ios/      what only iOS can do: Bluetooth, Keychain, app Photos, reminders, sharing
  ui/                pages, themes, texts
  app-desktop/       puts everything together for Windows
  app-android/       puts everything together for Android
  app-ios/           puts everything together for the iPhone
android/             what turns `app-android` into an app: manifest, icon, a few Java classes, Gradle
ios/                 the same for `app-ios`: description and icon
```

```mermaid
flowchart LR
    app["<b>app-desktop</b>"]
    ui["<b>ui</b>"]
    core["<b>core</b>"]
    ports["<b>ports</b>"]
    adapters["<b>adapters</b>"]
    windows["<b>platform-windows</b>"]
    app --> ui --> core --> ports
    app --> adapters --> ports
    app --> windows --> ports
```

An arrow means "knows about". `core` knows nothing about Windows or the screen; it asks for what it needs through `ports`. A test checks that no crate breaks this rule.
`core`, `ports`, `adapters` and `platform-android` are also compiled for Android by every check. `app-android` takes the place of
`app-desktop` in the picture above, and `platform-android` that of `platform-windows`. See [ANDROID.md](ANDROID.md).
The iPhone has `app-ios` and `platform-ios` in the same places. See [IOS.md](IOS.md).

| Interface | For | Implemented in |
|---|---|---|
| `Bluetooth`, `CameraLink` | Search, connect, read, write | `platform-windows` |
| `WifiJoiner` | Use the camera's network, then go back | `platform-windows` |
| `CameraWeb` | List, download and delete photos | `adapters` |
| `RollStore`, `ThumbnailCache`, `Exporter` | Files | `adapters` |
| `FilterStore`, `FontStore` | The filters and fonts that the user adds | `adapters` |
| `ImageCodec` | Read, write, recolour and resize photos | `adapters` |
| `TokenStore`, `NetworkStore` | Encrypted for the Windows user (DPAPI) | `platform-windows` |
| `SettingsStore` | Theme, dark mode, waiting for a day, notifications, date on photos, photo folders | `adapters` |
| `TokenSource` | Makes the random key that owns a camera | `adapters` |
| `Trash`, `FolderPicker`, `Clock`, `Notifier` | Recycle Bin, folder window, time, notifications for later | `platform-windows` |
| `ShareSheet` | The share window of the system. The interface opens it, because it belongs to the thread of the window | `platform-windows` |

## Threads

```mermaid
flowchart LR
    ui["Interface"] -- Command --> engine["Engine<br>owns all state"]
    engine -- Event --> ui
    engine --> transfer["Transfer<br>one at most"]
    engine --> timer["Self-timer<br>one at most"]
    engine --> develop["Developing<br>up to 4 workers"]
    ui --> pictures["Pictures<br>thumbnails, viewer"]
```

- The engine is one thread, and the only one that writes `roll.json`. Two changes can never overwrite each other.
- It reports facts, such as `Problem::NoPhotos`. The interface turns them into words, so everything can be translated.
- Long work can be cancelled. Cancelling a transfer still brings the PC back to its own Wi-Fi.
- The self-timer has a thread that counts down, connects, takes the photo and disconnects. No transfer can start meanwhile.
- Threads wait for messages. Nothing is polled, and there is no async runtime. Only while a roll has to wait for a day does the
  engine look at the clock, once a minute. The notification comes from Windows, which gets it in advance.

## Transfer

The [protocol](PROTOCOL.md) in short: Bluetooth hands the owner token and the Wi-Fi details to the camera, then the photos come over HTTP.
Bluetooth stays connected until the end, because the camera leaves the Wi-Fi without it.

- Files are written as `.part` and renamed only after their size and content were checked.
- A file that is already here and complete is skipped.
- Files are deleted from the camera only if the user wants it and every one of them arrived. After any failure all stay there. A photo is
  deleted as a whole, DNG and JPEG, whichever was downloaded.

## Photos

A photo has 12.8 megapixels: 37 MB once it is decoded.

- **Developing** decodes, recolours and encodes a few rows at a time. The date is printed after the film colours; it is the date in the
  photo's own metadata, or else that of the roll.
- **Film looks** are tables of 64 × 64 × 64 colours, read from the user's [filters](FILTERS.md), which the engine lists again while the user chooses a film. For a filter with less than full strength, each pixel is mixed with the photo. The sample look is worked out in the program. Red and green take the nearest entry, only blue is blended, so a result depends on
  6 + 6 + 8 bits. All of them are worked out once per film (3 MB, about 10 ms); then each pixel is one lookup.
- **Filters of the user** also blend red and green, because strong changes would show steps in a clear sky. The editor works its sliders
  into the table: light and colour are one curve per channel, then saturation. Its preview lives in a thread of its own (`studio.rs`)
  only while the editor is open, keeps the photo in the size of the window, and skips all positions of a slider except the last.
- **Edits** of a photo are a look, a crop, a frame and a date (`core/src/edit`). Each is stored in `roll.json` only if it differs from
  what the film does. They are drawn in the same pass as the film, a few rows at a time: a crop leaves rows and columns out, and a frame
  adds some. Sizes are fractions of the photo, so the editor shows what will be saved. Only a turned or tilted photo is decoded as a
  whole, because its rows come from everywhere in the file. It is turned first, and everything else works as on any other photo.
- **Fonts** of the user are only drawn for the few digits of a date, with [swash](https://github.com/dfrg/swash).
- **Lens and film effects** see a few rows at a time like everything else. Light that spreads comes from a blurred copy of 384 pixels.
  Only fringes need the whole decoded photo, one per worker. All sizes are fractions of the photo, so the preview looks like the result.
- **Thumbnails** come from a decode at quarter size and are kept on disk, 200 MB at most.
- **In memory**, pictures have a limit of 32 MB; the least recently used ones go first.
- **The viewer** loads full resolution only for zooming, one photo at a time.

## Interface

[Slint](https://slint.dev) with its software renderer, except on the iPhone, where Slint draws only with the graphics chip. It scrolled as smoothly as the GPU renderer in our test and used about a seventh of
the memory (40 MB instead of 273 MB). It cannot rotate pictures, so the sun in the title bar is a few prepared drawings. The animations of
the transfer and the Lab are painted in `scene.rs` and `darkroom.rs`. For dark mode, `reveal.rs` lays a picture of the old window over
the new one and cuts a growing hole into it.

- Colours, sizes and durations are in one file, `ui/theme.slint`. A test checks the contrast of text in every theme, by day and by night.
- Under 700 px the navigation is at the bottom, from 1100 px at the top.
- Animations stop when nothing happens.

## Performance

Measured on one laptop (Windows 11, Intel Iris Xe, 90 Hz, 175 % scaling) on 27 December 2026 with release builds.

| | |
|---|---|
| Window visible | 0.05 to 0.6 s in 8 starts; the slow ones follow a break |
| Processor, Gallery open, nothing touched | 0 % |
| Processor, searching for a camera | 1.6 % of one core |
| Processor, during a transfer with its animation (simulated camera) | 17 to 21 % of one core |
| Private memory, small library | 16 to 19 MB |
| Private memory, during a transfer (simulated camera) | 45 MB |
| Private memory, roll of 230 photos after scrolling, maximised | 67 MB |
| Private memory, zoomed photo, maximised | 164 to 177 MB |
| Scrolling 500 photos | 87 frames per second |

Developing real 12.8-megapixel photos, including reading and writing the files:

| | Per photo | Highest memory |
|---|---|---|
| 1 worker | 249 to 289 ms | 17 MB |
| 2 workers | 145 to 183 ms | 22 MB |
| 4 workers | 105 to 122 ms | 32 MB |
| Earlier Flutter version, GPU | 1260 to 1513 ms | about 850 MB |

Scrolling needs up to 62 % of one core in a maximised window. Moving a zoomed photo stays just under 60 frames per second there.
The opening animation covers the window for 1.6 seconds while the app loads.

To repeat it:

```powershell
cargo run --release -p app-desktop --example develop -- <folder with JPEGs> <output> 4
cargo run --release -p flashback-ui --example scroll_bench -- 10 maximized
```

## Tests

- `core`: protocol, broken input, library, films.
- Whole transfers run against a simulated camera with a real local web server: wrong password, lost connection, cut-off files, cancelling.
- Pages are tested in a window that is never shown.
- The log is searched for passwords, keys and network names.
- Film looks are tested with made-up filters, and on request with [reference pictures](../tests/golden/README.md).

## History

An earlier version of this app was written in Flutter. This one uses the same `roll.json` and takes over its key for the camera, which
is why the code mentions it.
