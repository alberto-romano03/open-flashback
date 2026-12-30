# Contributing

Everybody is welcome. Especially useful:

- **Mobile versions.** The one for [Android](docs/ANDROID.md) needs tests on more phones. For iOS a crate like `platform-android`
  is missing, and an app that puts it together. See [ARCHITECTURE.md](docs/ARCHITECTURE.md).
- **Other Flashback cameras.** The ONE75 needs [somebody who has one](docs/HARDWARE_TEST.md#one75), and the first ONE35 is not
  tested either. See [PROTOCOL.md](docs/PROTOCOL.md) for what is known.
- **New features, fixes, and [translations](docs/TRANSLATING.md).** For something big, open an issue first.

## Rules

- Run `./scripts/check.ps1` before a pull request. It runs all tests. GitHub leaves out the slow ones, which use the complete app,
  until a release or until somebody starts **CI** by hand.
- Say what you tested with a real camera and what you did not. Try deleting only with photos that you have stored elsewhere.
- Never guess how a camera behaves. Mark what is unclear in `docs/PROTOCOL.md`.
- Add nothing that belongs to Flashback: no filters, pictures, logos, code, keys or firmware.
- Add no photos of people, serial numbers, passwords or tokens. Logs contain the serial number of your camera; remove it before
  you post one.

## Branches

The project uses git flow:

- `main` holds releases only. Each release has a tag such as `v1.0.0`.
- `develop` holds the work for the next release. Start `feature/<name>` from it, and open your pull request against it.
- `release/<version>` starts from `develop` and is merged into `main` and `develop`.
- `hotfix/<version>` starts from `main` and is merged into `main` and `develop`.

Version numbers follow [semantic versioning](https://semver.org): 1.1.1 only fixes mistakes, 1.2.0 adds something, and 2.0.0 breaks
something that people rely on, such as reading older rolls.

Your contribution is published under the [MIT licence](LICENSE) of this project.
