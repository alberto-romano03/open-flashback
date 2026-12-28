# Reference images

All pictures are synthetic; there are no photos here.

| File | Content |
|---|---|
| `colours.png` | 16,384 colours spread over the whole range; the first 256 are the greys |
| `scene1.jpg`, `scene3.jpg`, `scene6.jpg` | A drawn scene, 4:2:0, with EXIF orientation 1, 3 and 6 |
| `scene3.decoded.png`, `scene6.decoded.png` | How the earlier Flutter version of this app shows the turned scenes |

Two more tests compare the film looks with that version. They need the original filters, so they are skipped unless you ask:
`cargo test -p app-desktop --test film -- --ignored`. They read `filters/` and, in `local/` here, `colours.<film>.png` and
`scene1.<film>.jpg` as developed by the Flutter version. Git ignores both.
