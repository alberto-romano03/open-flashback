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

Other names work too if they contain the word and end in `.png` or `.lut`, such as `My Gold.lut.png`. If several files fit, `gold.png`
comes first, then the alphabet decides.

## Get them from the official app

1. In the official Flashback app open **Lab > Film Types**.
2. Choose a photo with the filter you want.
3. Open **Finishing Look > Advanced > Export > LUT template**.
4. Copy the file to the filter folder and rename it as in the table.

You can add filters while OpenFlashback is running.

## Your own filters

Every other filter in the folder is a film of its own, listed after the ones above. `golden_hour.png` appears as "Golden hour".
While the page **Choose a film** is open, new files appear there within a few seconds.

**Add new filter** does the same for a file from anywhere: it copies the picture into the folder and saves what you enter next to it.
With the buttons on its card you can edit or remove a filter of your own. A removed filter goes to the Recycle Bin. Photos that you
developed with it stay as they are, and the roll still shows the name of the film.

### Details in a `.json` file

A filter can have a file with the same name and the ending `.json`, for example `golden_hour.json` for `golden_hour.png`:

```json
{
  "name": "Golden Hour",
  "description": "Warm evenings, soft shadows",
  "author": "Your name",
  "strength": 80,
  "blackAndWhite": false
}
```

| Field | Meaning | If it is missing |
|---|---|---|
| `name` | The name in the app | made from the file name |
| `description` | Shown when the film is chosen | |
| `author` | Shown on the card | |
| `strength` | How much of the filter to use, from 0 to 100 | 100 |
| `blackAndWhite` | `true` takes all colour out | `false` |

All fields are optional, and the app keeps fields that it does not know. A picture with such a file always counts as your own, so
"Golden Hour" is never mistaken for Gold. If you add one to `gold.png`, Gold has no filter any more.

## The picture

A filter is a PNG picture of 512 × 512 pixels: 8 × 8 tiles for blue, each with 64 steps of red from left to right and 64 steps of
green from top to bottom. A picture of that size with another arrangement, such as a HALD CLUT, gives wrong colours. Whatever you give
Mono becomes grey.

To make one, take a picture that changes nothing, edit its colours in a photo editor and save it as PNG in the same size. Only use
changes that treat every pixel alike, such as curves or colour balance, and no sharpening, blur or grain.
