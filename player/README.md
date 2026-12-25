# Desktop playback

A queue, gapless playback and ReplayGain on top of libmpv. It takes file paths and knows nothing about the library. `Player` in `src/engine.rs` is the whole API.

## Trying it

```
cargo run --release -p music_player --example play -- <files or folders>
```

On Linux this uses the system's `libmpv.so.2`. On Windows, put `libmpv-2.dll` next to the program (`target/release/examples/`). The "Player" workflow on GitHub produces a folder with both, ready to run.

## libmpv for Windows

`libmpv/build-windows.sh` cross-compiles the DLL on Linux from sources pinned by commit. It has audio only, and no network code at all, so a music file cannot make the player go online.

License: LGPL 2.1 or later, which is compatible with MPL-2.0 for this project because the DLL is a separate file that users can replace. The script ends with `check-license.sh`, which reads the license out of the finished DLL and fails on GPL or nonfree parts. When shipping the DLL:

- include `licenses/` and `SOURCES.txt` from the build's `dist` folder
- keep a copy of the sources it lists, so we can still provide them if a repository disappears
- do not merge the DLL into the program

## Tests

```
cargo test -p music_player
```

The playback tests run against a real libmpv, without a sound device. They do nothing if there is none, unless `MUSIC_PLAYER_LIBMPV` names one. Run them after changing any version in the build script: FFmpeg 9.0 together with mpv 0.42 cuts the first 23 ms off every M4A, and only these tests show it.

## Known limits

- FFmpeg drops the last 128 samples (3 ms) of Ogg Vorbis files, so those joins are not perfect.
- An M4A without the iTunes gapless tag is cut to the nearest millisecond.
- Between tracks with different sample rates or channel counts the sound device is reopened, which leaves a short gap. The alternative is resampling one of them.
- `TrackStarted` arrives when the track starts to be decoded, about 0.2 seconds before it is heard.
