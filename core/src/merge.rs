//! Merges playlists, ratings and plays between two devices.
//!
//! Newest change wins per field. When two changes have the same time, the larger value wins, so
//! both devices always settle on the same one. Merging is idempotent: repeating it after a lost
//! answer changes nothing.

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use crate::{Library, Result};

/// Changes on one device. Track ids are those of the desktop. Times are in Unix milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserChanges {
    pub playlists: Vec<PlaylistState>,
    pub items: Vec<ItemState>,
    pub ratings: Vec<RatingState>,
    pub plays: Vec<PlayState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistState {
    pub uid: String,
    pub name: String,
    pub name_at: i64,
    pub rules: Option<String>,
    pub rules_at: i64,
    pub deleted: bool,
    pub deleted_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemState {
    pub uid: String,
    pub playlist: String,
    pub track: i64,
    pub position: f64,
    pub deleted: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RatingState {
    pub track: i64,
    pub rating: Option<i64>,
    pub rating_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayState {
    pub uid: String,
    pub track: i64,
    pub played_at: i64,
}

impl UserChanges {
    pub fn is_empty(&self) -> bool {
        self.playlists.is_empty() && self.items.is_empty() && self.ratings.is_empty() && self.plays.is_empty()
    }
}

/// Which side of the pairing this library is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncSide {
    Desktop,
    Phone,
}

impl SyncSide {
    /// Maps this library's track ids to the desktop's. Tracks the other side does not know are
    /// not in it, so nothing about them is exchanged.
    fn shared_tracks(self) -> &'static str {
        match self {
            Self::Desktop => {
                "(SELECT id AS track_id, id AS shared_id FROM tracks
                  WHERE id NOT IN (SELECT track_id FROM remote_tracks))"
            }
            Self::Phone => {
                "(SELECT track_id, remote_id AS shared_id FROM remote_tracks WHERE remote_id IS NOT NULL)"
            }
        }
    }
}

impl Library {
    /// Changes after revision `cursor`, and the cursor for next time.
    pub fn user_changes_since(&self, side: SyncSide, cursor: i64) -> Result<(UserChanges, i64)> {
        let conn = self.reader();
        // One transaction, so that the cursor and the four lists describe the same moment.
        let tx = conn.unchecked_transaction()?;
        let newest = tx.query_row("SELECT coalesce(max(revision), 0) FROM user_changes", [], |r| r.get(0))?;
        let tracks = side.shared_tracks();
        let changes = UserChanges {
            playlists: rows(
                &tx,
                "SELECT lower(hex(p.uid)), p.name, p.name_at, p.rules, p.rules_at, p.deleted, p.deleted_at
                 FROM user_changes c JOIN playlists p ON p.id = c.key
                 WHERE c.kind = 'playlist' AND c.revision > ?1",
                cursor,
                |r| {
                    Ok(PlaylistState {
                        uid: r.get(0)?,
                        name: r.get(1)?,
                        name_at: r.get(2)?,
                        rules: r.get(3)?,
                        rules_at: r.get(4)?,
                        deleted: r.get(5)?,
                        deleted_at: r.get(6)?,
                    })
                },
            )?,
            items: rows(
                &tx,
                &format!(
                    "SELECT lower(hex(i.uid)), lower(hex(p.uid)), s.shared_id, i.position, i.deleted, i.updated_at
                     FROM user_changes c JOIN playlist_items i ON i.id = c.key
                          JOIN playlists p ON p.id = i.playlist_id
                          JOIN {tracks} s ON s.track_id = i.track_id
                     WHERE c.kind = 'item' AND c.revision > ?1"
                ),
                cursor,
                |r| {
                    Ok(ItemState {
                        uid: r.get(0)?,
                        playlist: r.get(1)?,
                        track: r.get(2)?,
                        position: r.get(3)?,
                        deleted: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )?,
            ratings: rows(
                &tx,
                &format!(
                    "SELECT s.shared_id, t.rating, t.rating_at
                     FROM user_changes c JOIN track_stats t ON t.track_id = c.key
                          JOIN {tracks} s ON s.track_id = t.track_id
                     WHERE c.kind = 'rating' AND c.revision > ?1"
                ),
                cursor,
                |r| Ok(RatingState { track: r.get(0)?, rating: r.get(1)?, rating_at: r.get(2)? }),
            )?,
            plays: rows(
                &tx,
                &format!(
                    "SELECT lower(hex(y.uid)), s.shared_id, y.played_at
                     FROM user_changes c JOIN plays y ON y.uid = c.key
                          JOIN {tracks} s ON s.track_id = y.track_id
                     WHERE c.kind = 'play' AND c.revision > ?1"
                ),
                cursor,
                |r| Ok(PlayState { uid: r.get(0)?, track: r.get(1)?, played_at: r.get(2)? }),
            )?,
        };
        Ok((changes, newest))
    }

    /// Takes over what is newer than what this library has.
    pub fn merge_user_changes(&self, side: SyncSide, changes: &UserChanges) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        let tracks = side.shared_tracks();
        {
            let mut add = tx.prepare(
                "INSERT INTO playlists (uid, name, name_at, rules, rules_at, deleted, deleted_at)
                 SELECT unhex(?1), ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (SELECT 1 FROM playlists WHERE uid = unhex(?1))",
            )?;
            let mut rename = tx.prepare(
                "UPDATE playlists SET name = ?2, name_at = ?3
                 WHERE uid = unhex(?1) AND (?3, ?2) > (name_at, name)",
            )?;
            let mut change_rules = tx.prepare(
                "UPDATE playlists SET rules = ?2, rules_at = ?3
                 WHERE uid = unhex(?1) AND (?3, coalesce(?2, '')) > (rules_at, coalesce(rules, ''))",
            )?;
            let mut delete = tx.prepare(
                "UPDATE playlists SET deleted = ?2, deleted_at = ?3
                 WHERE uid = unhex(?1) AND (?3, ?2) > (deleted_at, deleted)",
            )?;
            for p in &changes.playlists {
                let added = add.execute(params![
                    p.uid,
                    p.name,
                    p.name_at,
                    p.rules,
                    p.rules_at,
                    p.deleted,
                    p.deleted_at
                ])?;
                if added == 0 {
                    rename.execute(params![p.uid, p.name, p.name_at])?;
                    change_rules.execute(params![p.uid, p.rules, p.rules_at])?;
                    delete.execute(params![p.uid, p.deleted, p.deleted_at])?;
                }
            }

            let mut add = tx.prepare(&format!(
                "INSERT INTO playlist_items (uid, playlist_id, track_id, position, deleted, updated_at)
                 SELECT unhex(?1), p.id, s.track_id, ?4, ?5, ?6
                 FROM playlists p, {tracks} s
                 WHERE p.uid = unhex(?2) AND s.shared_id = ?3
                   AND NOT EXISTS (SELECT 1 FROM playlist_items WHERE uid = unhex(?1))"
            ))?;
            let mut change = tx.prepare(
                "UPDATE playlist_items SET position = ?2, deleted = ?3, updated_at = ?4
                 WHERE uid = unhex(?1) AND (?4, ?3, ?2) > (updated_at, deleted, position)",
            )?;
            for i in &changes.items {
                if add.execute(params![i.uid, i.playlist, i.track, i.position, i.deleted, i.updated_at])? == 0
                {
                    change.execute(params![i.uid, i.position, i.deleted, i.updated_at])?;
                }
            }

            // Two statements, because a rating_at of 0 marks a row that only counts plays.
            let mut add = tx.prepare(&format!(
                "INSERT INTO track_stats (track_id, rating, rating_at)
                 SELECT s.track_id, ?2, ?3 FROM {tracks} s
                 WHERE s.shared_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM track_stats WHERE track_id = s.track_id)"
            ))?;
            let mut change = tx.prepare(&format!(
                "UPDATE track_stats SET rating = ?2, rating_at = ?3
                 WHERE track_id = (SELECT track_id FROM {tracks} WHERE shared_id = ?1)
                   AND (?3, coalesce(?2, 0)) > (rating_at, coalesce(rating, 0))"
            ))?;
            for r in &changes.ratings {
                if add.execute(params![r.track, r.rating, r.rating_at])? == 0 {
                    change.execute(params![r.track, r.rating, r.rating_at])?;
                }
            }

            let mut add = tx.prepare(&format!(
                "INSERT INTO plays (uid, track_id, played_at)
                 SELECT unhex(?1), s.track_id, ?3 FROM {tracks} s
                 WHERE s.shared_id = ?2 AND NOT EXISTS (SELECT 1 FROM plays WHERE uid = unhex(?1))"
            ))?;
            for p in &changes.plays {
                add.execute(params![p.uid, p.track, p.played_at])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Cursors of the exchange with the desktop: how far we read its changes, and how far it has
    /// ours.
    pub fn exchange_position(&self) -> Result<(i64, i64)> {
        Ok(self
            .reader()
            .query_row("SELECT pulled, pushed FROM sync_source", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    pub fn set_exchange_position(&self, pulled: i64, pushed: i64) -> Result<()> {
        self.writer().execute("UPDATE sync_source SET pulled = ?1, pushed = ?2", [pulled, pushed])?;
        Ok(())
    }
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    cursor: i64,
    read: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([cursor], read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
