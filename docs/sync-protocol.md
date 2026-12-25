# Wi-Fi sync protocol, version 1

How a phone gets music from the desktop. The desktop holds the library and runs the server. The phone is the client. `Phone` in `sync/src/phone.rs` decides when it syncs and downloads. Code: `sync/`, with the database side in `core/src/catalog.rs` (desktop) and `core/src/remote.rs` (phone).

## Rules

1. **Local network only.** The server drops connections from any address that is not private IPv4 (10/8, 172.16/12, 192.168/16, 169.254/16, loopback). No relay, no port mapping, no account.
2. **Off until the user turns it on.** Stopping it closes the port and ends all transfers.
3. **The phone never trusts a network.** It talks only to the exact certificate it saw in the QR code. A wrong or hostile machine at the right address gets a failed handshake and nothing else.
4. **Every step can be interrupted.** Killing the app or losing Wi-Fi at any point loses at most the last megabyte.

## Transport

HTTP/1.1 over TLS 1.3 over TCP, default port 47860. If that port is taken, the system picks one. HTTP because byte ranges, caching tags and connection reuse are already defined there, and it can be debugged with ordinary tools.

The server makes one self-signed certificate on first start and keeps it. The client compares the BLAKE3 hash of the certificate with the pinned one and checks the handshake signature, so holding a copy of the certificate without its private key is not enough. Names and dates in the certificate are ignored.

Every request except pairing carries `Authorization: Bearer <token>`. An unknown token gets 401, which the phone shows as "no longer paired".

## Pairing

The desktop shows a QR code with this text:

```
musicapp://pair?v=1&a=192.168.1.5:47860,10.0.0.5:47860&s=<secret>&f=<fingerprint>
```

| Field | Meaning |
|---|---|
| `v` | Pairing format version. A phone refuses one it does not know |
| `a` | Every private address of the desktop. The phone tries all at once and keeps the first that proves the fingerprint |
| `s` | One-time secret, 128 random bits, base64url. Valid for 5 minutes and for one phone |
| `f` | BLAKE3 hash of the certificate, base64url |

`POST /v1/pair` with `{"secret", "device_id", "device_name"}` returns `{"server_name", "token"}`. The desktop stores only a hash of the token. `device_id` is random and stays the same for one installation, so pairing the same phone again replaces the old entry.

The desktop can remove a phone, which takes effect on the phone's next request.

## Finding the desktop again

Home routers hand out new addresses. The phone tries the addresses it knows, then looks for the DNS-SD service `_musicapp-sync._tcp`. The announcement carries the port and the first 16 characters of the fingerprint, never a computer or user name. A forged announcement is harmless because the certificate still has to match.

Android apps must hold a `MulticastLock` while looking. iOS must use the system's Bonjour browser instead and pass the result to `Client::set_addresses`.

## Requests

| Request | Answer |
|---|---|
| `POST /v1/pair` | See above. 403 if the secret is wrong, used or expired |
| `DELETE /v1/pairing` | The phone removes itself |
| `GET /v1/catalog?library=&cursor=` | A page of changes |
| `GET /v1/tracks/{id}/file` | The file. Supports `Range` and `If-Range`, with a strong `ETag` |
| `GET /v1/tracks/{id}/hash` | `{"version", "blake3"}` of the whole file |
| `GET /v1/tracks/{id}/sound` | `{"version", "sound"}`. The text is the same for two files with the same sound, whatever their tags. Compare it, do not take it apart |
| `GET /v1/tracks/{id}/picture` | The cover in its full size, as it is in the song. 404 if it has none |
| `GET /v1/tracks/{id}/lyrics` | `{"lyrics"}`, null when it has none |
| `POST /v1/uploads` | Offers a song of the phone: `{"name", "size", "blake3", "duration_ms", "sound"}`. The answer is `{"track"}` if the desktop has it, or else `{"id", "received"}` |
| `PUT /v1/uploads/{id}?offset=` | A piece of the file, at most 1 MiB |
| `POST /v1/uploads/{id}/finish` | The offer again. The desktop checks the file and takes it in. Answers `{"track"}` |
| `POST /v1/user-changes` | The phone's changes to playlists, ratings and plays. The answer holds the desktop's |
| `GET /v1/control`, `POST /v1/parts/{request}` | [Playback control](playback-control.md) |
| `GET /v1/covers/{key}` | JPEG thumbnail. A key never changes its content |

Errors are plain status codes: 404 for something not in the library, 503 for a track whose file cannot be read right now, such as one on an unplugged drive.

Copying songs to the desktop has more: 409 if there is no folder for them, 415 for a file that is not a song, 422 if it arrived damaged, 507 if the disk is full.

Unknown JSON fields are ignored, so fields can be added without a new version. A breaking change gets a new path prefix.

## Catalog changes

The desktop database keeps one row per track with the revision of its last change. Database triggers write it, so no code path can forget to. Revisions only grow. Because it is one row per track, the log never needs trimming, and a phone that was away for a year costs no more than a full sync.

The phone sends the library id and cursor it last saw. The answer holds changed tracks, removed ids, a new cursor and whether there is `more`. A track that changes while the phone is paging gets a higher revision, so it shows up on a later page.

`reset: true` means the cursor is useless: the desktop database is new, or older than the phone's cursor because a backup was restored. The phone starts over and matches songs by size, duration, title, artist and album, so playlists and downloads survive. One case is not detected: a restored backup that has since had more changes than the phone's cursor.

The phone applies everything in one transaction, so it never shows half a sync.

Of the path of a file, only the part from the library folder on is sent, such as `Music/Road Trips/01.mp3` for `D:\Private\Music\Road Trips\01.mp3`. The phone shows its folders. Adding or removing a library folder can change that part, so it counts as a change of every track.

## Tracks on the phone

A desktop track is an ordinary row in the phone's `tracks` table, so search, sorting and playlists need no special case. `remote_tracks` marks it as remote and remembers whether the user wants it offline.

- **Removed on the desktop, not downloaded:** hidden, comes back with the same id.
- **Removed on the desktop, downloaded:** stays playable. A mistake on the desktop must not wipe the phone.
- **Changed on the desktop, downloaded:** the old copy plays until the new one is complete.

### Songs that are already on both devices

People who copied music by hand have the same songs on both sides. `Client::merge_own_files` finds them after a sync and makes one track out of each pair.

- **The sound must be the same, bit for bit. The tags may differ.** File type and duration pick the candidates. Then both devices hash the sound in the file, and leave out tags and covers. Wrongly merging two versions of a song is worse than a duplicate, so an MP3 and a FLAC of the same recording stay two songs.
- Damaged files and unusual layouts are hashed as a whole, so they only match exact copies.
- **The same recording on two albums** is paired by title, artist, album and size.
- **The desktop's tags are shown** after merging. If the phone's file is edited later, its tags show until the next edit on the desktop.
- **No file is deleted.** The phone's own file is what plays. It is never treated as a download, so removing a download cannot touch it.
- Playlist entries and plays of both tracks carry over, and the newer rating wins.
- **Tags edited on the desktop** show on the phone. The phone's file is not changed.
- **A different duration on either side** means another recording, and ends the tie.
- **If the phone's file is deleted,** the song is streamed from the desktop instead. If the desktop's is deleted, the phone's file stays as a local song.

The first run reads every file of the user's own on the phone that is as long as some song on the desktop, and those songs on the desktop. In a big library that is most of them, so it runs in the background and can be cancelled. Both sides remember the results, so no file is read twice unless it changes.

A desktop with an older app does not know this request. Then nothing is merged until it is updated.

## Lyrics

They can be in the song or in an `.lrc` file next to it. The phone asks for them when it shows them, because the desktop has to read the song's file for the answer. It remembers the last answer for when the desktop is out of reach. A download brings the lyrics along, so an `.lrc` file is not lost.

## Playlists, ratings and plays

These change on both sides. Each device keeps a second change log for them, so each sends only what is new. The phone translates track ids, so the wire always carries the desktop's.

- **Newest change wins, per field.** On equal times the larger value wins, so both sides settle on the same one.
- **Playlist entries merge one by one.** Songs added on both devices all stay. Deletions are remembered, so they are not undone by the other side.
- **Plays are a union of single plays,** so counts add up and nothing is counted twice.
- Repeating an exchange after a lost answer changes nothing.
- Entries for songs that exist only on the phone stay on the phone.

"Newest" depends on both clocks being about right.

## Downloads

1. Ask for the file from the end of the partial copy, with `If-Range` set to the version that copy came from.
2. 206 continues it. 200 means the file changed, so start over.
3. On a dropped connection, reconnect and repeat from step 1. Give up after five failures in a row without a new byte. The partial copy stays for next time.
4. Compare the hash of the complete file with `/hash`. On a mismatch, delete it and start over once.
5. Flush to disk, rename into place, then update the database.

A version is `<size>-<modified ms>` in hex. It is only used to notice change. The hash proves the content.

## Streaming

The phone app no longer offers this: songs that are only on the desktop [play there](playback-control.md). The code stays, because a TV will need it.

Phone players do not know about pinned certificates, and teaching each platform's player is fragile. Instead the client listens on `127.0.0.1` and gives the player a plain URL with a random token in the path. It forwards byte ranges, so seeking works, and reconnects by itself in the middle of a song when Wi-Fi drops briefly.

If a song was downloaded after the player got its URL, the same URL serves the copy on the phone. So a long queue survives leaving the house.

Android must allow cleartext traffic to `127.0.0.1` in its network security config, and only there.

## When the phone syncs

- When the app is opened or comes back to the front, and when the user asks for it. Not in the background.
- After each sync it continues with waiting downloads, and looks for songs that are on both devices.
- When a download loses the desktop, it tries again for ten minutes. After that the next sync continues it.
- On Android, `DownloadService` keeps the phone awake during downloads. Android allows this for six hours in the background. After that the downloads wait for the next sync.
- Connections that sat unused for 15 seconds are not used again, because a computer that went to sleep never closed them.

## Copying songs from the phone to the desktop

The user picks songs on the phone. The phone keeps the list in its database, so it survives a restart, and works through it in the background.

- **Songs that the desktop has are not sent.** The desktop compares the sound, not the name or the tags.
- **Files go to one folder,** which the user picks. Without a choice it is `From phone` inside the first folder of the library.
- **No file is ever replaced.** If the name is taken, the new file gets a number.
- **A dropped connection costs at most 1 MiB.** The transfer is named after the hash of the file, so the phone can continue it at any time within a week. Until it is complete, the file stays outside of the library.
- **The desktop trusts only the file itself.** The hash must match and the app must be able to read it as a song. Of the name, only the last part is used, without characters that some system does not allow. Only paired phones can send, and only audio files up to 4 GiB.
- **Afterwards both are one song.** The sync that follows recognizes them as a song that is on both devices, see above. That also brings ratings, plays and places in playlists to the desktop.

## Known gaps

- If an `.lrc` file changes on the desktop, a phone that has downloaded the song keeps the old lyrics until it downloads the song again.
- An `.lrc` file next to a song on the phone is not copied along with it, because Android does not let the app read it. Lyrics inside the song are.
- The desktop does not tell the phone about changes. The phone asks when it syncs.
- If the desktop song's file changed before a rescan, the phone downloads it once more after the rescan.
- A song that was downloaded before the phone's own copy appeared shows up twice.
- Editing tags on the desktop changes the file, so the phone downloads it again in full.
- The phone pairs with one desktop at a time.
- Streaming stops when the desktop is out of reach. The player goes on with the next song that is on the phone, if one is near in the queue.
- Apps that target Android 17 (API 37) must ask for `ACCESS_LOCAL_NETWORK`. The app targets API 36, where this is not needed yet.
- Networks that isolate their clients, such as guest and hotel Wi-Fi, block this completely. Nothing in the app can fix that.
- Windows asks for firewall permission the first time the server starts. If the user refuses, phones cannot connect.
- The private address filter also refuses campus networks that give out public addresses, and Tailscale (100.64/10).
