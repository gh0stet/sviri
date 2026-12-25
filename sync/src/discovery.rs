//! Finds the desktop again after its address changed, with DNS-SD.

use std::collections::HashSet;
use std::net::SocketAddrV4;
use std::time::Duration;

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc::UnboundedSender;

use crate::state::encode;
use crate::tls::Fingerprint;

const SERVICE: &str = "_musicapp-sync._tcp.local.";

/// Enough to tell desktops apart. The certificate does the real check.
fn short_id(fingerprint: &Fingerprint) -> String {
    encode(fingerprint)[..16].to_owned()
}

/// Announces the server until dropped.
pub struct Announcement {
    daemon: ServiceDaemon,
    name: String,
}

impl Announcement {
    /// `None` if the system does not allow it. Pairing and known addresses work without.
    pub fn start(fingerprint: &Fingerprint, port: u16) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        daemon.disable_interface(IfKind::IPv6).ok()?;
        let id = short_id(fingerprint);
        // Host names ignore case and allow few characters, so this one is a hash of its own.
        let host = format!("{}.local.", &blake3::hash(fingerprint).to_hex()[..16]);
        let info = ServiceInfo::new(SERVICE, &id, &host, "", port, &[("id", id.as_str())][..]).ok()?;
        let info = info.enable_addr_auto();
        let name = info.get_fullname().to_owned();
        daemon.register(info).ok()?;
        Some(Self { daemon, name })
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        // Says goodbye, so phones do not remember a server that is gone.
        if let Ok(done) = self.daemon.unregister(&self.name) {
            let _ = done.recv_timeout(Duration::from_millis(500));
        }
        let _ = self.daemon.shutdown();
    }
}

/// Sends the addresses of the desktop with this fingerprint to `found` as they come in, until
/// `timeout`. A computer with virtual network adapters announces several, one by one, and often
/// only one of them works.
pub async fn find(fingerprint: &Fingerprint, timeout: Duration, found: UnboundedSender<SocketAddrV4>) {
    let Ok(daemon) = ServiceDaemon::new() else { return };
    // Also runs when the search is dropped halfway.
    let daemon = StopOnDrop(daemon);
    let _ = daemon.0.disable_interface(IfKind::IPv6);
    let Ok(events) = daemon.0.browse(SERVICE) else { return };
    let id = short_id(fingerprint);
    let mut sent = HashSet::new();
    let search = async {
        while let Ok(event) = events.recv_async().await {
            let ServiceEvent::ServiceResolved(service) = event else { continue };
            if service.get_property_val_str("id") != Some(&id) {
                continue;
            }
            for ip in service.get_addresses_v4() {
                let address = SocketAddrV4::new(ip, service.get_port());
                if sent.insert(address) && found.send(address).is_err() {
                    return;
                }
            }
        }
    };
    let _ = tokio::time::timeout(timeout, search).await;
}

struct StopOnDrop(ServiceDaemon);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    #[tokio::test]
    async fn finds_the_right_desktop_and_only_that() {
        let _other = Announcement::start(&[1; 32], 1111).unwrap();
        let _wanted = Announcement::start(&[2; 32], 2222).unwrap();
        let (found, mut addresses) = unbounded_channel();
        let first = tokio::select! {
            () = find(&[2; 32], Duration::from_secs(8), found) => None,
            first = addresses.recv() => first,
        };
        assert_eq!(first.unwrap().port(), 2222);
        let (found, mut addresses) = unbounded_channel();
        find(&[3; 32], Duration::from_secs(1), found).await;
        assert!(addresses.recv().await.is_none());
    }
}
