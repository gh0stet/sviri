//! Wi-Fi sync between a desktop that holds the library and a phone.
//!
//! The protocol is described in `docs/sync-protocol.md`. [`Server`] runs on the desktop,
//! [`Client`] on the phone. [`Phone`] decides when
//! the client syncs and downloads, which is what an app wants. Both sides run their own background threads. Their methods block, so call
//! them from a worker thread, never from async code.

mod client;
mod connection;
pub mod control;
mod discovery;
mod error;
mod local;
mod pairing;
mod phone;
mod range;
mod receive;
mod server;
mod state;
mod tls;
mod transfer;
mod upload;

pub use client::{Client, DownloadProgress, DownloadReport, SyncReport};
pub use error::{Error, Result};
pub use phone::{Activity, Phone, PhoneStatus, Problem};
pub use server::{Device, PairingCode, Server, ServerEvent};

/// Used when it is free, so that a firewall rule keeps working.
pub const DEFAULT_PORT: u16 = 47860;
