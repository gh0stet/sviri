//! The connection that both sides keep open: messages, pings, and how late a message is.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::Receiver;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

use super::Message;

/// Often enough to keep a sleeping phone's Wi-Fi in touch, and to notice a dead connection.
const PING_EVERY: Duration = Duration::from_secs(10);
pub const DEAD_AFTER: Duration = Duration::from_secs(25);
/// A start with ten thousand songs of a phone is about 2 MB.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;
/// Commands that are later than this are not carried out.
pub const LATE_AFTER: Duration = Duration::from_secs(3);
/// Messages that may wait for a slow receiver before it counts as gone.
pub const WAITING_MESSAGES: usize = 256;

#[derive(Serialize)]
struct Outgoing {
    t: i64,
    m: Message,
}

#[derive(Deserialize)]
struct Incoming {
    t: i64,
    m: serde_json::Value,
}

/// Compares the clocks of both devices. They can differ by hours, and that does not matter.
#[derive(Default)]
struct Clock {
    /// Theirs to ours, from the last quick answer to a ping.
    offset: Option<i64>,
}

impl Clock {
    fn answered(&mut self, asked: i64, theirs: i64, now: i64) {
        if (0..1000).contains(&(now - asked)) {
            self.offset = Some(now - theirs);
        }
    }

    fn is_late(&self, theirs: i64, now: i64) -> bool {
        self.offset.is_some_and(|offset| now - theirs - offset > LATE_AFTER.as_millis() as i64)
    }
}

/// Wall time and not a monotonic clock, because that one stops while a phone sleeps.
fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Passes messages until the connection breaks or `outgoing` is closed. `on_message` also gets
/// whether the message is too late to act on.
pub async fn run<F: Future<Output = ()>>(
    stream: impl AsyncRead + AsyncWrite,
    mut outgoing: Receiver<Message>,
    mut on_message: impl FnMut(Message, bool) -> F,
) {
    let (read, write) = tokio::io::split(stream);
    let codec = LengthDelimitedCodec::builder().max_frame_length(MAX_MESSAGE).new_codec();
    let mut read = std::pin::pin!(FramedRead::new(read, codec.clone()));
    let mut write = std::pin::pin!(FramedWrite::new(write, codec));
    let mut pings = tokio::time::interval(PING_EVERY);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    let (mut clock, mut ping, mut pinged_at) = (Clock::default(), 0, 0);
    loop {
        let send = tokio::select! {
            message = outgoing.recv() => match message {
                Some(message) => message,
                None => return,
            },
            frame = read.next() => {
                let Some(Ok(frame)) = frame else { return };
                last_heard = Instant::now();
                let Ok(Incoming { t, m }) = serde_json::from_slice(&frame) else { return };
                match serde_json::from_value(m) {
                    Ok(Message::Ping { n }) => Message::Pong { n },
                    Ok(Message::Pong { n }) => {
                        if n == ping {
                            clock.answered(pinged_at, t, now_ms());
                        }
                        continue;
                    }
                    Ok(message) => {
                        on_message(message, clock.is_late(t, now_ms())).await;
                        continue;
                    }
                    // From a newer app.
                    Err(_) => continue,
                }
            }
            _ = pings.tick() => {
                (ping, pinged_at) = (ping + 1, now_ms());
                Message::Ping { n: ping }
            }
            () = tokio::time::sleep_until(last_heard + DEAD_AFTER) => return,
        };
        let Ok(json) = serde_json::to_vec(&Outgoing { t: now_ms(), m: send }) else { continue };
        let sent = tokio::time::timeout(DEAD_AFTER, write.send(Bytes::from(json))).await;
        if !matches!(sent, Ok(Ok(()))) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_messages_are_found_although_the_clocks_differ() {
        let mut clock = Clock::default();
        assert!(!clock.is_late(0, 50_000), "nothing is known yet");
        // Their clock is 100 s behind.
        clock.answered(200_000, 100_020, 200_040);
        assert!(!clock.is_late(110_000, 210_100));
        assert!(clock.is_late(110_000, 214_000));
        // A slow answer says little, so the old value stays.
        clock.answered(300_000, 200_010, 305_000);
        assert!(!clock.is_late(210_000, 310_100));
        // The user sets the clock. The next ping gets over it.
        clock.answered(9_000_000, 210_000, 9_000_010);
        assert!(!clock.is_late(211_000, 9_001_100));
    }
}
