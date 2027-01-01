# Changes

## Not released yet

- The code of an app for the iPhone, which everybody signs with an Apple ID of their own. Nobody has tried it on a real iPhone yet.
  [IOS.md](docs/IOS.md) describes how to install it and what differs

## 1.4.0 (2027-01-01)

- A photo editor: **Edit** on an open photo changes its look, crops it freely or to a classic shape, puts a frame around it, and prints
  the date in the order, font, colour, size and corner you like. The original stays as it is, so everything can be undone later
- The editor turns a photo by 90 degrees, and levels it by any angle up to 45 degrees without changing the shape of the crop
- **Copy edits** pastes the look, crop, frame or date of a photo onto others of the roll
- **Save** puts all edited photos into the roll, where they have a small mark. **Export** saves only the open one
- **Save as filter** makes a film from the edits of a photo, including its crop, frame and date. It replaces
  **Create filter from this picture**. The `.json` file of a filter has new fields for this; filters from before work as they did
- Your own fonts for the date, next to the one that comes with the app

## 1.3.0 (2026-12-31)

- The Flashback ONE75 as a beta: the app knows its name, both colours and how long its roll is, and transfers and uses the self-timer
  as with the ONE35 V2. Nobody has tested this with a real ONE75 yet, so "Delete from camera after" starts switched off for it
- The app sets the clock of the camera at the start of a transfer. Not checked with a real camera yet
- If the camera cannot list its DNGs, the JPEGs still arrive, and nothing is deleted
- The camera page shows the length of the roll if the camera tells it, such as "12 of 27"

## 1.2.0 (2026-12-30)

- An app for Android 8 and later, tested on one phone so far. [ANDROID.md](docs/ANDROID.md) lists what has been tested and what
  differs from Windows
- Filters are now in `Documents\OpenFlashback\filters` instead of next to the program, so they stay when you replace the app. The
  settings open this folder and can choose another. Move the filters you have there
- Your own filters: every PNG filter in the folder is a film you can choose. **Add new filter** gives it a name, a description, an
  author and a strength, or makes it black and white
- A filter editor: **Create filter** at the top of the Lab or below an open photo. It has sliders for light and colour, lens and film effects, and
  shows the result while you move them. Save the filter as a film of your own, or export its colours as a PNG file
- The films are shown on a real photo instead of a drawing
- A message no longer disappears at once if it comes just when the one before ends
- An open roll shows the film it was developed with
- A roll without a name of its own is called `#roll-123456789` instead of `SN 123456789`
- Lines and borders are a plain light grey in every colour of the app
- New roll cards in the Lab, with a film in its cassette. A roll that waits 24 hours is gold and shows how long it has waited
- New roll cards in the Gallery: the name on a band in the colour of your camera, with the number of photos and the film, and the
  first photos as prints on paper
- While a roll is developed, a film rolls out of its cassette. The animation is simple, so that the computer has time for the photos
- Rolls that wait 24 hours can be set free early: **Bribe the lab with coffee** in the settings. They stay in the Lab until you develop
  them
- A transfer fetches only the JPEGs and then deletes the photos from the camera, unless you choose otherwise. Before, it fetched
  JPEG and DNG and deleted nothing
- Name and password of the camera's Wi-Fi are folded away, because they work as they are. The log is gone from the transfer page
- Dark mode spreads in a circle from its switch, which is only in the settings now
- A new opening: the sun of the logo turns to the side, and the word grows out from behind it
- A new logo in the title bar; its sun turns when something happens
- Photos glide from one to the next instead of jumping. They follow the finger or the mouse, and a short swipe is enough. Zooming with
  a button, the wheel or a double click and scrolling with the keyboard are smooth too

## 1.1.0 (2026-12-28)

- Self-timer: the camera takes a photo after 3, 5 or 10 seconds
- **Pick and Share** in an open roll: sends all photos or some of them to other apps with the share window of Windows, also as a
  zip file
- **Change film** now floats above the photos, within reach of a thumb
- Clearer folder names in new rolls: `Original DNG`, `Original JPEG` and `Developed` instead of `raw`, `jpg` and `dev`. Version
  1.0.0 does not find the originals in the new ones
- New rolls are saved in folders like `roll-2026-08-12-123456789` instead of `123456789_20260812`
- Holding Enter or Space presses a button only once

## 1.0.0 (2026-12-28)

First version, for Windows and the Flashback ONE35 V2.

- Needs no account: the app owns the camera with a random key that it makes and keeps itself
- Warns before a camera of someone else is reset, and can share its key with another PC
- Finds the camera and transfers its photos over your Wi-Fi or the camera's own
- Downloads JPEG + DNG, only DNG or only JPEG
- New rolls can wait 24 hours, with a notification when they are ready (off at first)
- Year and month printed on the photos (off at first)
- A sample look, and six more films with filters that you add yourself
- You choose the folder for new photos; rolls in older folders stay in the app
- Fits windows from the width of a phone up
- Gallery, viewer with zoom, export
- Eight themes with dark mode
- Saved home networks, encrypted
- Ready for translations; English only so far
