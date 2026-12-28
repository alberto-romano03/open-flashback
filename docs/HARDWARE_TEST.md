# Testing with a camera

Steps 1 to 11 worked with a ONE35 V2. Steps 12 and 13, the self-timer, are new and have not been tried with a real camera yet.
Repeat all of them after changes to the connection, the transfer or the key.
Do the steps in order and stop at the first one that fails.
The log is in `%LOCALAPPDATA%\OpenFlashback\logs\openflashback.log`; it contains no password and no key.

Keep **"Delete from camera after" off** until step 7.

| | Do this | Expected |
|---|---|---|
| 1 | Open the app with the camera switched on nearby | The camera appears with its serial number, battery and shots left |
| 2 | Switch the camera off | It disappears after about 8 seconds |
| 3 | Switch Bluetooth off in Windows, then on again and press "Try again" | A message, then the camera again |
| 4 | Open Settings | "No account needed" and "Key on this PC". There is nothing to sign in to |
| 5 | Transfer with **Your Wi-Fi** | All photos arrive; the roll appears in Lab. If the "Oops!" warning comes instead, go to step 10 |
| 6 | Transfer again with **The camera's Wi-Fi** | The PC joins the camera, files already here are skipped, then your own Wi-Fi returns |
| 7 | Last, with a roll that you have safely stored twice: switch "Delete from camera after" on | All photos are gone from the camera, and it shows 27 shots again without being switched off. If a photo failed, all are still there |
| 8 | Transfer with "Only DNG", then with "Only JPEG" | Only those files arrive; the second time they join the same roll |
| 9 | Settings: choose "After a day" and switch "Tell me when a roll is ready" on, then transfer a roll with new photos | The Lab shows "24 hours left" instead of "Develop". A day later there is a notification, and "Develop" is back |
| 10 | With a camera that belongs to another app and has photos that you can afford to lose: start a transfer. At the warning, press the reset button **briefly, never hold it down**, and choose "I've reset it — retry" | First the warning. After the short press the photos on the camera are downloaded. Close the app, open it and transfer again: no warning. Write down whether all photos arrived |
| 11 | On an empty camera: Settings, "New key", then transfer | Either the warning, or the camera takes the new key. Write down which |
| 12 | With shots left and the shutter wound: Camera page, **Self-timer**, "Start" | The camera takes one photo at about zero, the page says "Photo taken", then "Wind the camera", and the camera has one shot less. Write down how late the photo was; the log has the time as `took` |
| 13 | On the same page, press the shutter button of the camera by hand. Wind it, start again and press "Cancel" | "Wind the camera" while it is not wound. After "Cancel" no photo is taken |

To see step 10 with a camera that this app owns already, use "New key" in Settings first. A PC that used an earlier version keeps
its old key until then, so steps 1 to 9 alone do not test a new one.

Also worth a try: drag the title bar and the window edges with the mouse, and move the window to a screen with another scale.
