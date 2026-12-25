use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params};

use crate::{Error, Library, Result, now_ms};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrackStats {
    /// 1 to 5 stars, or `None` when not rated.
    pub rating: Option<u8>,
    pub play_count: i64,
    /// Unix time in milliseconds.
    pub last_played_at: Option<i64>,
}

/// Whether listening for this long counts as a play: half the track, or four minutes of a long
/// one. Every player uses this, so that counts mean the same on all devices.
pub fn counts_as_play(listened_ms: i64, duration_ms: i64) -> bool {
    listened_ms > 0 && listened_ms >= (duration_ms / 2).min(4 * 60 * 1000)
}

/// Longer than a player ever goes without calling [`PlayCounter::tick`]. A longer gap means that
/// the computer was asleep.
const LONGEST_TICK: Duration = Duration::from_secs(2);

/// Works out when the playing track counts as a play. Only time that was really listened to
/// counts, so seeking towards the end does not.
#[derive(Debug, Default)]
pub struct PlayCounter {
    /// `None` when nothing plays, or when the track was already counted.
    track: Option<(i64, i64)>,
    listened: Duration,
    /// The last tick, if the music has been playing since then.
    playing_since: Option<Instant>,
}

impl PlayCounter {
    /// A track starts from its beginning, also when it repeats.
    pub fn start(&mut self, track: i64, duration_ms: i64) {
        self.track = Some((track, duration_ms));
        self.listened = Duration::ZERO;
    }

    /// Something plays that is not in the library.
    pub fn stop(&mut self) {
        self.track = None;
    }

    /// Call this at least every second, and before [`PlayCounter::start`]. `playing` is whether
    /// music plays from now on. Returns a track once, when it has to be recorded with
    /// [`Library::record_play`].
    pub fn tick(&mut self, playing: bool, now: Instant) -> Option<i64> {
        if let Some(since) = self.playing_since {
            self.listened += now.saturating_duration_since(since).min(LONGEST_TICK);
        }
        self.playing_since = playing.then_some(now);
        let (track, duration_ms) = self.track?;
        if !counts_as_play(self.listened.as_millis() as i64, duration_ms) {
            return None;
        }
        self.track = None;
        Some(track)
    }
}

impl Library {
    /// Rates tracks with 1 to 5 stars. `None` removes the rating.
    pub fn set_rating(&self, tracks: &[i64], rating: Option<u8>) -> Result<()> {
        if rating.is_some_and(|r| !(1..=5).contains(&r)) {
            return Err(Error::Invalid("a rating is 1 to 5 stars"));
        }
        let now = now_ms();
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        for track in tracks {
            // The timestamp always moves forward, even if the clock was set back. Otherwise a
            // sync would undo the change.
            tx.prepare_cached(
                "INSERT INTO track_stats (track_id, rating, rating_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (track_id) DO UPDATE SET
                     rating = excluded.rating, rating_at = max(excluded.rating_at, rating_at + 1)",
            )?
            .execute(params![track, rating, now])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Adds a play to the history. See [`counts_as_play`] for when to call it.
    pub fn record_play(&self, track: i64, played_at_ms: i64) -> Result<()> {
        self.writer()
            .execute("INSERT INTO plays (track_id, played_at) VALUES (?1, ?2)", [track, played_at_ms])?;
        Ok(())
    }

    /// One entry for each id, in the same order.
    pub fn track_stats(&self, tracks: &[i64]) -> Result<Vec<TrackStats>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT rating, play_count, last_played_at FROM track_stats WHERE track_id = ?1",
        )?;
        tracks
            .iter()
            .map(|id| {
                let stats = stmt
                    .query_row([id], |r| {
                        Ok(TrackStats { rating: r.get(0)?, play_count: r.get(1)?, last_played_at: r.get(2)? })
                    })
                    .optional()?;
                Ok(stats.unwrap_or_default())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks every second and returns after how many seconds each play was counted.
    fn listen(counter: &mut PlayCounter, from: &mut Instant, playing: &[bool]) -> Vec<usize> {
        let mut counted = Vec::new();
        for (second, playing) in playing.iter().enumerate() {
            counted.extend(counter.tick(*playing, *from).map(|_| second));
            *from += Duration::from_secs(1);
        }
        counted
    }

    #[test]
    fn half_a_track_counts_once() {
        let (mut counter, mut now) = (PlayCounter::default(), Instant::now());
        for _ in 0..2 {
            counter.tick(true, now);
            counter.start(7, 20_000);
            assert_eq!(listen(&mut counter, &mut now, &[true; 20]), [10]);
        }
    }

    #[test]
    fn pauses_and_sleep_do_not_count() {
        let (mut counter, mut now) = (PlayCounter::default(), Instant::now());
        counter.start(7, 20_000);
        assert_eq!(listen(&mut counter, &mut now, &[true; 8]), [0usize; 0]);
        assert_eq!(listen(&mut counter, &mut now, &[false; 60]), [0usize; 0]);
        // A computer that sleeps for an hour adds no more than the longest tick.
        counter.start(7, 30_000);
        assert_eq!(listen(&mut counter, &mut now, &[true; 8]), [0usize; 0]);
        now += Duration::from_secs(3600);
        assert_eq!(counter.tick(true, now), None);
    }

    #[test]
    fn a_skipped_track_does_not_count() {
        let (mut counter, mut now) = (PlayCounter::default(), Instant::now());
        for track in 0..5 {
            counter.start(track, 20_000);
            assert_eq!(listen(&mut counter, &mut now, &[true; 9]), [0usize; 0]);
        }
    }
}
