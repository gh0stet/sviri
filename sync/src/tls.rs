//! TLS where the only trusted certificate is the one seen during pairing.

use std::sync::Arc;

use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{CryptoProvider, ring, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime,
};
use tokio_rustls::rustls::version::TLS13;
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, ServerConfig, SignatureScheme,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::{Error, Result};

pub type Fingerprint = [u8; 32];

pub fn fingerprint(certificate: &[u8]) -> Fingerprint {
    *blake3::hash(certificate).as_bytes()
}

/// A new self-signed certificate and its private key, both in DER form.
pub fn new_identity() -> Result<(Vec<u8>, Vec<u8>)> {
    let made = rcgen::generate_simple_self_signed([SERVER_NAME.to_owned()]).map_err(certificate_error)?;
    Ok((made.cert.der().to_vec(), made.signing_key.serialize_der()))
}

pub fn acceptor(certificate: &[u8], key: &[u8]) -> Result<TlsAcceptor> {
    let config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&TLS13])
        .map_err(certificate_error)?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(certificate.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
        )
        .map_err(certificate_error)?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

pub fn connector(pinned: Fingerprint) -> Result<TlsConnector> {
    let provider = Arc::new(provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&TLS13])
        .map_err(certificate_error)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned { fingerprint: pinned, provider }))
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// Ring builds for phones without extra tools. It is marked deprecated because it lacks
/// post-quantum key exchange, which protects recordings of traffic for decades. That does not
/// matter for songs on a home network. Moving to `aws_lc_rs` later changes only this function.
#[allow(deprecated)]
fn provider() -> CryptoProvider {
    ring::default_provider()
}

/// The same for every installation, so it tells a listener nothing.
const SERVER_NAME: &str = "music-app";

pub fn server_name() -> ServerName<'static> {
    ServerName::try_from(SERVER_NAME).expect("a valid name")
}

fn certificate_error(e: impl std::fmt::Display) -> Error {
    Error::Certificate(e.to_string())
}

#[derive(Debug)]
struct Pinned {
    fingerprint: Fingerprint,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        if fingerprint(certificate) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("TLS 1.2 is not used".into()))
    }

    /// The certificate is public, so it proves nothing by itself. This proves that the other side
    /// holds its private key.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
    use tokio_rustls::rustls::sign::CertifiedKey;

    use super::*;

    #[derive(Debug)]
    struct Thief(Arc<CertifiedKey>);

    impl ResolvesServerCert for Thief {
        fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
            Some(self.0.clone())
        }
    }

    async fn connects(pinned: Fingerprint, acceptor: TlsAcceptor) -> bool {
        let (a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { acceptor.accept(b).await.is_ok() });
        connector(pinned).unwrap().connect(server_name(), a).await.is_ok()
    }

    #[tokio::test]
    async fn only_the_pinned_certificate_with_its_key_is_accepted() {
        let (certificate, key) = new_identity().unwrap();
        let (other, other_key) = new_identity().unwrap();
        let pinned = fingerprint(&certificate);
        assert!(connects(pinned, acceptor(&certificate, &key).unwrap()).await);
        assert!(!connects(pinned, acceptor(&other, &other_key).unwrap()).await);

        // Someone who copied the certificate but does not have its key.
        let provider = super::provider();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(other_key));
        let key = provider.key_provider.load_private_key(key).unwrap();
        let stolen = CertifiedKey::new(vec![CertificateDer::from(certificate)], key);
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Thief(Arc::new(stolen))));
        assert!(!connects(pinned, TlsAcceptor::from(Arc::new(config))).await);
    }
}
