# Playback control

How a phone controls the music on the computer, and how a TV joins later. Built on the pairing and the encrypted connection of the [sync protocol](sync-protocol.md). Code: `sync/src/control/`.

## Roles

- **Player:** makes the sound. It owns the queue and the position. Today that is the computer. An Android TV comes next.
- **Remote:** shows what a player does and sends it commands. Today that is a phone. Any number of phones can be connected. With a TV, the computer is a remote as well.
- **Computer:** the device that others pair with. It has the library, and everything goes through it.

There is one owner, so there is nothing to merge. A remote never decides what plays next. It asks, and shows the answer.

What is decided:

- The bigger device plays. A phone can start the computer's songs there, and its own songs too.
- The computer does not play on the phone. Songs go there by download only, and only a song that is on the phone can go on there.
- Android TV is the first TV platform.

## On the phone

The user picks where music plays: on the computer or on this phone. The computer is the default, because it has the better speakers.

| Situation | A tap on a song |
|---|---|
| The computer is picked and connected | Plays on the computer, whatever device has the song |
| This phone is picked, and the song is on it | Plays on the phone |
| This phone is picked, and the song is only on the computer | Nothing starts. The phone says why, and offers to download the song or to play it on the computer |
| The song is on the phone, and the computer is out of reach | Plays on the phone |
| The song is only on the computer, and that is out of reach | Says so |

- Picking the computer while the phone plays moves the music over, with the queue and the position. The phone then goes quiet.
- Picking this phone while the computer plays moves the music over too, with the songs of the queue that are on the phone. The computer then pauses. If the current song is only on the computer, nothing changes there: the phone says why, says how many of the songs after it could play here, and offers to download them. A song that is downloaded this way moves over once it has arrived.
- While the phone itself plays, connecting does not change anything. Music in someone's headphones must not jump to the speakers.
- The volume keys change the computer's volume only while the app is on screen and controls the computer. A bar in the app says so. Everywhere else, and on the lock screen, they change the volume of the phone, for other apps and calls. Android has no setting that shows the computer in its volume panel without also giving it the keys.
- The lock screen and the notification control what the app shows. Headset buttons do too, but Android sends them to the app that last made sound on the phone itself.

## Connection

`GET /v1/control` with `Upgrade: music-control` turns a request of the paired phone into a two-way connection. Each message is a 4-byte length, big endian, and JSON: `{"t": <sender's clock in ms>, "m": <message>}`. Unknown fields are ignored, and so are unknown messages.

| From the phone | |
|---|---|
| `do {player, seq, command}` | See below |
| `ping {n}`, `pong {n}` | Both directions, every 10 seconds |

| From the computer | |
|---|---|
| `players {players: [{id, name, kind}]}` | First message, and after every change. Kind is `computer` or `tv` |
| `status {player, status, seen}` | After every change. `seen` is the last command of this phone that is part of it |
| `queue {player, queue}` | After every change, and before the status with the command that caused it |
| `want {request, id, offset, what}` | Asks for one of the phone's own songs, or its cover |
| `played {id, at}` | One of the phone's songs was played, for its play count |

A status has the current song, the item in the queue, position, volume, shuffle and repeat. It is small, because the queue is sent on its own. The position is only sent when it is not where it should be by now. In between, the phone counts for itself.

A queue has the next 200 items with their songs, how many follow, how many are the user's own and not from autoplay, and what it was started from.

Commands: `play`, `pause`, `next`, `previous`, `seek`, `set_volume`, `set_muted`, `set_shuffle`, `set_repeat`, `start`, `play_next`, `enqueue`. The last three carry songs: a number for one from the computer's library, an object for one of the phone's own. `start` also says what the songs are from, and with `mix` that songs like the first one should follow.

`jump_to`, `remove`, `move {item, after}` and `set_mix_filter` change the queue. They name items and not places, so they still hit the right song when somebody else has changed the queue. A computer that never sends a `queue` does not know them, so the phone does not offer them then.

### Low delay

- One connection stays open, so a command costs one trip through the Wi-Fi.
- The phone shows the effect of play, pause, seek, volume and changes to the queue at once. When `seen` reaches the command, the real state takes over. After 3 seconds without an answer the prediction is dropped.

### Two people press at once

- There is no toggle on the wire, only `play` and `pause`. Two people who both press pause get a pause.
- `next` and `previous` name the item that the person saw. If somebody else has skipped it already, the second press does nothing. The same person pressing twice skips twice.
- `seek` names its item too, so it never hits the song after it.

### Trouble

| What happens | Result |
|---|---|
| Wi-Fi drops, or the phone sleeps | The computer plays on. The phone tries to connect again, and gets the full state when it does |
| The computer sleeps or is closed | The phone notices at once if the app was closed, and within 25 seconds otherwise. It says "out of reach" for a minute, then shows its own player again |
| A command arrives more than 3 seconds late | Ignored. A pause from a dead Wi-Fi spot must not stop the music a minute later |
| A command gets no answer in 3 seconds | The phone shows the last known state and connects again |
| A phone is removed on the computer | Its connection is closed right away |
| The app on the computer is too old | 404. The phone asks for an update of it |

How late a message is comes from comparing the two clocks at every ping that was answered within a second.

A sleeping phone misses the pings, and the computer hangs up. When the screen goes on, the phone connects again right away. While its own songs play on the computer, it stays awake.

The phone keeps the connection while its app is open, or while it is the remote for music on the computer. Ten minutes after the music was paused, with the app closed, it lets go. So the computer cannot reach a phone that lies around unused. That would need a push service, which means a cloud.

## The phone's own songs on the computer

1. `start` names them with title, length and version. The computer does not add them to its library.
2. When the player opens such a song, the computer sends `want`.
3. The phone answers with `POST /v1/parts/{request}?offset=&size=`, up to 512 KB each. The answer says where to go on: `{"next": <offset>}`, or null to stop. So the computer sets the pace, and a jump in the song only changes `next`.
4. Parts go into a temporary file, which the player reads while it grows. The last few songs are kept until the app closes.

If the phone leaves, what has arrived still plays. The player waits 20 seconds for the rest, then goes on with the next song.

A song that is on both devices is played from the computer's file.

## Adding a TV

The TV runs the same Android app and pairs like a phone. What it needs then:

- It says in the connection that it is a player. The computer lists it in `players`, passes `do` on to it and its `status` on to the remotes. Messages name the player already, and phones ignore players they do not know how to show.
- It plays through `PlaybackService`, with the songs streamed from the computer. That code exists: it is how phones could stream before.
- A phone's own songs reach it through the computer, which already keeps them in a file while they arrive.
- The computer's own screen gets the same choice of player that the phone has.

## Not there

- Songs of the phone that play on the computer are not in its library, so they cannot be rated there or put into playlists.
- The phone does not show the computer's queue. It can add to it.
- Shuffle is off after music moved from the phone, because the phone has no shuffle.
- A second computer cannot be a remote. Computers do not pair with each other.
