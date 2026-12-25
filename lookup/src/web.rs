use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ureq::Agent;
use ureq::http::StatusCode;

/// The services ask for a name and an address, so that they can reach the makers of an app that
/// misbehaves. This is the app's, and never the user's.
const ADDRESS: &str = "https://github.com/gh0stet/sviri";

/// Larger than any answer that we ask for.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

const ATTEMPTS: u32 = 5;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no connection to {0}")]
    Offline(String),
    /// It keeps saying that it has too much to do, or that we ask too often.
    #[error("{0} is busy")]
    Busy(String),
    #[error("{0} gave an answer that this version does not understand: {1}")]
    Unexpected(String, String),
    #[error(transparent)]
    Library(#[from] music_core::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Where the answers come from. Tests have their own.
pub trait Web: Send + Sync {
    /// `None` if there is nothing at this address.
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>>;
}

/// Asks the real services, never faster than they allow.
pub struct Internet {
    agent: Agent,
    /// For tests: a server that stands in for all services.
    instead: Option<String>,
    /// When each host may be asked again.
    next: Mutex<HashMap<String, Instant>>,
}

impl Internet {
    /// `version` is that of the app.
    pub fn new(version: &str) -> Self {
        Self::with(version, None)
    }

    /// Asks `server` instead of the services, for `http://server/the.real.host/path`.
    pub fn instead(version: &str, server: &str) -> Self {
        Self::with(version, Some(server.to_owned()))
    }

    fn with(version: &str, instead: Option<String>) -> Self {
        let config = Agent::config_builder()
            .user_agent(format!("Sviri/{version} ( {ADDRESS} )"))
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .https_only(instead.is_none());
        #[cfg(not(target_os = "android"))]
        let config = config.tls_config(
            ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build(),
        );
        Self { agent: config.build().into(), instead, next: Mutex::default() }
    }
}

/// The time between two requests. MusicBrainz allows one a second, LRCLIB about 90 a minute, and the
/// Cover Art Archive has no rule.
fn pause(host: &str) -> Duration {
    Duration::from_millis(match host {
        "musicbrainz.org" => 1100,
        "lrclib.net" => 750,
        _ => 500,
    })
}

impl Internet {
    /// Waits for the turn of this request.
    fn wait(&self, host: &str) {
        if self.instead.is_some() {
            return;
        }
        let at = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            let turn = next.get(host).copied().unwrap_or_else(Instant::now).max(Instant::now());
            next.insert(host.to_owned(), turn + pause(host));
            turn
        };
        thread::sleep(at.saturating_duration_since(Instant::now()));
    }
}

impl Web for Internet {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        let host = url.split('/').nth(2).unwrap_or_default();
        let address = match &self.instead {
            Some(server) => url.replacen("https:/", server, 1),
            None => url.to_owned(),
        };
        for attempt in 0..ATTEMPTS {
            self.wait(host);
            let mut answer = self.agent.get(&address).call().map_err(|_| Error::Offline(host.into()))?;
            let status = answer.status();
            if status.is_success() {
                let body = answer.body_mut().with_config().limit(MAX_BYTES).read_to_vec();
                return body.map(Some).map_err(|_| Error::Offline(host.into()));
            }
            match status {
                StatusCode::NOT_FOUND => return Ok(None),
                StatusCode::TOO_MANY_REQUESTS
                | StatusCode::BAD_GATEWAY
                | StatusCode::SERVICE_UNAVAILABLE
                | StatusCode::GATEWAY_TIMEOUT
                | StatusCode::INTERNAL_SERVER_ERROR => {}
                _ => return Err(Error::Unexpected(host.into(), status.to_string())),
            }
            if attempt + 1 < ATTEMPTS {
                let asked = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
                let seconds = asked.unwrap_or(2u64 << attempt).min(60);
                thread::sleep(Duration::from_millis(seconds * 1000 + fastrand::u64(0..500)));
            }
        }
        Err(Error::Busy(host.into()))
    }
}

pub fn read<'a, T: serde::Deserialize<'a>>(host: &str, answer: &'a [u8]) -> Result<T> {
    serde_json::from_slice(answer).map_err(|e| Error::Unexpected(host.into(), e.to_string()))
}

/// Makes any text safe to be the value of a parameter.
pub fn encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte.into()),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
        out
    })
}
