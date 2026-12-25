//! Songs that the user already has on both devices, copied by hand before sync existed.
//!
//! Such a song would show up twice on the phone: as the user's file and as the desktop's track.
//! When both files hold the same sound, bit for bit, the two rows become one. Their tags may differ.
//! The row of the file stays, and `remote_tracks` ties it to the desktop. No file is ever deleted
//! here.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};

use crate::catalog::CatalogTrack;
use crate::text::sort_key;
use crate::{Library, Result};

/// Editing the tags of a song must not make it count as another recording, but the length of an AAC
/// file is estimated from the size of the file. It is off by a few milliseconds then.
pub(crate) const LENGTH_TOLERANCE_MS: i64 = 10;

/// A file here and a track on the desktop that may be the same. Compare their [`crate::Sound`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFileCandidate {
    pub track: i64,
    pub file: PathBuf,
    /// In the form of [`crate::version_on_disk`].
    pub file_version: String,
    pub remote_track: i64,
    pub remote_id: i64,
    pub remote_version: String,
    mtime_ms: i64,
    size: i64,
}

impl Library {
    /// Pairs that are worth comparing, or that are known to sound the same. Tracks the user has
    /// downloaded are left alone, because merging them would mean deleting one of the two files.
    ///
    /// The same recording can be on several albums. The most similar pairs come first, so merge
    /// in this order.
    pub fn own_file_candidates(&self) -> Result<Vec<OwnFileCandidate>> {
        let conn = self.reader();
        let mut stmt = conn.prepare(&format!(
            "SELECT l.id, l.path, l.size, l.mtime_ms, r.track_id, r.remote_id, r.version
             FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
                  JOIN tracks l ON l.duration_ms BETWEEN t.duration_ms - {LENGTH_TOLERANCE_MS}
                                                     AND t.duration_ms + {LENGTH_TOLERANCE_MS}
                  LEFT JOIN sounds a ON a.track_id = l.id AND a.version = printf('%x-%x', l.size, l.mtime_ms)
                  LEFT JOIN sounds b ON b.track_id = t.id AND b.version = r.version
             WHERE NOT r.gone AND r.local_version IS NULL AND r.own_duration_ms IS NULL
               AND NOT l.missing AND l.id NOT IN (SELECT track_id FROM remote_tracks)
               -- The same sound is always in the same type of file. LIKE ignores case.
               AND l.path LIKE '%.' || r.extension
               AND coalesce(a.sound = b.sound, 1)
             ORDER BY (l.size = t.size) + (l.title = t.title) + (l.artist = t.artist) + (l.album = t.album) DESC,
                      l.id, r.track_id",
        ))?;
        let rows = stmt.query_map([], |r| {
            let (size, mtime_ms) = (r.get(2)?, r.get(3)?);
            Ok(OwnFileCandidate {
                track: r.get(0)?,
                file: r.get::<_, String>(1)?.into(),
                file_version: crate::file_version(size, mtime_ms),
                remote_track: r.get(4)?,
                remote_id: r.get(5)?,
                remote_version: r.get(6)?,
                mtime_ms,
                size,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Makes one track out of the two. Only call this when both sound the same.
    /// Playlists, plays and the newer rating carry over. The desktop's tags are shown, as after
    /// every later edit there. Returns false if either side changed since the pair was listed.
    pub fn merge_own_file(&self, pair: &OwnFileCandidate) -> Result<bool> {
        let (own, remote) = (pair.track, pair.remote_track);
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        let found: Option<(String, bool, Option<String>)> = tx
            .query_row(
                "SELECT r.extension, r.wanted, r.file FROM remote_tracks r, tracks l
                 WHERE r.track_id = ?1 AND r.remote_id = ?2 AND r.version = ?3
                   AND NOT r.gone AND r.local_version IS NULL AND r.own_duration_ms IS NULL
                   AND l.id = ?4 AND l.size = ?5 AND l.mtime_ms = ?6 AND NOT l.missing
                   AND l.id NOT IN (SELECT track_id FROM remote_tracks)",
                params![remote, pair.remote_id, pair.remote_version, own, pair.size, pair.mtime_ms],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((extension, wanted, file)) = found else { return Ok(false) };

        for table in ["playlist_items", "plays", "queue_items"] {
            tx.execute(&format!("UPDATE {table} SET track_id = ?1 WHERE track_id = ?2"), [own, remote])?;
        }
        tx.execute(
            "INSERT INTO track_stats (track_id, rating, rating_at)
             SELECT ?1, rating, rating_at FROM track_stats WHERE track_id = ?2
             ON CONFLICT (track_id) DO UPDATE SET rating = excluded.rating, rating_at = excluded.rating_at
             WHERE (excluded.rating_at, coalesce(excluded.rating, 0)) > (rating_at, coalesce(rating, 0))",
            [own, remote],
        )?;
        // The trigger on plays only sees new plays, not ones that move to another track.
        tx.execute(
            "UPDATE track_stats SET (play_count, last_played_at) =
                 (SELECT count(*), max(played_at) FROM plays WHERE track_id = ?1)
             WHERE track_id = ?1",
            [own],
        )?;
        tx.execute(
            "UPDATE tracks SET
                 (title, artist, album, album_artist, genre, year, track_no, disc_no, art_key,
                  title_sort, artist_sort, album_sort) =
                 (SELECT title, artist, album, album_artist, genre, year, track_no, disc_no,
                         coalesce(art_key, tracks.art_key), title_sort, artist_sort, album_sort
                  FROM tracks r WHERE r.id = ?2)
             WHERE id = ?1",
            [own, remote],
        )?;
        tx.execute("DELETE FROM user_changes WHERE kind = 'rating' AND key = ?1", [remote])?;
        tx.execute("DELETE FROM tracks WHERE id = ?1", [remote])?;
        tx.execute(
            "INSERT INTO remote_tracks (track_id, remote_id, version, extension, wanted, file, own_duration_ms)
             SELECT id, ?2, ?3, ?4, ?5, ?6, duration_ms FROM tracks WHERE id = ?1",
            params![own, pair.remote_id, pair.remote_version, extension, wanted, file],
        )?;
        // Until now the desktop knew nothing about this file, so it needs everything about it.
        tx.execute(
            "UPDATE user_changes SET revision = (SELECT max(revision) + 1 FROM user_changes)
             WHERE (kind = 'item' AND key IN (SELECT id FROM playlist_items WHERE track_id = ?1))
                OR (kind = 'rating' AND key = ?1)
                OR (kind = 'play' AND key IN (SELECT uid FROM plays WHERE track_id = ?1))",
            [own],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Runs after each scan, which may have found the user's files changed.
    pub(crate) fn recheck_own_files(&self) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        // Another length means another recording. The file is on its own again, and reading the
        // catalog from the start brings the desktop's track back.
        let replaced = tx.execute(
            "DELETE FROM remote_tracks WHERE ?1 <
                 abs(own_duration_ms - (SELECT duration_ms FROM tracks WHERE id = track_id))",
            [LENGTH_TOLERANCE_MS],
        )?;
        if replaced > 0 {
            tx.execute("UPDATE sync_source SET catalog_cursor = 0", [])?;
        }
        // The file is gone, but the desktop still has the song: stream it from there.
        tx.execute(
            "UPDATE remote_tracks SET own_duration_ms = NULL
             WHERE own_duration_ms IS NOT NULL AND track_id IN (SELECT id FROM tracks WHERE missing)",
            [],
        )?;
        tx.execute(
            "UPDATE tracks SET missing = 0, path = 'remote:' || id
             WHERE missing AND id IN (SELECT track_id FROM remote_tracks WHERE NOT gone)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Handles a changed desktop track that is tied to the user's own file. Returns false if it is
/// not, or no longer.
pub(crate) fn apply(conn: &Connection, track: &CatalogTrack) -> Result<bool> {
    let own: Option<(i64, i64)> = conn
        .prepare_cached(
            "SELECT track_id, own_duration_ms FROM remote_tracks
             WHERE remote_id = ?1 AND own_duration_ms IS NOT NULL",
        )?
        .query_row([track.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((id, duration_ms)) = own else { return Ok(false) };
    if (duration_ms - track.duration_ms).abs() > LENGTH_TOLERANCE_MS {
        // The desktop has another recording there now.
        conn.execute("DELETE FROM remote_tracks WHERE track_id = ?1", [id])?;
        return Ok(false);
    }
    // Most likely its tags were edited. Show those, but leave the user's file as it is.
    conn.prepare_cached(
        "UPDATE tracks SET
             title = ?2, artist = ?3, album = ?4, album_artist = ?5, genre = ?6, year = ?7,
             track_no = ?8, disc_no = ?9, art_key = ?10, title_sort = ?11, artist_sort = ?12,
             album_sort = ?13
         WHERE id = ?1",
    )?
    .execute(params![
        id,
        track.title,
        track.artist,
        track.album,
        track.album_artist,
        track.genre,
        track.year,
        track.track_no,
        track.disc_no,
        track.art_key,
        sort_key(&track.title),
        sort_key(&track.artist),
        sort_key(&track.album),
    ])?;
    conn.prepare_cached(
        "UPDATE remote_tracks SET version = ?2, extension = ?3, gone = 0 WHERE track_id = ?1",
    )?
    .execute(params![id, track.version, track.extension])?;
    Ok(true)
}
