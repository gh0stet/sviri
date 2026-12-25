//! Connects the player to the media keys of the keyboard and to the system's media panel.
//! Only Windows for now: elsewhere this does nothing.

use std::sync::Weak;

use music_player::Player;

use crate::api::player::PlayerUpdate;

#[cfg(windows)]
pub use windows::MediaKeys;

#[cfg(not(windows))]
pub struct MediaKeys;

#[cfg(not(windows))]
impl MediaKeys {
    pub fn new(_player: Weak<Player>) -> Self {
        Self
    }

    pub fn show(&mut self, _update: &PlayerUpdate) {}
}

#[cfg(windows)]
mod windows {
    use music_player::{Button, MediaOverlay, NowPlaying, State};

    use super::*;
    use crate::api::player::PlayState;

    /// Set in `app/windows/runner/win32_window.cpp`.
    const WINDOW_CLASS: &str = "FLUTTER_RUNNER_WIN32_WINDOW";

    pub struct MediaKeys {
        /// `None` when Windows refused. The app works without media keys.
        overlay: Option<MediaOverlay>,
        shown: Option<NowPlaying>,
    }

    impl MediaKeys {
        pub fn new(player: Weak<Player>) -> Self {
            let overlay = MediaOverlay::new(WINDOW_CLASS, move |button| {
                let Some(player) = player.upgrade() else { return };
                match button {
                    Button::Play => player.play(),
                    Button::Pause => player.pause(),
                    Button::Stop => player.stop(),
                    Button::Next => player.next(),
                    Button::Previous => player.previous(),
                }
            });
            Self { overlay: overlay.ok(), shown: None }
        }

        pub fn show(&mut self, update: &PlayerUpdate) {
            let Some(overlay) = &self.overlay else { return };
            let track = if let Some(track) = &update.track {
                NowPlaying {
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    cover: track.cover.clone(),
                }
            } else if let Some(song) = &update.other_song {
                NowPlaying {
                    title: song.title.clone(),
                    artist: song.artist.clone(),
                    album: song.album.clone(),
                    cover: None,
                }
            } else {
                return;
            };
            let _ = overlay.set_state(match update.state {
                PlayState::Stopped => State::Stopped,
                PlayState::Playing => State::Playing,
                PlayState::Paused => State::Paused,
            });
            if self.shown.as_ref() != Some(&track) {
                let _ = overlay.set_track(&track);
                self.shown = Some(track);
            }
        }
    }
}
