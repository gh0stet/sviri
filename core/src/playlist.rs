use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};

use crate::text::sort_key;
use crate::{Error, Library, Result, SmartRules, now_ms};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    /// Filled by rules instead of by hand. See [`Library::smart_rules`].
    pub smart: bool,
}

/// One place in a playlist. The same track can be in a playlist more than once, so edits name
/// the item and not the track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaylistItem {
    pub id: i64,
    pub track: i64,
}

/// Tracks whose file is missing are left out of every list, but they keep their place in the
/// playlist and show up again when the file returns.
///
/// Timestamps always move forward, even if the clock was set back. Otherwise a sync would undo
/// the change.
impl Library {
    /// All playlists by name.
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let conn = self.reader();
        let mut stmt =
            conn.prepare_cached("SELECT id, name, rules IS NOT NULL FROM playlists WHERE deleted = 0")?;
        let rows =
            stmt.query_map([], |r| Ok(Playlist { id: r.get(0)?, name: r.get(1)?, smart: r.get(2)? }))?;
        let mut playlists: Vec<Playlist> = rows.collect::<rusqlite::Result<_>>()?;
        playlists.sort_by_cached_key(|p| (sort_key(&p.name), p.id));
        Ok(playlists)
    }

    /// Creates a playlist that holds `tracks`. Also how to save the queue as a playlist, or to
    /// freeze what a smart playlist contains now.
    pub fn create_playlist(&self, name: &str, tracks: &[i64]) -> Result<i64> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        let id = insert_playlist(&tx, name, None)?;
        append(&tx, id, tracks)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn create_smart_playlist(&self, name: &str, rules: &SmartRules) -> Result<i64> {
        insert_playlist(&self.writer(), name, Some(&rules.to_json()))
    }

    pub fn rename_playlist(&self, playlist: i64, name: &str) -> Result<()> {
        found(self.writer().execute(
            "UPDATE playlists SET name = ?2, name_at = max(?3, name_at + 1) WHERE id = ?1 AND deleted = 0",
            params![playlist, valid_name(name)?, now_ms()],
        )?)
    }

    /// Can be undone with [`Library::restore_playlist`].
    pub fn delete_playlist(&self, playlist: i64) -> Result<()> {
        self.set_playlist_deleted(playlist, true)
    }

    pub fn restore_playlist(&self, playlist: i64) -> Result<()> {
        self.set_playlist_deleted(playlist, false)
    }

    /// Track ids in playlist order, for a playlist of either kind.
    pub fn playlist_tracks(&self, playlist: i64) -> Result<Vec<i64>> {
        match self.rules_json(playlist)? {
            Some(json) => self.smart_tracks(&SmartRules::from_json(&json)?),
            None => Ok(self.playlist_items(playlist)?.into_iter().map(|i| i.track).collect()),
        }
    }

    /// The items of a playlist that is filled by hand. A smart playlist has none.
    pub fn playlist_items(&self, playlist: i64) -> Result<Vec<PlaylistItem>> {
        self.rules_json(playlist)?;
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT i.id, i.track_id
             FROM playlist_items i JOIN tracks t ON t.id = i.track_id
             WHERE i.playlist_id = ?1 AND i.deleted = 0 AND t.missing = 0
             ORDER BY i.position, i.uid",
        )?;
        let rows = stmt.query_map([playlist], |r| Ok(PlaylistItem { id: r.get(0)?, track: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds tracks in front of the item `before`, or at the end. Returns the new item ids.
    pub fn add_to_playlist(&self, playlist: i64, tracks: &[i64], before: Option<i64>) -> Result<Vec<i64>> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        require_manual(&tx, playlist)?;
        let items = append(&tx, playlist, tracks)?;
        if before.is_some() {
            arrange(&tx, playlist, &items, before)?;
        }
        tx.commit()?;
        Ok(items)
    }

    /// Moves items in front of the item `before`, or to the end. They keep their relative order.
    pub fn move_playlist_items(&self, playlist: i64, items: &[i64], before: Option<i64>) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        require_manual(&tx, playlist)?;
        arrange(&tx, playlist, items, before)?;
        tx.commit()?;
        Ok(())
    }

    /// Can be undone with [`Library::restore_playlist_items`].
    pub fn remove_playlist_items(&self, items: &[i64]) -> Result<()> {
        self.set_items_deleted(items, true)
    }

    /// Puts removed items back where they were.
    pub fn restore_playlist_items(&self, items: &[i64]) -> Result<()> {
        self.set_items_deleted(items, false)
    }

    /// The rules of a smart playlist, or `None` if the playlist is filled by hand.
    pub fn smart_rules(&self, playlist: i64) -> Result<Option<SmartRules>> {
        self.rules_json(playlist)?.map(|json| SmartRules::from_json(&json)).transpose()
    }

    pub fn set_smart_rules(&self, playlist: i64, rules: &SmartRules) -> Result<()> {
        found(self.writer().execute(
            "UPDATE playlists SET rules = ?2, rules_at = max(?3, rules_at + 1)
             WHERE id = ?1 AND deleted = 0 AND rules IS NOT NULL",
            params![playlist, rules.to_json(), now_ms()],
        )?)
    }

    fn rules_json(&self, playlist: i64) -> Result<Option<String>> {
        rules_json(&self.reader(), playlist)
    }

    fn set_playlist_deleted(&self, playlist: i64, deleted: bool) -> Result<()> {
        found(self.writer().execute(
            "UPDATE playlists SET deleted = ?2, deleted_at = max(?3, deleted_at + 1) WHERE id = ?1",
            params![playlist, deleted, now_ms()],
        )?)
    }

    fn set_items_deleted(&self, items: &[i64], deleted: bool) -> Result<()> {
        let now = now_ms();
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        for item in items {
            tx.prepare_cached(
                "UPDATE playlist_items SET deleted = ?2, updated_at = max(?3, updated_at + 1)
                 WHERE id = ?1 AND deleted <> ?2",
            )?
            .execute(params![item, deleted, now])?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn found(changed: usize) -> Result<()> {
    if changed == 0 { Err(Error::NotFound) } else { Ok(()) }
}

fn valid_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() { Err(Error::Invalid("a playlist needs a name")) } else { Ok(name) }
}

fn rules_json(conn: &Connection, playlist: i64) -> Result<Option<String>> {
    conn.prepare_cached("SELECT rules FROM playlists WHERE id = ?1 AND deleted = 0")?
        .query_row([playlist], |r| r.get(0))
        .optional()?
        .ok_or(Error::NotFound)
}

fn require_manual(conn: &Connection, playlist: i64) -> Result<()> {
    match rules_json(conn, playlist)? {
        Some(_) => Err(Error::Invalid("a smart playlist is filled by its rules")),
        None => Ok(()),
    }
}

fn insert_playlist(conn: &Connection, name: &str, rules: Option<&str>) -> Result<i64> {
    conn.execute(
        "INSERT INTO playlists (name, name_at, rules, rules_at, deleted_at) VALUES (?1, ?2, ?3, ?2, ?2)",
        params![valid_name(name)?, now_ms(), rules],
    )?;
    Ok(conn.last_insert_rowid())
}

fn append(conn: &Connection, playlist: i64, tracks: &[i64]) -> Result<Vec<i64>> {
    let now = now_ms();
    let last: f64 = conn.query_row(
        "SELECT coalesce(max(position), 0) FROM playlist_items WHERE playlist_id = ?1 AND deleted = 0",
        [playlist],
        |r| r.get(0),
    )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO playlist_items (playlist_id, track_id, position, updated_at) VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut items = Vec::with_capacity(tracks.len());
    for (i, track) in tracks.iter().enumerate() {
        items.push(insert.insert(params![playlist, track, last + 1.0 + i as f64, now])?);
    }
    Ok(items)
}

/// Gives `moving` new positions in front of `before`, or at the end.
fn arrange(conn: &Connection, playlist: i64, moving: &[i64], before: Option<i64>) -> Result<()> {
    let order: Vec<(i64, f64)> = conn
        .prepare_cached(
            "SELECT id, position FROM playlist_items
             WHERE playlist_id = ?1 AND deleted = 0
             ORDER BY position, uid",
        )?
        .query_map([playlist], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let target = match before {
        Some(item) => order.iter().position(|(id, _)| *id == item).ok_or(Error::NotFound)?,
        None => order.len(),
    };

    let set: HashSet<i64> = moving.iter().copied().collect();
    let stays = |(id, _): &&(i64, f64)| !set.contains(id);
    let moved: Vec<i64> = order.iter().map(|(id, _)| *id).filter(|id| set.contains(id)).collect();
    let above = order[..target].iter().rfind(stays).map(|(_, position)| *position);
    let below = order[target..].iter().find(stays).map(|(_, position)| *position);

    let mut place = conn.prepare_cached(
        "UPDATE playlist_items SET position = ?2, updated_at = max(?3, updated_at + 1) WHERE id = ?1",
    )?;
    let now = now_ms();
    if let Some(positions) = positions_between(above, below, moved.len()) {
        for (id, position) in moved.iter().zip(positions) {
            place.execute(params![id, position, now])?;
        }
    } else {
        // No room left between the neighbours. Number the whole playlist again.
        let head = order[..target].iter().filter(stays).map(|(id, _)| id);
        let tail = order[target..].iter().filter(stays).map(|(id, _)| id);
        for (i, id) in head.chain(&moved).chain(tail).enumerate() {
            place.execute(params![id, (i + 1) as f64, now])?;
        }
    }
    Ok(())
}

/// `count` increasing positions strictly between two neighbours, or `None` when floating point
/// has no room for them.
fn positions_between(above: Option<f64>, below: Option<f64>, count: usize) -> Option<Vec<f64>> {
    let (start, step) = match (above, below) {
        (Some(above), Some(below)) => (above, (below - above) / (count + 1) as f64),
        (Some(above), None) => (above, 1.0),
        (None, Some(below)) => (below - (count + 1) as f64, 1.0),
        (None, None) => (0.0, 1.0),
    };
    let positions: Vec<f64> = (1..=count).map(|i| start + step * i as f64).collect();
    let all = above.into_iter().chain(positions.iter().copied()).chain(below);
    all.clone().zip(all.skip(1)).all(|(a, b)| a < b).then_some(positions)
}
