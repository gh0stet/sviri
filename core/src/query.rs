use rusqlite::{OptionalExtension, Row};

use crate::text::fts_query;
use crate::{Library, Result, SortOrder, Track};

const TRACK_COLUMNS: &str = "id, path, title, artist, album, duration_ms, art_key";

fn track(row: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        duration_ms: row.get(5)?,
        art_key: row.get(6)?,
    })
}

/// Lists are served in two steps. Ask for the ids of the whole list, which is cheap even for a
/// huge library, then ask for the tracks of the part that is on screen.
impl Library {
    pub fn track_ids(&self, order: SortOrder) -> Result<Vec<i64>> {
        let order_by = match order {
            SortOrder::Title => "title_sort, id",
            SortOrder::Artist => "artist_sort, album_sort, disc_no, track_no, id",
            SortOrder::Album => "album_sort, disc_no, track_no, id",
            SortOrder::RecentlyAdded => "added_at DESC, id DESC",
        };
        self.ids(&format!("SELECT id FROM tracks WHERE missing = 0 ORDER BY {order_by}"), [])
    }

    /// Tracks where every word matches the start of a word in the title, artist, album, album
    /// artist or genre. Best match first. An empty search matches nothing.
    pub fn search(&self, text: &str) -> Result<Vec<i64>> {
        let Some(query) = fts_query(text) else {
            return Ok(Vec::new());
        };
        self.ids(
            "SELECT tracks.id
             FROM tracks_fts JOIN tracks ON tracks.id = tracks_fts.rowid
             WHERE tracks_fts MATCH ?1 AND tracks.missing = 0
             ORDER BY bm25(tracks_fts, 10, 5, 4, 1, 1), tracks.title_sort",
            [query],
        )
    }

    /// Tracks in the order of `ids`. Ids that no longer exist are left out.
    pub fn tracks(&self, ids: &[i64]) -> Result<Vec<Track>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"))?;
        let mut tracks = Vec::with_capacity(ids.len());
        for id in ids {
            tracks.extend(stmt.query_row([id], track).optional()?);
        }
        Ok(tracks)
    }

    /// What the ReplayGain tags of a track and its album say, in dB. One entry for each id, in the
    /// same order.
    pub fn gains(&self, tracks: &[i64]) -> Result<Vec<(Option<f64>, Option<f64>)>> {
        let conn = self.reader();
        let mut stmt =
            conn.prepare_cached("SELECT track_gain_db, album_gain_db FROM tracks WHERE id = ?1")?;
        tracks
            .iter()
            .map(|id| {
                let gains = stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                Ok(gains.unwrap_or_default())
            })
            .collect()
    }

    /// The cover of a track in its full size, still encoded. `None` if it has none or its file is on
    /// another device.
    pub fn picture(&self, track: i64) -> Result<Option<Vec<u8>>> {
        let track = self.tracks(&[track])?.pop();
        Ok(track.and_then(|track| crate::picture_of(track.path.as_ref())))
    }

    /// The track stored for a file, if the library knows it.
    pub fn track_at(&self, path: &str) -> Result<Option<Track>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE path = ?1"))?;
        Ok(stmt.query_row([path], track).optional()?)
    }

    pub(crate) fn ids(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<i64>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map(params, |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
