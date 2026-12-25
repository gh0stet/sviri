//! Puts the desktop player on the stage where phones control it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use music_core::Library;
use music_player::{Item, ItemId, OpenStream, Player, STREAM_PREFIX, SongStream, State};
use music_sync::control::{
    self, ArrivingSong, Command, MixFilter, NowPlaying, PhoneSong, QueueItem, QueueView, Repeat, SongRef,
    Stage, Status,
};

use crate::autoplay::{Autoplay, Source};

/// The player as phones see it.
pub struct Controlled {
    pub player: Arc<Player>,
    pub library: Arc<Library>,
    pub autoplay: Arc<Autoplay>,
    /// Weak, because the stage has this.
    pub stage: Weak<Stage>,
}

impl control::Player for Controlled {
    fn status(&self) -> Status {
        let status = self.player.status();
        let song = status.current.as_ref().and_then(|item| self.now_playing(&item.path));
        let playing = status.state == State::Playing;
        Status {
            playing,
            moving: playing && status.duration.is_some(),
            item: status.current.map(|item| u64::from(item.id) as i64),
            song,
            position_ms: status.position.as_millis() as i64,
            volume: status.volume,
            muted: status.muted,
            shuffle: status.shuffle,
            repeat: match status.repeat {
                music_player::Repeat::Off => Repeat::Off,
                music_player::Repeat::All => Repeat::All,
                music_player::Repeat::One => Repeat::One,
            },
        }
    }

    fn queue_mark(&self) -> u64 {
        let (next, own, more) = self.up_next();
        let info = self.autoplay.info();
        let mut hasher = DefaultHasher::new();
        next.iter().for_each(|item| item.id.hash(&mut hasher));
        (own, more, info.source.name, info.source.mix, info.topic).hash(&mut hasher);
        (self.autoplay.filter() as u8).hash(&mut hasher);
        hasher.finish()
    }

    fn queue(&self) -> QueueView {
        let (next, own, more) = self.up_next();
        let info = self.autoplay.info();
        let items = next.iter().map(|item| QueueItem {
            item: u64::from(item.id) as i64,
            song: self.now_playing(&item.path).unwrap_or_default(),
        });
        QueueView {
            items: items.collect(),
            more,
            own,
            source: info.source.name,
            mix: info.source.mix,
            filter: match self.autoplay.filter() {
                music_core::MixFilter::All => MixFilter::All,
                music_core::MixFilter::Favourites => MixFilter::Favourites,
                music_core::MixFilter::RarelyPlayed => MixFilter::RarelyPlayed,
                music_core::MixFilter::Similar => MixFilter::Similar,
            },
            topic: info.topic,
        }
    }

    fn run(&self, command: Command) -> Result<(), String> {
        let player = &self.player;
        match command {
            Command::Play => player.play(),
            Command::Pause => player.pause(),
            Command::Next { .. } => player.next(),
            Command::Previous { .. } => player.previous(),
            Command::Seek { position_ms, .. } => player.seek(millis(position_ms)),
            Command::SetVolume { volume } => player.set_volume(volume),
            Command::SetMuted { muted } => player.set_muted(muted),
            Command::SetShuffle { shuffle } => player.set_shuffle(shuffle),
            Command::SetRepeat { repeat } => player.set_repeat(match repeat {
                Repeat::Off => music_player::Repeat::Off,
                Repeat::All => music_player::Repeat::All,
                Repeat::One => music_player::Repeat::One,
            }),
            Command::Start { songs, index, position_ms, moved, source, mix } => {
                // Without the songs that are gone from the library since the phone's last sync.
                let start = self.paths(&songs[..index.min(songs.len())])?.len();
                let paths = self.paths(&songs)?;
                if paths.is_empty() {
                    return Err("The computer does not have these songs any more".into());
                }
                let started = self.autoplay.start(player, Source { name: source, mix }, || {
                    Ok(match moved {
                        true => player.take_over(paths, start, millis(position_ms), true)?,
                        false => player.play_all(paths, start)?,
                    })
                });
                started.map_err(|e| e.to_string())?;
                if mix {
                    player.set_repeat(music_player::Repeat::Off);
                    self.autoplay.set_on_for_now();
                }
            }
            Command::PlayNext { songs } => {
                self.autoplay.edited();
                player.insert_next(self.paths(&songs)?).map_err(|e| e.to_string())?;
            }
            Command::Enqueue { songs } => {
                self.autoplay.edited();
                player.append(self.paths(&songs)?).map_err(|e| e.to_string())?;
            }
            Command::JumpTo { item } => player.jump_to(item_id(item)),
            Command::Remove { item } => self.autoplay.remove(&self.library, player, item_id(item)),
            Command::Move { item, after } => {
                self.autoplay.edited();
                let (item, after) = (item_id(item), item_id(after));
                let queue = player.queue();
                // Without `after` the phone has seen another queue than this one.
                let place = queue.iter().filter(|other| other.id != item).position(|other| other.id == after);
                if let Some(place) = place {
                    player.move_to(item, place + 1);
                }
            }
            Command::SetMixFilter { filter } => {
                let filter = match filter {
                    MixFilter::All => music_core::MixFilter::All,
                    MixFilter::Favourites => music_core::MixFilter::Favourites,
                    MixFilter::RarelyPlayed => music_core::MixFilter::RarelyPlayed,
                    MixFilter::Similar => music_core::MixFilter::Similar,
                };
                self.autoplay.set_filter(filter, player);
                self.autoplay.fill(&self.library, player).map_err(|e| e.to_string())?;
            }
        }
        // Waits until the player has done it.
        player.snapshot();
        Ok(())
    }
}

impl Controlled {
    /// The next items, how many of them are the user's own, and how many more there are.
    fn up_next(&self) -> (Vec<Item>, usize, usize) {
        let (queue, own) = self.player.queue_and_own();
        let current = self.player.status().current.map(|item| item.id);
        let first = queue.iter().position(|item| Some(item.id) == current).map_or(0, |index| index + 1);
        let end = queue.len().min(first + QueueView::MOST);
        (queue[first..end].to_vec(), own.clamp(first, end) - first, queue.len() - end)
    }

    fn now_playing(&self, path: &Path) -> Option<NowPlaying> {
        if let Some(song) = guest(self.stage.upgrade().as_deref(), path) {
            let PhoneSong { owner, id, title, artist, album, duration_ms, .. } = song;
            return Some(NowPlaying { owner: Some(owner), id, title, artist, album, duration_ms });
        }
        let Some(track) = path.to_str().and_then(|path| self.library.track_at(path).ok()?) else {
            // Opened from outside the library. The tags would have to be read again and again.
            let title = path.file_stem()?.to_string_lossy().into_owned();
            let (artist, album) = Default::default();
            return Some(NowPlaying { owner: None, id: 0, title, artist, album, duration_ms: 0 });
        };
        Some(NowPlaying {
            owner: None,
            id: track.id,
            title: track.title,
            artist: track.artist,
            album: track.album,
            duration_ms: track.duration_ms,
        })
    }

    fn paths(&self, songs: &[SongRef]) -> Result<Vec<PathBuf>, String> {
        let stage = self.stage.upgrade().ok_or("The player has ended")?;
        let mut paths = Vec::with_capacity(songs.len());
        for song in songs {
            match song {
                SongRef::Computer(id) => {
                    let tracks = self.library.tracks(&[*id]).map_err(|e| e.to_string())?;
                    paths.extend(tracks.into_iter().map(|track| PathBuf::from(track.path)));
                }
                SongRef::Phone(song) => {
                    paths.push(format!("{STREAM_PREFIX}{}", stage.add_song(song)).into());
                }
            }
        }
        Ok(paths)
    }
}

/// The key of a song that is only on a phone, from its path in the queue.
pub fn guest_key(path: &Path) -> Option<&str> {
    path.to_str()?.strip_prefix(STREAM_PREFIX)
}

/// A song in the queue that is only on a phone.
pub fn guest(stage: Option<&Stage>, path: &Path) -> Option<PhoneSong> {
    stage?.song(guest_key(path)?)
}

/// Lets the player read the songs of phones. `stage` gets there after the player has started.
pub fn streams(stage: Arc<std::sync::OnceLock<Weak<Stage>>>) -> OpenStream {
    Arc::new(move |path| {
        let stage = stage.get().and_then(Weak::upgrade).ok_or(std::io::ErrorKind::NotConnected)?;
        let key = path.strip_prefix(STREAM_PREFIX).unwrap_or(path);
        Ok(Box::new(Arriving(stage.open(key)?)))
    })
}

struct Arriving(ArrivingSong);

impl std::io::Read for Arriving {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl std::io::Seek for Arriving {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

impl SongStream for Arriving {
    fn size(&self) -> Option<u64> {
        Some(self.0.size())
    }

    fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        self.0.canceller()
    }
}

fn item_id(item: i64) -> ItemId {
    ItemId::from(item as u64)
}

fn millis(ms: i64) -> Duration {
    Duration::from_millis(ms.max(0) as u64)
}
