//! Playback control: a phone as the remote for the player on the computer.
//!
//! See `docs/playback-control.md`. [`Stage`] is the computer's side, [`Remote`] the phone's.

mod arriving;
mod link;
mod remote;
mod stage;

use serde::{Deserialize, Serialize};

pub use arriving::ArrivingSong;
pub(crate) use remote::run_link;
pub use remote::{Connection, Output, Remote, RemoteQueue, RemoteState};
pub(crate) use stage::{PART_BODY, serve_link};
pub use stage::{Player, Stage};

/// Name of the protocol in the `Upgrade` header.
pub(crate) const PROTOCOL: &str = "music-control";

/// The computer's own player. Others will have the id of their device.
pub const COMPUTER: &str = "computer";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// A song that is only on a phone, with all that the computer needs to show and play it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneSong {
    /// The phone it is on. The computer fills it in and does not trust what a phone says here.
    #[serde(default)]
    pub owner: String,
    /// Id in the library of that phone.
    pub id: i64,
    /// Changes with the file.
    pub version: String,
    pub extension: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub art_key: Option<String>,
}

/// A song in a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SongRef {
    /// Id in the computer's library.
    Computer(i64),
    Phone(PhoneSong),
}

/// What the computer picks from to go on with once the user's own songs are through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MixFilter {
    #[default]
    All,
    Favourites,
    RarelyPlayed,
    /// Like [`QueueView::topic`].
    Similar,
}

/// What a remote can ask for. There is no toggle, so that two people who both press pause get one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    Play,
    Pause,
    /// `from` is the item that the person saw. If another one plays by now, somebody else was
    /// faster, and nothing happens.
    Next {
        from: Option<i64>,
    },
    Previous {
        from: Option<i64>,
    },
    Seek {
        item: Option<i64>,
        position_ms: i64,
    },
    /// 0 to 100.
    SetVolume {
        volume: f64,
    },
    SetMuted {
        muted: bool,
    },
    SetShuffle {
        shuffle: bool,
    },
    SetRepeat {
        repeat: Repeat,
    },
    /// Replaces the queue.
    Start {
        songs: Vec<SongRef>,
        index: usize,
        position_ms: i64,
        /// Continues at `position_ms` with what another device was playing, in its order.
        #[serde(default)]
        moved: bool,
        /// What the songs are from, such as the name of an album.
        #[serde(default)]
        source: String,
        /// It is a single song, and songs like it follow.
        #[serde(default)]
        mix: bool,
    },
    PlayNext {
        songs: Vec<SongRef>,
    },
    Enqueue {
        songs: Vec<SongRef>,
    },
    // Only for computers that send their queue. Older ones do not know the rest.
    JumpTo {
        item: i64,
    },
    Remove {
        item: i64,
    },
    /// Puts an item right behind another one.
    Move {
        item: i64,
        after: i64,
    },
    SetMixFilter {
        filter: MixFilter,
    },
}

/// The current song of a player.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NowPlaying {
    /// The phone it is on. `None` if it is in the computer's library.
    pub owner: Option<String>,
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Status {
    pub playing: bool,
    /// Whether the position moves. It does not while a song that plays is still loading.
    pub moving: bool,
    /// The place in the queue.
    pub item: Option<i64>,
    pub song: Option<NowPlaying>,
    pub position_ms: i64,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    #[serde(default)]
    pub repeat: Repeat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    /// The same song can be in the queue twice, with different items.
    pub item: i64,
    pub song: NowPlaying,
}

/// What comes after the current song.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QueueView {
    /// The next ones, up to [`QueueView::MOST`].
    pub items: Vec<QueueItem>,
    /// How many there are behind `items`.
    pub more: usize,
    /// How many of `items` are the user's own. The computer has picked the others.
    pub own: usize,
    /// What the queue was started from. Can be empty.
    pub source: String,
    /// It was started from the single song that `source` names.
    pub mix: bool,
    pub filter: MixFilter,
    /// A genre or a folder. Empty if not known.
    pub topic: String,
}

impl QueueView {
    /// Enough to scroll through, and small enough to send after every song.
    pub const MOST: usize = 200;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub id: String,
    pub name: String,
    /// `computer`, or later `tv`. Text, so that an old app can read about new ones.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Wanted {
    /// The file of a track, by its id on the phone.
    Song(i64),
    /// A cover, by its key.
    Cover(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Ping {
        n: u64,
    },
    Pong {
        n: u64,
    },
    Do {
        player: String,
        seq: u64,
        command: Command,
    },
    /// The phone does not have what was wanted.
    Cannot {
        request: u64,
    },
    Players {
        players: Vec<PlayerInfo>,
    },
    Status {
        player: String,
        status: Status,
        /// The last command of the receiver that is part of this.
        seen: u64,
    },
    /// After every change, and before the status that has the command which caused it.
    Queue {
        player: String,
        queue: QueueView,
    },
    /// Something for the user to read.
    Failed {
        player: String,
        reason: String,
    },
    Want {
        request: u64,
        offset: u64,
        what: Wanted,
    },
    Played {
        id: i64,
        /// Unix time in milliseconds.
        at: i64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_format_is_what_the_document_says() {
        let song = PhoneSong {
            owner: String::new(),
            id: 7,
            version: "a-b".into(),
            extension: "mp3".into(),
            title: "T".into(),
            artist: "A".into(),
            album: String::new(),
            duration_ms: 1000,
            art_key: None,
        };
        let songs = vec![SongRef::Computer(12), SongRef::Phone(song)];
        let command = Command::Start {
            songs,
            index: 1,
            position_ms: 0,
            moved: false,
            source: String::new(),
            mix: false,
        };
        let message = Message::Do { player: COMPUTER.into(), seq: 3, command };
        let json = serde_json::to_string(&message).unwrap();
        assert!(json.starts_with(
            r#"{"type":"do","player":"computer","seq":3,"command":{"do":"start","songs":[12,{"owner":"","id":7,"#
        ));
        assert_eq!(serde_json::from_str::<Message>(&json).unwrap(), message);

        // From an older app.
        let older = r#"{"do":"start","songs":[1],"index":0,"position_ms":0}"#;
        assert!(serde_json::from_str::<Command>(older).is_ok());

        // From a newer app.
        let newer = r#"{"type":"status","player":"x","seen":0,"new":1,"status":{"playing":true,"moving":true,
            "item":1,"song":null,"position_ms":5,"volume":50.0,"muted":false,"shuffle":false}}"#;
        assert!(serde_json::from_str::<Message>(newer).is_ok());
        assert!(serde_json::from_str::<Message>(r#"{"type":"dance"}"#).is_err());
    }
}
