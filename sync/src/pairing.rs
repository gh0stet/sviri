//! The text inside the QR code.

use std::net::SocketAddrV4;

use crate::state::{decode, encode};
use crate::tls::Fingerprint;
use crate::{Error, Result};

const PREFIX: &str = "musicapp://pair?";
const VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub addresses: Vec<SocketAddrV4>,
    pub secret: String,
    pub fingerprint: Fingerprint,
}

impl Invitation {
    pub fn to_text(&self) -> String {
        let addresses: Vec<String> = self.addresses.iter().map(ToString::to_string).collect();
        let (addresses, fingerprint) = (addresses.join(","), encode(&self.fingerprint));
        format!("{PREFIX}v={VERSION}&a={addresses}&s={}&f={fingerprint}", self.secret)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let fields = text.trim().strip_prefix(PREFIX).ok_or(Error::BadPairingCode)?;
        let field = |name: &str| {
            fields
                .split('&')
                .find_map(|f| f.split_once('=').filter(|(k, _)| *k == name))
                .map(|(_, value)| value)
                .ok_or(Error::BadPairingCode)
        };
        if field("v")? != VERSION {
            return Err(Error::NewerPairingCode);
        }
        let addresses: Vec<_> = field("a")?.split(',').filter_map(|a| a.parse().ok()).collect();
        if addresses.is_empty() {
            return Err(Error::BadPairingCode);
        }
        Ok(Self {
            addresses,
            secret: field("s")?.to_owned(),
            fingerprint: decode(field("f")?).and_then(|f| f.try_into().ok()).ok_or(Error::BadPairingCode)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_round_trip_and_rejects_the_rest() {
        let invitation = Invitation {
            addresses: vec!["192.168.1.5:47860".parse().unwrap(), "10.0.0.5:1".parse().unwrap()],
            secret: "abc-_".into(),
            fingerprint: [250; 32],
        };
        let text = invitation.to_text();
        assert_eq!(Invitation::parse(&text).unwrap(), invitation);
        assert!(matches!(Invitation::parse(&text.replace("v=1", "v=2")), Err(Error::NewerPairingCode)));
        for bad in ["", "https://example.com", &text[..text.len() - 1], &text.replace("a=", "b=")] {
            assert!(matches!(Invitation::parse(bad), Err(Error::BadPairingCode)), "{bad}");
        }
    }
}
