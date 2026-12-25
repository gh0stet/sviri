# App

Flutter UI for `music_core`. `lib/src/rust/` and `rust/src/frb_generated.rs` are generated: after changing `rust/src/api/`, run `flutter_rust_bridge_codegen generate` (version 2.13.0) in this folder.

Building needs Flutter 3.50 and rustup. The Rust code is compiled by `hook/build.dart` as part of every build.

```
flutter test
flutter test integration_test -d linux      # or -d windows: the whole desktop app
flutter build apk --release --target-platform android-arm64
flutter build windows --release
```

## Settings

`lib/src/settings.dart` keeps what the user has chosen in `settings.json`, for this device only. A setting is declared next to the code that uses it, and the screen is in `lib/src/settings/`: one file per group, and `desktop_settings.dart` and `phone_settings.dart` list the groups. The Windows runner and `open_file.rs` read `volume` and `levelling` from the file before Dart starts, so those names must stay.

`licenses/` holds the licenses of what is not a Dart package. After Cargo.lock has changed, run `dart tool/licenses.dart`. The ones of libmpv are read from the program folder.

## Desktop

`lib/src/desktop/` is the desktop UI. It plays through `player/`, follows folders through `Library::watch`, and keeps its data in `%LOCALAPPDATA%\Music App` on Windows and `~/.local/share/Music App` on Linux.

A scan never waits for a disk for longer than 30 seconds: it skips the file or folder and says so. What scans did is in `library/scan.log` in the data folder ("Show the scan log" in the menu next to "Folders"). Folders remember the serial number of their disk, so a USB stick can come back with another drive letter. Removable disks are not watched, because Windows would then refuse to eject them. The library looks at their free space instead, every ten seconds.

`rust/src/session.rs` runs next to the player. It saves the queue, and every five seconds the position in it, and it counts plays. Tags are written through `DesktopPlayer.editTags`, not through the library: Windows may refuse to replace a song while it plays, and then the player lets go of the file for a moment.

`rust/src/autoplay.rs` keeps the queue going once the user's own songs are through. It asks `Library::mix` (`core/src/mix.rs`) for songs with the same artist, genre, years, folder or playlists, and prefers what is rated well or played often. Songs with one or two stars never come. The user's own songs are always in front of these. A single song that is played from the list of all songs or from a search starts such a mix. "After a single song" in the settings changes that back to the rest of the list. A click in an album or playlist always plays the whole of it.

`side_panel.dart` shows the queue or the lyrics on the right, and `now_playing_view.dart` the current song to the left of it. `full_screen.dart` covers the whole screen, for which `windows/runner/flutter_window.cpp` takes the frame off the window. Its background is the main colour of the cover. The library only keeps small covers, so the large ones are read from the song.

The app starts on `home_view.dart`, with the current song, what was played last and what is new. `folder_bar.dart` is for looking through the library folder by folder. `waveform.dart` draws how loud the current song is over time. A second, silent libmpv in `player/src/waveform.rs` reads the whole song for that, so it only happens while the start page shows it, and until then there is a plain line.

`lib/src/theme.dart` has the colours of both apps, dark and light.

F11 opens and closes the full screen. Esc closes it, and the queue too. Keys in the list of songs: Ctrl and Shift select several, Ctrl+A all. 1 to 5 rate, 0 removes the rating. Delete takes songs out of a playlist, Alt with an arrow key moves them in it.

On Windows, `libmpv-2.dll` must be next to `music_app.exe`. The "App" workflow on GitHub puts everything together and offers it as the artifacts `music-windows` and `music-windows-installer`. `updater.dart` installs new versions, see [releasing](../docs/releasing.md). Linux is only for development: it uses the system's `libmpv.so.2`.

Explorer starts `music_app.exe` with the path of a song, for the formats that `installer/music.iss` registers. `windows/runner/single_copy.cpp` hands the path to the copy that is already open. If there is none, the runner starts the player in `rust/src/open_file.rs` before Flutter, so that the song plays while the window is still being built, and `DesktopPlayer.open` takes that player over. The queue is then the folder of the song. Songs outside the library are not added to it, not saved with the queue, and have no ratings or play counts.

While music plays, `player/src/awake.rs` asks Windows not to go to sleep on its own. `powercfg /requests` shows that. Windows ignores it when the user closes the lid or chooses Sleep, and laptops with Modern Standby on battery end it five minutes after their sleep timeout. Only on those, the settings offer to keep the screen on while music plays on battery, which Windows does not end.

`desktop_sync.dart` runs the server for phones and `phones_dialog.dart` is its screen. Phones also control the player through it, see [playback control](../docs/playback-control.md). The server is off until the user turns it on, and then starts with the app.

`song_info.dart` looks up missing song info online and writes it into the songs once the user has agreed, and `song_info_dialog.dart` shows it. See [online info](../docs/online-info.md).

On Windows, `tray.dart` keeps the app running without its window, and `windows/runner/tray.cpp` makes the icon. The window is only hidden, so music, sharing and folder watching go on, while Flutter draws nothing. The entry that starts the app with Windows is in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, see `start_entry.cpp`. It has the argument `--tray` if the app is to start hidden. The registry is the only place that knows whether it is on, because the user can also turn it off in the Task Manager.

Windows asks only once whether a program may be reached from the network, and after a "no" it keeps a rule that blocks it. `firewall/` finds that out for the Phones screen. "Fix firewall" starts `music_app.exe --allow-phones` as an administrator, which replaces our own block rules with one that lets in devices on the same private network. `--forget-phones` removes all our rules and also needs an administrator. Both return 0 or the error.

## Android

`PlaybackService.kt` owns the player, `Queue.kt` keeps ExoPlayer's playlist small, `Plays.kt` counts plays until the library can record them, `Levelling.kt` makes songs equally loud, and `LockTest.kt` measures playback while the screen is off.

`phone_player.dart` is what the screens control: the computer's player while the phone is its remote, and `android_player.dart` otherwise. In the same way, `PlaybackService.kt` hands the lock screen and the notification to `RemotePlayer.kt`, which gets the computer's state from Rust through `Remote.kt`, also when the UI is closed.

`sync_page.dart` connects the phone to a computer. The work happens in Rust, which keeps running when Android closes the UI. `DownloadService.kt` keeps the phone awake for it, and asks Rust for the progress directly through `rust/src/android.rs`. `ScanActivity.kt` reads the pairing code with CameraX and ZXing, without Google's services.

All builds are signed with `android/app/test-builds.keystore`, so they install over each other. That key is public to everyone who can read the repository. A real release needs its own key, kept out of the repository, and will not install over a test build.
