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

## Make a filter in the app

There are two ways into the editor:

- **Lab > Create filter**, then choose a photo of a developed roll, or the sample photo.
- Open a photo, press **Edit**, and then **Save as filter**. This also takes the crop, the frame and the date of the photo into the
  filter, as far as you want. See [EDITOR.md](EDITOR.md).

The editor shows the photo as it came from the camera, with the film of the roll and your changes. Hold the photo, or press
**Original**, to see it without them.

| Section | Controls |
|---|---|
| Start from | One of your films, or **No film** for the colours of the camera |
| Light | Exposure, contrast, highlights, shadows, black point |
| Colour | Saturation, temperature, tint, black and white |
| Lens | Bloom: bright areas glow. Fringes: red and blue part towards the edges. Vignette: darker corners |
| Film | Halation: a red glow around lights. Grain |
| Whole filter | Strength |

Sliders go from -100 to 100, and 0 changes nothing. A double click puts one back, and so does Delete. The arrow keys move it by 5,
or by 1 with Shift.

With the tabs **Crop**, **Frame** and **Date**, a filter can do more than change colours. Every photo that is developed with it is
cropped around its middle and gets the same frame and the date of its own day.

**Save** asks for a name and puts the filter into your folder, where it is a film like any other. The pencil on its card opens the
editor again with the same sliders. If you replaced its picture or changed the film it started from, the pencil opens
the short dialog for its details instead, because the sliders would no longer give the same colours.

**Export** writes the colours to a PNG file for other apps or other people, with strength and black and white worked in. A PNG filter
only knows colours, so it cannot hold the effects for lens and film, nor crop, frame and date.

## Details in a `.json` file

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

The editor adds more:

| Field | Meaning |
|---|---|
| `crop` | The shape of the photos, see below |
| `frame` | A frame around the photos, see below |
| `date` | The date on the photos, see below. Without it, the switch in the settings decides |
| `effects` | A list of `bloom`, `aberration`, `vignette`, `halation` and `grain`. You can add it to any filter |
| `recipe` | The positions of the sliders, and in `from` the film. Only the editor reads it; the colours are in the picture |

### Crop, frame and date

```json
{
  "name": "Instant",
  "crop": { "ratio": "1:1" },
  "frame": { "size": 6, "bottom": 16, "colour": "#f3ead9" },
  "date": {
    "format": "yy mm dd",
    "font": "digital",
    "colour": "auto",
    "size": 100,
    "corner": "br",
    "onFrame": true
  }
}
```

| Field | Values |
|---|---|
| `ratio` | The long side to the short side, such as `3:2`. An upright photo stays upright |
| `size` of the frame | 1 to 30, in percent of the short side of the photo |
| `bottom` | 0 to 40: so much more at the bottom |
| `colour` of the frame | A colour such as `#f3ead9` |
| `format` | `yy mm`, `yy mm dd`, `dd mm yy` or `mm dd yy` |
| `font` | `digital`, or the file name of a font that you added to the app. If it is not there, the app uses `digital` |
| `colour` of the date | `auto` for orange, and grey on photos without colours, or a colour such as `#ffffff` |
| `size` of the date | 50 to 400, in percent |
| `corner` | `tl`, `tr`, `bl` or `br`: top or bottom, left or right |
| `onFrame` | `true` puts the date on the frame instead of the photo, if there is a frame |

All fields are optional, and the app keeps fields that it does not know. A picture with such a file always counts as your own, so
"Golden Hour" is never mistaken for Gold. If you add one to `gold.png`, Gold has no filter any more.

## The picture

A filter is a PNG picture of 512 × 512 pixels: 8 × 8 tiles for blue, each with 64 steps of red from left to right and 64 steps of
green from top to bottom. A picture of that size with another arrangement, such as a HALD CLUT, gives wrong colours. Whatever you give
Mono becomes grey.

To make one in a photo editor, take a picture that changes nothing (**Export** gives you one if you start from **No film**), edit its colours and save it as PNG in the same size. Only use
changes that treat every pixel alike, such as curves or colour balance, and no sharpening, blur or grain.
