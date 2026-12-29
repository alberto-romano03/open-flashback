# Filters

The app has one look of its own, called Sample. For the other films, put your filters into `Documents\OpenFlashback\filters`. The
button **Open** next to **Filter folder** in the settings creates this folder and shows it; another button chooses a different one.

The original filters belong to Flashback and are not part of OpenFlashback, so please do not share them or add them to this project.

| Film | File | If it is missing |
|---|---|---|
| Classic | `classic.lut.png` | |
| Cine | `cine.lut.png` | made from the filter for Classic |
| Beta | `beta.lut.png` | |
| Mono | `mono.lut.png` | made from the filter for Beta |
| Gold | `gold.lut.png` | |
| Retro Haze | `haze.lut.png` | |
| Sample | `sample.lut.png` | the look that comes with the app |

Other names work too if they contain the word and end in `.png` or `.lut`, such as `My Gold.lut.png`.

## Get them from the official app

1. In the official Flashback app open **Lab > Film Types**.
2. Choose a photo with the filter you want.
3. Open **Finishing Look > Advanced > Export > LUT template**.
4. Copy the file to the filter folder and rename it as in the table.

You can add filters while OpenFlashback is running.

## Or make your own

A filter is a PNG picture of 512 × 512 pixels: 8 × 8 tiles for blue, each with 64 steps of red from left to right and 64 steps of
green from top to bottom. Whatever you give Mono becomes grey.
