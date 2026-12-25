# Missing song info from the internet

Songs without tags are hard to find and look dull. The app can look up what is missing, show it, and write it into the songs. The desktop has the screens for it. The rest is in Rust and would work on the phone too.

## Rules that it keeps

- **Off until the user turns it on.** Lyrics are a separate choice, also off.
- **Nothing is written before the user has seen it.** Only finds where name, artist and length all fit are ticked beforehand.
- **Only empty tags are filled.** They are checked again right before writing.
- **Everything can be undone,** also weeks later. An undo leaves alone what the user has changed since.
- **No servers of our own.** The app asks the services directly, and we never see or pass on any of it.

## Who is asked, and for what

| Service | For | Sent | Terms, as of 2026-12-25 |
|---|---|---|---|
| [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API) | title, artist, album, year, track number | title, artist, album and length | Free for non-commercial use. One request a second. A User-Agent with a contact. The data that we use is CC0. |
| [Cover Art Archive](https://musicbrainz.org/doc/Cover_Art_Archive) | front cover | id of the album | No limit. The pictures belong to artists and labels, "use the images at your own risk". |
| [LRCLIB](https://lrclib.net/docs) | lyrics | title, artist and length | Free, no key. About 90 requests a minute for apps that say their name. It names no license for the lyrics. |

Where a tag is missing, the names of the file and its two folders (never the library folder or anything above it) stand in for it. The services see the address of the computer, like every website. The User-Agent names the app and this repository, and nothing about the user.

### What is left out, and why

- **Genres.** MusicBrainz has them under CC BY-NC-SA, unlike the rest. That does not go together with an app that might ever earn money.
- **Spotify.** Its API needs a Premium account and only allows a few test users.
- **YouTube.** It has titles of videos and no album data or lyrics.
- **AcoustID,** which knows a song by its sound. It needs a key for the app, and from 2027-01-01 also one for each user, who has to make an account for that. It would help with files like "Track 07", which have no name to go by. Those are not looked up at all now.

### If the app ever earns money

These terms are for a free app. Before anything around it is sold:

- MusicBrainz wants commercial users to [sign up](https://metabrainz.org/supporters/account-type), and the smallest paid level is meant for popular mobile apps and small companies.
- Lyrics need a licensed source, or have to go.
- Covers and lyrics must not be stored on a server of ours. In the user's own files they are the user's copies. On our server we would be the ones who distribute them.

This is a reading of the terms and not legal advice.

## How it works

`lookup/` asks the services. `Services::look_up` takes what is known about one song and returns what was found:

1. `guess.rs` makes up to three guesses of artist and title, from the tags, or else from the names of file and folders. It removes track numbers, "(Official Video)", web addresses and the like.
2. `musicbrainz.rs` searches for each guess. If that finds nothing, it looks for the artist, who is known there under several names, and goes through their songs of this length. That is how "Shturcite - Dve sledi" finds "Щурците - Две следи".
3. `compare.rs` tells whether two names mean the same, in Cyrillic or Latin letters. A live version or a remix is never taken for the original.
4. Of all albums with the song, the one that the tags or the folder name wins, then the first proper album, then the rest. If the song has an album that MusicBrainz does not know, it gets no cover and no track number.

`finder.rs` does this for the songs that the user chose, and then, if that is on, for the whole library, one song at a time. When a service cannot be reached, it stops and says so, and the whole library goes on after two minutes. `web.rs` keeps the pauses between the requests. A large library takes hours, and costs almost no processor time.

`core/src/info.rs` keeps what was found in the table `lookups`, and the covers in the folder `found` until they are used. `begin_fill` notes what is about to be written before it is written, so an undo is possible even after a crash. The writing itself is the ordinary tag editing, which never damages a song.

A song for which nothing was found is looked up again after half a year. One that the user has refused is not.

## Tests

`cargo test -p music_lookup` needs no connection. The workflow "Song info services" asks the real services for a few songs whenever `lookup/` changes.
