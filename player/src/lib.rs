//! Desktop playback: a queue, gapless playback and ReplayGain on top of libmpv.
//!
//! The crate takes file paths and knows nothing about the library database. [`Player`] is the
//! whole API. Its methods hand work to a background thread and return at once, so they are safe
//! to call from a UI thread. Results arrive as [`Event`]s, and [`Player::status`] can be polled
//! for things that move, such as the position.

mod aac;
#[cfg(windows)]
mod awake;
mod engine;
mod error;
mod ffi;
mod gain;
mod mpv;
#[cfg(windows)]
mod overlay;
mod queue;
mod stream;
mod waveform;

#[cfg(windows)]
pub use awake::{Awake, on_battery, sleeps_despite_requests};
pub use engine::{Config, Device, Event, Output, Player, State, Status};
pub use error::{Error, Result};
pub use gain::{GainMode, ReplayGain};
#[cfg(windows)]
pub use overlay::{Button, MediaOverlay, NowPlaying};
pub use queue::{Item, ItemId, Repeat, Snapshot};
pub use stream::{OpenStream, STREAM_PREFIX, SongStream};
pub use waveform::waveform;
