# Releasing

## Make a release

1. Raise `version` in `app/pubspec.yaml` (both the version and the number after `+`) and `appVersion` in `app/lib/src/version.dart`.
2. Add a section with that version to `CHANGELOG.md`. The app shows it to users.
3. Merge to main.

Which jobs a change starts is in `.github/affected.sh`. A release always starts all of them.

The "App" workflow then tests everything, signs the release and publishes it at [music-app-downloads](https://github.com/gh0stet/music-app-downloads/releases). A merge that leaves the version alone releases nothing. A broken release can only be replaced by a higher version: the app never goes back, because an older version cannot open a library that a newer one has changed.

## How updates work

Each release has the installer and `windows-x64.json`, the notice. The notice names the version, the address of the installer, its size and its SHA-256, and is signed with Ed25519 (`update/src/lib.rs`). The app (`app/lib/src/desktop/updater.dart`):

1. fetches the notice of the newest release, when the user asks or once a day if they turned that on,
2. stops unless one of the keys in `RELEASE_KEYS` has signed it and the version is higher than its own,
3. downloads the installer and stops unless size and hash are right,
4. starts the installer with `/UPDATE /SILENT` and closes.

The installer (`installer/music.iss`) waits until the app is closed, replaces the program folder, and opens the app. If it fails, it opens the old version. `installer/test.ps1` runs all of this on Windows before every release, and for every change to the installer or the updates. `installer/test_update.py` then updates versions that users really have, and checks that their songs, playlists, ratings, queue and settings are still there. Add a version to it in `app.yml` when it is the last one before a change to the library.

The notice also says which version of the library a release makes. An app with a later one, which only test builds have, does not take that release. After a change to the database, raise `LIBRARY` in `update/src/lib.rs`: the app does not build otherwise.

Things that installed copies rely on, so they must not change: the address of the notice, its format, `RELEASE_KEYS` without a transition, `Id` in `music.iss`, the name of the mutex in `single_copy.cpp`, and the data folder `%LOCALAPPDATA%\Music App`.

## Keys

Secrets of this repository:

- `UPDATE_SIGNING_KEY`: the main key, the first of `RELEASE_KEYS`. Whoever has it can make updates that every installed copy accepts.
- `RELEASES_TOKEN`: a fine-grained token that can write the contents of music-app-downloads and nothing else.

Workflows read both only on main, and GitHub gives no secrets to pull requests from forks. Anyone who can push a branch here can read them, so give nobody that access lightly.

The second of `RELEASE_KEYS` is a spare that is kept offline. If the main key is lost or stolen: make a new pair with `cargo run -p music_update --bin update-notice new-key`, put the new public key in place of the main one, and sign that release with the spare. For that release `UPDATE_SIGNING_KEY` is the spare, afterwards the new key. Installed copies accept it because they know the spare.

## Signing for Windows

This is separate from the keys above. Without a certificate that Windows trusts, SmartScreen warns on the first install, and Smart App Control, where it is on, blocks the app: "Bad Image" with status 0xc0e90002. There is no exception for single apps.

The build is ready for a certificate. Add the secret `SIGN_COMMAND` to this repository: PowerShell that signs the file in `$args[0]`, with whatever tool the provider has. `installer/sign.ps1` runs it for every program we ship, the installer and the uninstaller, and fails the build unless Windows accepts each signature. Only builds of main are signed. The installer test goes through the same steps with a made-up certificate.

A provider that signs a whole build as a GitHub artifact instead of single files, such as SignPath, needs its own step in the workflow: once after `package.ps1` and once for the installer.
