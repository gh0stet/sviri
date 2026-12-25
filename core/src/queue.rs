use rusqlite::{OptionalExtension, params};

use crate::{Error, Library, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// What was playing, so that the app can continue where it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Queue {
    /// Track ids in their original order. A track can appear more than once.
    pub tracks: Vec<i64>,
    /// When shuffle is on: indexes into `tracks`, in the order they play. Turning shuffle off
    /// is setting this to `None`.
    pub shuffle: Option<Vec<u32>>,
    /// Index into `tracks` of the current track.
    pub current: u32,
    /// How far the current track has played.
    pub position_ms: i64,
    pub repeat: Repeat,
    /// What autoplay has picked to follow `tracks`.
    pub autoplay: Vec<i64>,
    /// What the queue was started from, such as the name of an album. Can be empty.
    pub source: String,
    /// Whether it was started from a single song, which `source` then names.
    pub mix: bool,
}

struct Entry {
    position: i64,
    track: i64,
    shuffle_position: Option<i64>,
    missing: bool,
    autoplay: bool,
}

/// The queue as stored, with entries sorted by position.
struct Saved {
    entries: Vec<Entry>,
    current: i64,
    position_ms: i64,
    repeat: Repeat,
    source: String,
    mix: bool,
}

impl Library {
    /// Saves the whole queue. While a track plays, [`Library::save_queue_position`] is enough.
    /// An empty queue clears the saved one.
    pub fn save_queue(&self, queue: &Queue) -> Result<()> {
        let mut shuffle_positions = vec![None; queue.tracks.len()];
        if let Some(order) = &queue.shuffle {
            for (place, index) in order.iter().enumerate() {
                match shuffle_positions.get_mut(*index as usize) {
                    Some(slot @ None) => *slot = Some(place as i64),
                    _ => return Err(Error::Invalid("the shuffle order does not match the queue")),
                }
            }
            if order.len() != queue.tracks.len() {
                return Err(Error::Invalid("the shuffle order does not match the queue"));
            }
        }
        if !queue.tracks.is_empty() && queue.current as usize >= queue.tracks.len() {
            return Err(Error::Invalid("the current track is not in the queue"));
        }

        let mut conn = self.writer();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM queue_items", [])?;
        tx.execute("DELETE FROM queue_state", [])?;
        if !queue.tracks.is_empty() {
            let mut insert = tx.prepare_cached(
                "INSERT INTO queue_items (position, track_id, shuffle_position, autoplay)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (i, (track, shuffle)) in queue.tracks.iter().zip(shuffle_positions).enumerate() {
                insert.execute(params![i as i64, track, shuffle, false])?;
            }
            for (i, track) in (queue.tracks.len()..).zip(&queue.autoplay) {
                insert.execute(params![i as i64, track, None::<i64>, true])?;
            }
            let repeat = match queue.repeat {
                Repeat::Off => 0,
                Repeat::All => 1,
                Repeat::One => 2,
            };
            tx.execute(
                "INSERT INTO queue_state (id, current, position_ms, repeat, source, mix)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5)",
                params![queue.current, queue.position_ms, repeat, queue.source, queue.mix],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Cheap enough to call every few seconds. Does nothing if `current` is not in the saved queue.
    pub fn save_queue_position(&self, current: u32, position_ms: i64) -> Result<()> {
        self.writer()
            .prepare_cached(
                "UPDATE queue_state SET current = ?1, position_ms = ?2
                 WHERE EXISTS (SELECT 1 FROM queue_items WHERE position = ?1)",
            )?
            .execute(params![current, position_ms])?;
        Ok(())
    }

    /// The saved queue without the tracks whose file is gone, or `None` if nothing is left to
    /// play. If the current track is gone, the next one that is left becomes current.
    pub fn load_queue(&self) -> Result<Option<Queue>> {
        let Some(Saved { entries, current, position_ms, repeat, source, mix }) = self.read_queue()? else {
            return Ok(None);
        };

        let last = entries.last().map_or(0, |e| e.position);
        let (autoplay, entries): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|e| e.autoplay);
        let autoplay_kept: Vec<i64> = autoplay.iter().filter(|e| !e.missing).map(|e| e.track).collect();

        let mut play_order: Vec<&Entry> = entries.iter().collect();
        play_order.sort_by_key(|e| e.shuffle_position.unwrap_or(e.position));
        let at = play_order.iter().position(|e| e.position == current);
        let resume = at
            .and_then(|at| play_order[at..].iter().find(|e| !e.missing))
            .or_else(|| play_order.iter().find(|e| !e.missing));
        let Some(resume) = resume else {
            return Ok(None);
        };

        // `entries` is sorted by position, so the new index of a kept one can be searched for.
        let kept: Vec<&Entry> = entries.iter().filter(|e| !e.missing).collect();
        let new_index = |e: &Entry| kept.partition_point(|k| k.position < e.position) as u32;
        let shuffled = entries.iter().all(|e| e.shuffle_position.is_some());
        let queue = Queue {
            tracks: kept.iter().map(|e| e.track).collect(),
            shuffle: shuffled
                .then(|| play_order.iter().filter(|e| !e.missing).map(|e| new_index(e)).collect()),
            current: new_index(resume),
            position_ms: if resume.position == current { position_ms } else { 0 },
            repeat,
            autoplay: autoplay_kept,
            source,
            mix,
        };
        // The indexes have shifted. Save them, so that save_queue_position keeps meaning the same.
        if last + 1 != (queue.tracks.len() + queue.autoplay.len()) as i64 {
            self.save_queue(&queue)?;
        }
        Ok(Some(queue))
    }

    fn read_queue(&self) -> Result<Option<Saved>> {
        let mut conn = self.reader();
        // Both queries must see the same save.
        let tx = conn.transaction()?;
        let state = tx
            .query_row("SELECT current, position_ms, repeat, source, mix FROM queue_state", [], |r| {
                let repeat = match r.get(2)? {
                    1 => Repeat::All,
                    2 => Repeat::One,
                    _ => Repeat::Off,
                };
                Ok((r.get(0)?, r.get(1)?, repeat, r.get(3)?, r.get(4)?))
            })
            .optional()?;
        let Some((current, position_ms, repeat, source, mix)) = state else {
            return Ok(None);
        };
        let mut stmt = tx.prepare_cached(
            "SELECT q.position, q.track_id, q.shuffle_position, t.missing, q.autoplay
             FROM queue_items q JOIN tracks t ON t.id = q.track_id
             ORDER BY q.position",
        )?;
        let entries = stmt
            .query_map([], |r| {
                Ok(Entry {
                    position: r.get(0)?,
                    track: r.get(1)?,
                    shuffle_position: r.get(2)?,
                    missing: r.get(3)?,
                    autoplay: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(Saved { entries, current, position_ms, repeat, source, mix }))
    }
}
