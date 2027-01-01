# Third-party licenses

The code of OpenFlashback itself is under the [MIT license](LICENSE). That license
does not cover the work by others that ships inside the app, listed here. The full license texts must be
distributed with every copy of it.

| What | Version | License | Full text |
|---|---|---|---|
| [Lucide](https://lucide.dev) icons, all files in `crates/ui/assets/icons` | 1.96.0 | ISC; icons derived from Feather are MIT | [ISC-lucide.txt](crates/ui/assets/licenses/ISC-lucide.txt) |
| [Inter](https://github.com/rsms/inter) and [Bricolage Grotesque](https://github.com/ateliertriay/bricolage) fonts | Latin letters only, from Google Fonts | SIL OFL 1.1 | [OFL-1.1-fonts.txt](crates/ui/assets/licenses/OFL-1.1-fonts.txt) |
| Digits of the [DSEG](https://www.keshikan.net/fonts-e.html) font, as a picture in `crates/core/assets/stamp` | DSEG14 Classic 0.46 | SIL OFL 1.1 | [OFL-1.1-fonts.txt](crates/ui/assets/licenses/OFL-1.1-fonts.txt) |
| [Slint](https://slint.dev) | 1.19.1 | Royalty-free license 2.0; credited in the About window. You may choose GPL 3 or a commercial license instead | [LICENSE](https://github.com/slint-ui/slint/tree/v1.19.1/LICENSES) |

The Rust libraries are not listed here, nor is [Skia](https://skia.org) with
its parts, which draws the pages on Android and the iPhone. `scripts/licenses.ps1` collects the
license texts of everything inside the app into `LICENSES.txt`, and stops if one
is missing. The file is next to the program on Windows and in the folder
`assets` of the APK, and next to the program in the iPhone app. None of them is under the GPL; Slint is
used under its royalty-free license.
