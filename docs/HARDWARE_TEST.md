# Testing with a camera

Steps 1 to 13 worked with a ONE35 V2. Repeat them after changes to the connection, the transfer or the key.
Do the steps in order and stop at the first one that fails.
The log is in `%LOCALAPPDATA%\OpenFlashback\logs\openflashback.log`; it contains no password and no key.

Switch **"Delete from camera after" off** for each transfer until step 7.

| | Do this | Expected |
|---|---|---|
| 1 | Open the app with the camera switched on nearby | The camera appears with its serial number, battery and shots left |
| 2 | Switch the camera off | It disappears after about 8 seconds |
| 3 | Switch Bluetooth off in Windows, then on again and press "Try again" | A message, then the camera again |
| 4 | Open Settings | "No account needed" and "Key on this PC". There is nothing to sign in to |
| 5 | Transfer with **Your Wi-Fi** | All photos arrive; the roll appears in Lab. If the "Oops!" warning comes instead, go to step 10 |
| 6 | Transfer again with **The camera's Wi-Fi** | The PC joins the camera, files already here are skipped, then your own Wi-Fi returns |
| 7 | Last, with a roll that you have safely stored twice: leave "Delete from camera after" on | All photos are gone from the camera, and it shows 27 shots again without being switched off. If a photo failed, all are still there |
| 8 | Transfer with "Only DNG", then with "Only JPEG" | Only those files arrive; the second time they join the same roll |
| 9 | Settings: choose "After a day" and switch "Tell me when a roll is ready" on, then transfer a roll with new photos | The Lab shows "24 hours left" instead of "Develop". A day later there is a notification, and "Develop" is back |
| 10 | With a camera that belongs to another app and has photos that you can afford to lose: start a transfer. At the warning, press the reset button **briefly, never hold it down**, and choose "I've reset it, try again" | First the warning. After the short press the photos on the camera are downloaded. Close the app, open it and transfer again: no warning. Write down whether all photos arrived |
| 11 | On an empty camera: Settings, "New key", then transfer | Either the warning, or the camera takes the new key. Write down which |
| 12 | With shots left and the shutter wound: Camera page, **Self-timer**, "Start" | The camera takes one photo about a second after zero, the page says "Photo taken", then "Wind the camera", and the camera has one shot less. Write down how late the photo was; the log has the time as `took` |
| 13 | On the same page, press the shutter button of the camera by hand. Wind it, start again and press "Cancel" | "Wind the camera" while it is not wound. After "Cancel" no photo is taken |

| 14 | After a transfer with the clock of the PC right, take a photo and transfer it. Look at its date and time in the properties of the file | The time of the photo, not hours or years off. **Not tested yet** |

To see step 10 with a camera that this app owns already, use "New key" in Settings first. A PC that used an earlier version keeps
its old key until then, so steps 1 to 9 alone do not test a new one.

Also worth a try: drag the title bar and the window edges with the mouse, and move the window to a screen with another scale.

## ONE75

Nobody has tried the app with a ONE75 yet. If you have one, thank you for testing it.

Save your roll with the official app first, or use photos that you can lose. Leave "Delete from camera after" **off** until step 6, and
do not hold the reset button down: what that erases on a ONE75 is unknown. Then open an issue and choose **ONE75 test**. Do not post your
serial number or your key.

| | Do this | Write down |
|---|---|---|
| 1 | Open the app near the camera | Are name, colour, battery and shots left right? Which firmware is it? |
| 2 | Transfer with **Your Wi-Fi** and both kinds of files | Number and size of the JPEGs and DNGs. Are they the right way up? |
| 3 | Transfer with **The camera's Wi-Fi** | Does your own Wi-Fi come back? |
| 4 | Self-timer with the shutter wound | One photo and one shot less? |
| 5 | Take one double exposure and transfer it | One file or two? How many shots less? |
| 6 | With everything stored twice: switch "Delete from camera after" on | Are the photos gone, and is the counter back to the full roll? How many shots is that? |
| 7 | Take a photo after a transfer and transfer it | Are the date and time of the file right? |
| 8 | Develop a roll with two films | Do the colours look right? |

## Android

A Galaxy A32 with Android 13 found a ONE35 V2, got its four photos with "Only JPEG" over both kinds of Wi-Fi and then deleted them
from the camera. Downloading DNGs and the self-timer work too. So does cancelling a transfer. One in the background is not tested yet.

Do the steps in order and stop at the first one that fails. The log comes with
`adb logcat -s RustStdoutStderr`; it contains no password and no key.

The app on the phone has a key of its own. For a camera that belongs to the app on the PC, either enter the key of the PC on the
phone in Settings, or press the reset button of the camera **briefly**. **Never hold it down: that erases the photos.**

Switch **"Delete from camera after" off** for each transfer until step 8.

| | Do this | Expected |
|---|---|---|
| 1 | Open **OpenFlashback**, not the demo, with the camera switched on nearby. Allow what Android asks for | The camera appears with its serial number, battery and shots left. No question for pairing |
| 2 | Turn Bluetooth off, then on, and press "Try again" | "Bluetooth is off", then the camera again |
| 3 | In the settings of the phone take the permission away, open the app and refuse it | A message with "Open settings", which opens the page of the app |
| 4 | Shutter wound: **Self-timer**, "Start" | One photo, about a second after zero |
| 5 | Transfer with **Your Wi-Fi**. The phone must be in the same network | All photos arrive in `Documents/OpenFlashback`; the roll appears in Lab |
| 6 | The same again, and look at another app meanwhile, with the screen off for a minute | A notification, and the transfer goes on. Files already here are skipped |
| 7 | Transfer with **The camera's Wi-Fi**, with mobile data on. Choose "Connect" when Android asks | The files are skipped or arrive, then the phone is back in its own network. Again, but press Cancel: a message, and the phone is back in its network |
| 8 | Last, with a roll that you have safely stored twice: leave "Delete from camera after" on | All photos are gone from the camera, and it shows 27 shots again |

## iPhone

Nobody has tried the app on an iPhone yet. Do the steps in order and stop at the first one that fails. The log is in the app Files,
under **On My iPhone > OpenFlashback > Logs**; it contains no password and no key.

The app on the iPhone has a key of its own. For a camera that belongs to the app on another device, enter the key of that device in
Settings first. Switch **"Delete from camera after" off** until step 7.

| | Do this | Expected |
|---|---|---|
| 1 | Open the app, look at every page, change the theme and the dark mode | Nothing is cut off at the edges. The clock of the iPhone can be read in every theme |
| 2 | Camera page with the camera switched on nearby | iOS asks for Bluetooth, then the camera appears |
| 3 | Transfer with **Your Wi-Fi** | iOS asks for the local network. All photos arrive, also if you take ten seconds to answer |
| 4 | Close the app, open it, transfer again | No questions and no warning about another owner |
| 5 | Transfer with **The camera's Wi-Fi** | The app asks you to join `FlashbackCam`. The password can be pasted, and the transfer starts when you are back |
| 6 | During a transfer, open another app for ten seconds, then for two minutes | It goes on, or reports that the connection was lost. Write down which |
| 7 | Last, with a roll that you have safely stored twice: "Delete from camera after" on | All photos are gone from the camera |
| 8 | Self-timer | As in step 12 at the top |
| 9 | Develop a roll, edit a photo, **Save to Photos**, **Pick and Share** | iOS asks once. The photos are in the app Photos and in the other app |
| 10 | Add a filter and a font, export a filter, and open its folder | The filter is in the list, and the exported one in the folder `Exported` |
| 11 | "After a day" and "Tell me when a roll is ready", then a roll with new photos | iOS asks for notifications. One comes a day later |
