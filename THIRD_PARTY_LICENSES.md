# Third-party licences

The code of OpenFlashback itself is under the [MIT licence](LICENSE). That licence
does not cover the work by others that ships inside the app, listed here. The full licence texts must be
distributed with every copy of it.

| What | Version | Licence | Full text |
|---|---|---|---|
| [Lucide](https://lucide.dev) icons, all files in `crates/ui/assets/icons` | 1.96.0 | ISC; icons derived from Feather are MIT | [ISC-lucide.txt](crates/ui/assets/licenses/ISC-lucide.txt) |
| [Inter](https://github.com/rsms/inter) and [Bricolage Grotesque](https://github.com/ateliertriay/bricolage) fonts | Latin letters only, from Google Fonts | SIL OFL 1.1 | [OFL-1.1-fonts.txt](crates/ui/assets/licenses/OFL-1.1-fonts.txt) |
| Digits of the [DSEG](https://www.keshikan.net/fonts-e.html) font, as a picture in `crates/core/assets/stamp` | DSEG14 Classic 0.46 | SIL OFL 1.1 | [OFL-1.1-fonts.txt](crates/ui/assets/licenses/OFL-1.1-fonts.txt) |
| [Slint](https://slint.dev) | 1.19.1 | Royalty-free licence 2.0; credited in the About window. You may choose GPL 3 or a commercial licence instead | [LICENSE](https://github.com/slint-ui/slint/tree/v1.19.1/LICENSES) |

The Rust libraries are not listed here. `scripts/package.ps1` collects the
licence texts of everything inside the app into `LICENSES.txt`, next to the
program, and stops if one is missing. None of them is under the GPL; Slint is
used under its royalty-free licence.
