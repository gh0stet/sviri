# Sviri: v1 spec

A personal player for music you already own, on Windows, macOS, Android and iOS. The desktop holds the library. The phone pairs with it over Wi-Fi controls what plays on it, and copies songs both ways.

**Priorities, in order:** speed, then privacy, then long-term stability. When a feature costs one of these, the feature loses.

Status tags in this document:

- **Decided**: settled by the project owner.
- **Proposed**: a recommendation that is not confirmed yet. Cheap to change until the milestone that builds it.

## Scope

| Topic | Status | Decision |
|---|---|---|
| Local app, no cloud, no accounts | Decided | |
| At-rest and end-to-end encryption | Decided | Out for now |
| Wi-Fi sync between desktop and phone | Decided | In v1 |
| Streaming away from home | Decided | Out. Offline downloads cover it |
| Open source | Decided | MPL-2.0, see "License" |
| Rust core, Flutter UI, native playback on mobile | Decided | Depends on the phone test in M0 |
| Standard embedded tags, no custom file format | Proposed | See "File format" |
| v1 feature list | Proposed | See "Features" |
| Build order | Proposed | See "Milestones" |

## Features

All proposed.

**In v1**

- Folder watching with automatic library updates
- Instant search across everything
- Gapless playback and volume levelling (ReplayGain tags)
- Queue, playlists, smart playlists
- Tag editing and synced lyrics
- Wi-Fi pairing by QR code, the phone as remote control for the desktop, copying songs both ways
- Opt-in tag fixer: identify a song, fill tags, fetch lyrics and artwork

**After v1:** equalizer, themes, plugins, crossfade, listening statistics.

## Architecture

```
Flutter UI (app/lib)            draws, holds no library state
   │ flutter_rust_bridge              │ platform channel (mobile)
Bridge crate (app/rust)          Media3 / AVFoundation player
   │
music_core (core/)              library, tags, search, playlists, sync
   │
SQLite + thumbnail cache
```

Rules that keep the two-language cost low:

1. `music_core` knows nothing about Flutter. It is a plain Rust library with its own tests.
2. The bridge crate only converts types and connects the library, the player and the media keys. No logic goes there.
3. The UI asks for a list of track ids, then for pages of rows. It never loads the whole library.
4. Playback on mobile stays in the platform player, because background audio, audio focus, lock-screen controls and Bluetooth buttons belong to the OS.

### Library

- One SQLite database in WAL mode, with one writer connection and one reader, so scrolling and searching never wait for a scan.
- Scanning compares path, size and modification time, and reads tags only from new or changed files, in parallel.
- A file that disappears is marked missing, not deleted. An unplugged drive must not destroy playlists. A moved file is matched to its old row, so it keeps its history.
- Search is SQLite FTS5: prefix match on every word, accent-insensitive, over title, artist, album, album artist and genre.
- Covers are extracted once, deduplicated by content hash, and stored as small JPEG thumbnails.

### File format

The original idea was a format that bundles the song with its lyrics, genre, artist and album. MP3, FLAC, M4A, Ogg and Opus files already store all of that. The app writes it into the original file with standard tags, so the result also works in every other player, car and phone. Play counts, ratings and playlists are personal, so they live in the database and sync between devices.

Rules for editing tags:

- A song is never changed in place. The edit goes to a copy, which replaces the song only after it was read back and its audio was found to be identical.
- Everything that was not edited stays in the file, including fields the app does not show.
- Lyrics are plain text or LRC, inside the song or in an `.lrc` file beside it. Synced lyrics win over plain ones, then the ones inside the song win.
- Fragmented MP4 files, as some download tools leave them, are refused. The tag library breaks their audio.

### Playback

- **Android:** Media3 (ExoPlayer with a `MediaSessionService`).
- **iOS and macOS:** AVFoundation.
- **Windows, later macOS:** the `player/` crate on top of libmpv. We build libmpv ourselves, audio only and under LGPL 2.1 or later, because no ready-made Windows build is both permanently available and vouched for as LGPL. A pure Rust engine (Symphonia with cpal) would be cleaner to ship, but it plays fewer formats, and resampling and sound device handling would be ours to maintain.

### Wi-Fi sync

- The desktop runs a small server on the local network, off until the user enables it.
- Pairing: the desktop shows a QR code with its address, a one-time secret and its certificate fingerprint. The phone pins that certificate. This is transport security for the local network, not the at-rest encryption that was dropped. Without it, anyone on the same Wi-Fi could read the library.
- Catalog sync sends only what changed since the phone's last sync.
- Downloads resume after a dropped connection and are verified by hash.
- Playlists, ratings and play counts merge both ways. Last write wins per field, and play counts add up.

### Privacy

- No telemetry, analytics or crash upload.
- The app makes no internet connection unless the user turns on a lookup feature or asks for updates. Each lookup says what it sends and to whom. The daily check for updates is off until the user turns it on.

### License

MPL-2.0. Changes to our files stay open, and it avoids the conflicts GPL has had with Apple's App Store. Every bundled audio library must be checked against it, libmpv in particular: it must be an LGPL build.

## Performance targets

Proposed, measured on a mid-range phone and an ordinary laptop with an SSD.

| What | Target |
|---|---|
| Scroll 10,000 tracks with covers | Under 1% of frames miss the display's refresh |
| Search, per keystroke, 10,000 tracks | Under 10 ms |
| Rescan with nothing changed, 10,000 files | Under 1 s on desktop |
| Cold start to visible list, phone | Under 1.5 s |
| Playback with the screen locked | 60 minutes, no gap |

## Milestones

Proposed order.

| | Delivers | Done when |
|---|---|---|
| M0 | Android prototype | Smooth scrolling and locked-screen playback confirmed on a real phone |
| M1 | Rust core: scan, watch, tags, search, playlists | Core tests pass and the targets above hold on desktop |
| M2 | Windows player | Plays a real library day to day |
| M3 | Android player | Same, on the phone's own files |
| M4 | Wi-Fi sync | Phone controls the desktop, plays its own songs there, and copies songs both ways |
| M5 | Tag fixer | Fixes a messy album in place |
| M6 | macOS and iOS | Needs a Mac and an Apple developer account ($99 a year) for iPhone distribution |

If M0 fails on scrolling, only the Flutter layer is replaced. The Rust core stays.

## Risks

- **Phone makers that kill background apps.** Samsung, Xiaomi and others stop apps that follow Android's rules. The prototype measures this.
- **Android storage permission.** Audio files are readable with the audio permission, but writing tags to files the app did not create needs a per-edit confirmation from Android.
- **Music outside Android's media index.** The app sees what MediaStore has indexed. Files hidden by a `.nomedia` file do not appear.
- **iOS** gives no access to the user's Music library files. On iPhone, music arrives through Wi-Fi sync or the Files app only.
- **Scope.** The feature list is the main threat to shipping. Anything not listed under v1 waits.
