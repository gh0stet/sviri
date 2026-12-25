//! Bridge between Flutter and `music_core`. Converts types and nothing else.

#[cfg(target_os = "android")]
mod android;
pub mod api;
mod autoplay;
#[cfg(windows)]
mod firewall_command;
mod frb_generated;
mod media_keys;
mod open_file;
mod session;
mod stage;
mod stay_awake;
